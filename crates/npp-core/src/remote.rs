//! Remote file access: FTP/FTPS/SFTP connection management.
//!
//! Supports connecting to FTP servers (plain, explicit FTPS, and implicit FTPS
//! with TLS on the control connection and selectable PROT P or PROT C data
//! protection) and SFTP (SSH) servers,
//! listing directories, and uploading/downloading/deleting files. FTP and FTPS
//! support passive data connections (PASV/EPSV, the default) and active data
//! connections (PORT for IPv4, EPRT for IPv6). SFTP uses
//! password, private key (OpenSSH, PEM, or PKCS#8, optionally
//! passphrase-protected), OpenSSH user certificate (sibling `-cert.pub` or
//! explicit certificate path), or ssh-agent authentication (including
//! certificate identities, with PuTTY Pageant as a Windows fallback) and
//! verifies the server host key against
//! `~/.ssh/known_hosts` before authenticating. Keys matching a `@revoked`
//! entry (including a host certificate's signing CA key) are always rejected,
//! and host certificates are trusted only through matching `@cert-authority`
//! entries. Strict connect rejects
//! unknown host keys; interactive connect returns a challenge so the caller
//! can show the fingerprint and trust it (TOFU) only on explicit user
//! confirmation. FTPS verifies the server certificate and host name by default
//! (optional custom CA file or explicit verification override in the
//! connection profile) and can present a client certificate and a PEM or
//! OpenSSH private key (optionally passphrase-protected) for client certificate
//! authentication.
//! FTP/FTPS/SFTP downloads stream chunks into a private temporary file before
//! atomically replacing the destination, so large files do not need to fit in
//! memory. Saved connection profiles can optionally be encrypted with a
//! master password (PBKDF2-HMAC-SHA256 + AES-256-GCM, see [`MasterPassword`])
//! while plain legacy JSON arrays remain readable when no password is set.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::Config;

mod credentials;
mod pageant;
mod sftp;
mod sftp_key;
mod tls;
pub use credentials::{
    ConnectionStoreError, ENCRYPTED_FORMAT, ENCRYPTION_VERSION, LoadedConnections, MasterPassword,
    PBKDF2_ITERATIONS, disable_connection_encryption_at_path, load_connection_store_from_path,
    parse_connection_store, render_connection_store, save_connection_store_to_path,
};
pub use sftp::{HostKeyChallenge, HostKeyInfo, SftpConnectOutcome, SftpSession};
use tls::FtpStream;
use tls::FtpTlsContext;

/// Maximum length of one FTP control response line.
const MAX_FTP_LINE: usize = 8 * 1024;
/// Maximum continuation lines in one multiline FTP response.
const MAX_FTP_RESPONSE_LINES: usize = 100;
/// Maximum entries accepted from one LIST response.
const MAX_LIST_LINES: usize = 100_000;
/// Maximum size accepted by the in-memory `retrieve` buffer APIs (64 MiB).
/// Streaming downloads to disk use `DownloadOptions` instead.
pub const MAX_IN_MEMORY_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;
/// Default chunk size for streaming downloads written to disk (32 KiB).
pub const DEFAULT_DOWNLOAD_CHUNK_BYTES: usize = 32 * 1024;
/// Default maximum size for streaming downloads written to disk (4 GiB).
/// Callers can override or remove the limit with `DownloadOptions`.
pub const DEFAULT_DOWNLOAD_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Read/write timeout applied to established control and data connections.
const FTP_IO_TIMEOUT: Duration = Duration::from_secs(30);
/// Timeout for establishing a data connection (passive connect or active accept).
const DATA_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Bounded wait for the peer to close a data connection after the write side
/// has been shut down and `close_notify` sent.
const DATA_SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// Options controlling how a downloaded file is streamed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadOptions {
    /// Maximum bytes accepted, or `None` for no explicit limit. Streaming
    /// downloads are still bounded by available disk space and surface write
    /// errors without replacing the target file.
    pub max_bytes: Option<u64>,
    /// Maximum number of bytes read from the remote stream per chunk. Must be
    /// greater than zero.
    pub chunk_size: usize,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            max_bytes: Some(DEFAULT_DOWNLOAD_MAX_BYTES),
            chunk_size: DEFAULT_DOWNLOAD_CHUNK_BYTES,
        }
    }
}

impl DownloadOptions {
    /// Options for the in-memory `retrieve` APIs (64 MiB cap).
    pub fn in_memory() -> Self {
        Self {
            max_bytes: Some(MAX_IN_MEMORY_DOWNLOAD_BYTES),
            chunk_size: DEFAULT_DOWNLOAD_CHUNK_BYTES,
        }
    }

    fn validated_chunk_size(self) -> Result<usize, String> {
        if self.chunk_size == 0 {
            Err("Invalid download chunk size".to_string())
        } else {
            Ok(self.chunk_size)
        }
    }
}

/// Supported remote file transfer protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RemoteProtocol {
    /// Plain FTP (not FTPS).
    #[default]
    Ftp,
    /// Explicit FTPS (AUTH TLS on the control connection, PROT P or PROT C
    /// for data).
    Ftps,
    /// Implicit FTPS (TLS handshake immediately after TCP connect, default
    /// port 990; AUTH TLS is not used, while PBSZ 0 / PROT P or PROT C are
    /// negotiated after login).
    Ftpsi,
    /// SFTP over SSH (password, private key or user certificate, or ssh-agent
    /// authentication).
    Sftp,
}

impl RemoteProtocol {
    /// Parse a connection profile's protocol string. Empty values default to
    /// FTP for compatibility with older profiles.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "ftp" => Ok(Self::Ftp),
            "ftps" | "ftpes" => Ok(Self::Ftps),
            "ftpsi" | "ftps_implicit" | "ftps-implicit" => Ok(Self::Ftpsi),
            "sftp" => Ok(Self::Sftp),
            other => Err(format!("Unsupported protocol: {other}")),
        }
    }

    /// Canonical lowercase protocol name stored in connection profiles.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ftp => "ftp",
            Self::Ftps => "ftps",
            Self::Ftpsi => "ftpsi",
            Self::Sftp => "sftp",
        }
    }

    /// Display label shown in the protocol picker.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ftp => "FTP",
            Self::Ftps => "FTPS",
            Self::Ftpsi => "FTPS (implicit)",
            Self::Sftp => "SFTP",
        }
    }

    /// Default TCP port for the protocol.
    pub fn default_port(self) -> u16 {
        match self {
            Self::Ftp | Self::Ftps => 21,
            Self::Ftpsi => 990,
            Self::Sftp => 22,
        }
    }

    /// Whether the protocol uses TLS on the control and data connections.
    pub fn uses_tls(self) -> bool {
        matches!(self, Self::Ftps | Self::Ftpsi)
    }

    /// Whether the protocol performs the TLS handshake immediately on connect
    /// (implicit FTPS) instead of an explicit AUTH TLS upgrade.
    pub fn is_implicit_tls(self) -> bool {
        matches!(self, Self::Ftpsi)
    }
}

/// FTPS data connection protection level (RFC 4217 `PROT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FtpDataProtection {
    /// `PROT P`: the data connection is protected by TLS (default).
    #[default]
    Private,
    /// `PROT C`: the data connection is plaintext while the control
    /// connection stays protected by TLS.
    Clear,
}

impl FtpDataProtection {
    /// Parse a profile's `data_protection` value. Empty values default to
    /// [`Self::Private`] (`PROT P`) for backward compatibility.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "private" | "prot_p" | "prot-p" | "p" => Ok(Self::Private),
            "clear" | "prot_c" | "prot-c" | "c" => Ok(Self::Clear),
            other => Err(format!("Unsupported FTPS data protection: {other}")),
        }
    }

    /// Canonical lowercase value stored in connection profiles.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Clear => "clear",
        }
    }

    /// RFC 4217 `PROT` command for this protection level.
    pub fn command(self) -> &'static str {
        match self {
            Self::Private => "PROT P",
            Self::Clear => "PROT C",
        }
    }

    /// Whether data connections must be wrapped in TLS.
    pub fn protects_data(self) -> bool {
        matches!(self, Self::Private)
    }
}

/// A saved remote connection profile.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConnection {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Password. Stored in plain text in legacy stores, or encrypted inside
    /// the master-password envelope when encryption is enabled.
    pub password: String,
    pub remote_dir: String,
    /// Protocol: "ftp", "ftps", "ftpsi" or "sftp".
    pub protocol: String,
    /// Optional local private key file path (OpenSSH, PEM, or PKCS#8) for
    /// SFTP public key authentication. A sibling `<key>-cert.pub` user
    /// certificate is used automatically when present, and a `-cert.pub` path
    /// selects the certificate paired with the private key without that
    /// suffix. Takes precedence over `use_ssh_agent`; when both are
    /// empty/false, password authentication is selected.
    pub key_path: String,
    /// Passphrase for an encrypted `key_path` key file (stored in plain text
    /// in legacy stores like `password`, or encrypted with the master
    /// password when enabled). Empty means no passphrase. Ignored for FTP
    /// (rejected on connect/save).
    #[serde(default)]
    pub key_passphrase: String,
    /// Use the local SSH agent for SFTP public key authentication when
    /// `key_path` is empty. On Windows the OpenSSH agent named pipe is tried
    /// first and PuTTY Pageant is used as a fallback. Ignored for FTP/FTPS
    /// (rejected on connect/save).
    #[serde(default)]
    pub use_ssh_agent: bool,
    /// Optional PEM file with additional trusted CA certificates for FTPS.
    /// Takes effect together with the platform and bundled root stores.
    /// Ignored for FTP/SFTP (rejected on connect/save).
    #[serde(default)]
    pub ca_cert_path: String,
    /// Explicitly disable FTPS certificate and host name verification. This
    /// makes the connection vulnerable to machine-in-the-middle attacks and
    /// must only be enabled for servers the user trusts. Defaults to false.
    /// Rejected for FTP/SFTP.
    #[serde(default)]
    pub accept_invalid_certs: bool,
    /// Optional PEM file with the FTPS client certificate chain (leaf first)
    /// for client certificate authentication. Must be set together with
    /// `client_key_path`; rejected for FTP/SFTP.
    #[serde(default)]
    pub client_cert_path: String,
    /// Private key file matching `client_cert_path` (PEM PKCS#8, PKCS#1 RSA or
    /// SEC1 EC, or OpenSSH; optionally encrypted). Rejected for FTP/SFTP.
    #[serde(default)]
    pub client_key_path: String,
    /// Passphrase for an encrypted `client_key_path` (stored in plain text in
    /// legacy stores like `password`, or encrypted with the master password
    /// when enabled). Empty means the key is not encrypted. Rejected for FTP/SFTP.
    #[serde(default)]
    pub client_key_passphrase: String,
    /// Use passive FTP data connections (PASV/EPSV). Defaults to true and is
    /// preserved for profiles saved without this field. Set to false to use
    /// active mode (PORT for IPv4, EPRT for IPv6). Rejected for SFTP.
    #[serde(default = "default_passive_true")]
    pub passive: bool,
    /// FTPS data connection protection: "private" (`PROT P`, TLS-protected
    /// data, default) or "clear" (`PROT C`, plaintext data with a TLS
    /// control connection). Missing fields default to "private" for
    /// backward compatibility; "clear" is rejected for FTP/SFTP.
    #[serde(default = "default_data_protection_private")]
    pub data_protection: String,
}

impl RemoteConnection {
    /// Resolve the profile's protocol, rejecting unknown values.
    pub fn protocol_kind(&self) -> Result<RemoteProtocol, String> {
        RemoteProtocol::parse(&self.protocol)
    }

    /// Resolve the profile's FTPS data protection, rejecting unknown values.
    pub fn data_protection_kind(&self) -> Result<FtpDataProtection, String> {
        FtpDataProtection::parse(&self.data_protection)
    }
}

fn default_passive_true() -> bool {
    true
}

fn default_data_protection_private() -> String {
    "private".to_string()
}

impl std::fmt::Debug for RemoteConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteConnection")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field(
                "password",
                &if self.password.is_empty() { "" } else { "***" },
            )
            .field("remote_dir", &self.remote_dir)
            .field("protocol", &self.protocol)
            .field("key_path", &self.key_path)
            .field(
                "key_passphrase",
                &if self.key_passphrase.is_empty() {
                    ""
                } else {
                    "***"
                },
            )
            .field("use_ssh_agent", &self.use_ssh_agent)
            .field("ca_cert_path", &self.ca_cert_path)
            .field("accept_invalid_certs", &self.accept_invalid_certs)
            .field("client_cert_path", &self.client_cert_path)
            .field("client_key_path", &self.client_key_path)
            .field(
                "client_key_passphrase",
                &if self.client_key_passphrase.is_empty() {
                    ""
                } else {
                    "***"
                },
            )
            .field("passive", &self.passive)
            .field(
                "data_protection",
                &FtpDataProtection::parse(&self.data_protection)
                    .map(FtpDataProtection::as_str)
                    .unwrap_or(self.data_protection.as_str()),
            )
            .finish()
    }
}

/// Validate a single remote file/directory name before joining it into a
/// remote path or using it as a local download filename.
pub fn validate_remote_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." {
        return Err("Invalid remote file name".to_string());
    }
    if name
        .chars()
        .any(|ch| matches!(ch, '/' | '\\' | '\0') || ch.is_control())
    {
        return Err(
            "Invalid remote file name: contains a path separator or control character".to_string(),
        );
    }
    Ok(())
}

impl Default for RemoteConnection {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: 21,
            username: "anonymous".to_string(),
            password: String::new(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            key_path: String::new(),
            key_passphrase: String::new(),
            use_ssh_agent: false,
            ca_cert_path: String::new(),
            accept_invalid_certs: false,
            client_cert_path: String::new(),
            client_key_path: String::new(),
            client_key_passphrase: String::new(),
            passive: true,
            data_protection: default_data_protection_private(),
        }
    }
}

/// A remote file entry from a directory listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mod_time: Option<String>,
}

/// Ensure `<config_dir>/remote-cache` exists as an owner-only (0700 on Unix)
/// real directory, rejecting symlinks and non-directories.
pub fn ensure_remote_cache_dir(config_dir: &Path) -> Result<PathBuf, String> {
    let dir = config_dir.join("remote-cache");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let metadata = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("Invalid remote download directory".to_string());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(dir)
}

/// Build a safe local download path for a single remote file `name` inside
/// `cache_dir`, rejecting path traversal and multi-component names.
pub fn remote_cache_file_path(cache_dir: &Path, name: &str) -> Result<PathBuf, String> {
    validate_remote_name(name)?;
    let local = cache_dir.join(name);
    if local.parent() != Some(cache_dir)
        || !local.starts_with(cache_dir)
        || local.file_name().and_then(|value| value.to_str()) != Some(name)
    {
        return Err("Invalid remote file name".to_string());
    }
    Ok(local)
}

/// Copy at most `options.max_bytes` from a download stream to `writer` in
/// chunks, rejecting the chunk that would cross the limit before writing it.
fn stream_download_to_writer<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    options: DownloadOptions,
) -> Result<u64, String> {
    let chunk_size = options.validated_chunk_size()?;
    let mut buffer = vec![0u8; chunk_size];
    let mut total = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|e| format!("Download failed: {e}"))?;
        if read == 0 {
            break;
        }
        if let Some(max_bytes) = options.max_bytes
            && total.saturating_add(read as u64) > max_bytes
        {
            return Err("Download exceeds size limit".to_string());
        }
        writer
            .write_all(&buffer[..read])
            .map_err(|e| format!("Download write failed: {e}"))?;
        total = total.saturating_add(read as u64);
    }
    Ok(total)
}

/// Saved connection profiles file.
fn connections_path() -> PathBuf {
    Config::config_dir().join("remote-connections.json")
}

/// Load saved connections from a plain (unencrypted) store. Malformed
/// individual entries are skipped so one hand-edited profile cannot discard
/// every other saved connection. Encrypted stores cannot be read without a
/// master password; use [`load_connections_with_password`] for those.
pub fn load_connections() -> Vec<RemoteConnection> {
    let path = connections_path();
    match load_connection_store_from_path(&path, None) {
        Ok(loaded) => loaded.connections,
        Err(_) => Vec::new(),
    }
}

/// Load saved connections, decrypting the store when a master password is
/// supplied. Plain legacy stores remain readable with or without a password
/// and are reported with `encrypted == false` so callers can migrate them on
/// the next save. Encrypted stores require the correct password.
pub fn load_connections_with_password(
    master_password: Option<&MasterPassword>,
) -> Result<LoadedConnections, ConnectionStoreError> {
    load_connection_store_from_path(&connections_path(), master_password)
}

/// Save connections in the plain legacy format. Refuses to overwrite an
/// encrypted store; use [`save_connections_with_password`] instead.
pub fn save_connections(connections: &[RemoteConnection]) -> io::Result<()> {
    save_connection_store_to_path(&connections_path(), connections, None).map_err(|err| match err {
        ConnectionStoreError::Io(io_err) => io_err,
        other => io::Error::new(io::ErrorKind::PermissionDenied, other.to_string()),
    })
}

/// Save connections, encrypting them with the master password when set.
/// Writes are atomic and owner-only (Unix 0600). A plain save (`None`) is
/// refused when the existing store is encrypted.
pub fn save_connections_with_password(
    connections: &[RemoteConnection],
    master_password: Option<&MasterPassword>,
) -> Result<(), ConnectionStoreError> {
    save_connection_store_to_path(&connections_path(), connections, master_password)
}

/// Disable master-password encryption: requires the correct current password
/// when the store is encrypted, then rewrites it as a plain JSON array.
pub fn disable_connection_encryption(
    master_password: Option<&MasterPassword>,
) -> Result<Vec<RemoteConnection>, ConnectionStoreError> {
    disable_connection_encryption_at_path(&connections_path(), master_password)
}

/// An active FTP/FTPS connection.
pub struct FtpSession {
    /// Buffered control connection (plain TCP or TLS). A single reader is kept
    /// for the session so that bytes read ahead are not lost between responses.
    reader: BufReader<FtpStream>,
    /// Whether logged in.
    authenticated: bool,
    /// Current remote directory.
    pub pwd: String,
    /// The address we connected to (for PASV 0.0.0.0 fallback and active peer checks).
    control_addr: Option<SocketAddr>,
    /// Local address of the control connection (used for active mode PORT/EPRT).
    local_addr: Option<SocketAddr>,
    /// Negotiated protocol (`Ftp`, `Ftps` or `Ftpsi`).
    protocol: RemoteProtocol,
    /// Whether data connections use passive mode (PASV/EPSV) or active mode
    /// (PORT/EPRT).
    passive: bool,
    /// Negotiated FTPS data protection (`PROT P` or `PROT C`).
    data_protection: FtpDataProtection,
    /// TLS context for the control and data connections (FTPS only).
    tls: Option<FtpTlsContext>,
}

impl FtpSession {
    /// Connect and log in to the server. For explicit FTPS, upgrades the
    /// control connection with AUTH TLS and negotiates PBSZ 0 / PROT P or
    /// PROT C before login. For implicit FTPS, performs the TLS handshake
    /// immediately after TCP connect, does not send AUTH TLS, and negotiates
    /// PBSZ 0 / PROT P or PROT C after login (RFC 4217). With `PROT P` (the
    /// default) both FTPS modes apply TLS to every data connection; with
    /// `PROT C` the control connection stays TLS but data connections are
    /// plaintext.
    pub fn connect(conn: &RemoteConnection) -> Result<Self, String> {
        let protocol = conn.protocol_kind()?;
        let (client_cert_path, client_key_path, client_key_passphrase) =
            validate_client_auth_options(
                protocol,
                &conn.client_cert_path,
                &conn.client_key_path,
                &conn.client_key_passphrase,
            )?;
        let data_protection = validate_ftps_data_protection(protocol, &conn.data_protection)?;
        validate_ftp_data_mode(protocol, conn.passive)?;
        let tls_context = if protocol.uses_tls() {
            Some(tls::build_context(
                &conn.host,
                &conn.ca_cert_path,
                conn.accept_invalid_certs,
                (!client_cert_path.is_empty()).then_some(tls::FtpTlsClientAuth {
                    cert_path: &client_cert_path,
                    key_path: &client_key_path,
                    key_passphrase: &client_key_passphrase,
                }),
            )?)
        } else {
            None
        };
        let addr = format!("{}:{}", conn.host.trim(), conn.port);
        let addrs = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS resolution failed: {e}"))?
            .collect::<Vec<_>>();
        let target = addrs
            .first()
            .copied()
            .ok_or_else(|| format!("No address found for {addr}"))?;
        let stream = TcpStream::connect_timeout(&target, DATA_CONNECT_TIMEOUT)
            .map_err(|e| format!("Connection timed out: {e}"))?;
        let _ = stream.set_read_timeout(Some(FTP_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(FTP_IO_TIMEOUT));
        let local_addr = stream.local_addr().ok();
        let control_addr = target; // save for PASV 0.0.0.0 fallback
        let control_stream = match (protocol, tls_context.as_ref()) {
            (RemoteProtocol::Ftpsi, Some(context)) => {
                tls::wrap_tls(stream, context, "FTPS control TLS handshake")?
            }
            _ => FtpStream::plain(stream),
        };
        let mut session = FtpSession {
            reader: BufReader::new(control_stream),
            authenticated: false,
            pwd: "/".to_string(),
            control_addr: Some(control_addr),
            local_addr,
            protocol,
            passive: conn.passive,
            data_protection,
            tls: tls_context.clone(),
        };
        // Read the banner (for implicit FTPS it arrives inside TLS).
        let banner = session.read_response()?;
        if !banner.starts_with("220") {
            return Err(format!("Unexpected banner: {banner}"));
        }
        if protocol == RemoteProtocol::Ftps
            && let Some(context) = tls_context.as_ref()
        {
            session.upgrade_control_to_tls(context)?;
        }
        // Login.
        session.send_command(&format!("USER {}", conn.username))?;
        let resp = session.read_response()?;
        if resp.starts_with("331") {
            session.send_command(&format!("PASS {}", conn.password))?;
            let resp2 = session.read_response()?;
            if !resp2.starts_with('2') {
                return Err(format!("Login failed: {resp2}"));
            }
        } else if !resp.starts_with('2') {
            return Err(format!("Login failed: {resp}"));
        }
        session.authenticated = true;
        // Implicit FTPS still negotiates RFC 4217 data protection explicitly
        // after login, like explicit FTPS does after the AUTH TLS upgrade.
        if protocol == RemoteProtocol::Ftpsi {
            session.negotiate_data_protection(data_protection)?;
        }
        // Set binary mode.
        session.send_command("TYPE I")?;
        let _ = session.read_response()?;
        // Change to initial directory.
        if conn.remote_dir != "/" {
            let _ = session.cwd(&conn.remote_dir);
        }
        Ok(session)
    }

    /// Negotiate explicit TLS on the control connection (RFC 4217):
    /// AUTH TLS, TLS handshake, PBSZ 0 and PROT P / PROT C.
    fn upgrade_control_to_tls(&mut self, context: &FtpTlsContext) -> Result<(), String> {
        self.send_command("AUTH TLS")?;
        let response = self.read_response()?;
        if !response.starts_with("234") && !response.starts_with("334") {
            return Err(format!("AUTH TLS failed: {response}"));
        }
        if !self.reader.buffer().is_empty() {
            return Err("Server sent unexpected data before TLS handshake".to_string());
        }
        let reader = std::mem::replace(&mut self.reader, BufReader::new(FtpStream::placeholder()));
        let stream = reader.into_inner();
        let plain = match stream {
            FtpStream::Plain(stream) => stream,
            FtpStream::Tls(_) | FtpStream::Placeholder => {
                return Err("Internal error: control connection is already TLS".to_string());
            }
        };
        let upgraded = tls::wrap_tls(plain, context, "FTPS control TLS handshake")?;
        self.reader = BufReader::new(upgraded);
        let protection = self.data_protection;
        self.negotiate_data_protection(protection)
    }

    /// Negotiate RFC 4217 data protection: PBSZ 0 followed by the selected
    /// `PROT P` (private) or `PROT C` (clear). Used by explicit FTPS after
    /// the AUTH TLS upgrade and by implicit FTPS after login.
    fn negotiate_data_protection(&mut self, protection: FtpDataProtection) -> Result<(), String> {
        self.send_command("PBSZ 0")?;
        let pbsz = self.read_response()?;
        if !pbsz.starts_with('2') {
            return Err(format!("PBSZ failed: {pbsz}"));
        }
        let command = protection.command();
        self.send_command(command)?;
        let prot = self.read_response()?;
        if !prot.starts_with("200") {
            return Err(format!("{command} failed: {prot}"));
        }
        Ok(())
    }

    /// Change remote directory.
    pub fn cwd(&mut self, dir: &str) -> Result<(), String> {
        Self::validate_name(dir)?;
        self.send_command(&format!("CWD {}", dir))?;
        let resp = self.read_response()?;
        if resp.starts_with("250") {
            // Update PWD by sending PWD command.
            self.send_command("PWD")?;
            let pwd_resp = self.read_response()?;
            if let Some(p) = pwd_resp.split('"').nth(1) {
                self.pwd = p.to_string();
            }
            Ok(())
        } else {
            Err(format!("CWD failed: {resp}"))
        }
    }

    /// List the current directory. Returns file entries.
    pub fn list(&mut self) -> Result<Vec<RemoteFile>, String> {
        self.require_authenticated()?;
        let data_endpoint = self.prepare_data_connection()?;
        self.send_command("LIST")?;
        // Preliminary response (150/125) arrives before the data stream.
        let preliminary = self.read_response()?;
        if !preliminary.starts_with('1') {
            return Err(format!("LIST failed: {preliminary}"));
        }
        let data = self
            .open_data_stream(data_endpoint, "LIST")
            .inspect_err(|_| {
                // Data connection failed — read the final response to keep the
                // control session in sync before propagating the error.
                let _ = self.read_final_transfer_response("LIST");
            })?;
        let reader = BufReader::new(data);
        let mut lines = Vec::new();
        let mut list_err: Option<String> = None;
        for line in reader.lines() {
            match line {
                Ok(l) => {
                    if lines.len() >= MAX_LIST_LINES {
                        list_err = Some("LIST response too large".to_string());
                        break;
                    }
                    lines.push(l);
                }
                Err(e) => {
                    list_err = Some(format!("List read failed: {e}"));
                    break;
                }
            }
        }
        // Always drain the final response, even on partial reads.
        let final_ok = self.read_final_transfer_response("LIST").is_ok();
        if let Some(e) = list_err {
            Err(e)
        } else if final_ok {
            Ok(parse_list_output(&lines))
        } else {
            Err("LIST final response not OK".to_string())
        }
    }

    /// Download a remote file into a local buffer (64 MiB in-memory cap).
    /// Use [`Self::download_to_writer`] for larger files.
    pub fn retrieve(&mut self, remote_path: &str) -> Result<Vec<u8>, String> {
        let mut buffer = Vec::new();
        self.download_to_writer(remote_path, &mut buffer, DownloadOptions::in_memory())?;
        Ok(buffer)
    }

    /// Stream a remote file into `writer` in chunks without buffering the
    /// whole file in memory. The final FTP response is drained even when the
    /// read, write, or size limit fails so the control session stays in sync.
    pub fn download_to_writer<W: Write>(
        &mut self,
        remote_path: &str,
        writer: &mut W,
        options: DownloadOptions,
    ) -> Result<u64, String> {
        self.require_authenticated()?;
        Self::validate_name(remote_path)?;
        options.validated_chunk_size()?;
        let data_endpoint = self.prepare_data_connection()?;
        self.send_command(&format!("RETR {}", remote_path))?;
        let preliminary = self.read_response()?;
        if !preliminary.starts_with('1') {
            return Err(format!("RETR failed: {preliminary}"));
        }
        let data = self
            .open_data_stream(data_endpoint, "RETR")
            .inspect_err(|_| {
                let _ = self.read_final_transfer_response("RETR");
            })?;
        let copy_result = {
            let mut reader = BufReader::new(data);
            stream_download_to_writer(&mut reader, writer, options)
        };
        // Always drain the final control response so the session stays in
        // sync, even when the data transfer itself failed partway.
        let transfer_ok = self.read_final_transfer_response("RETR").is_ok();
        let bytes = copy_result?;
        if transfer_ok {
            Ok(bytes)
        } else {
            Err("RETR final response not OK".to_string())
        }
    }

    /// Upload a local buffer to a remote file.
    pub fn store(&mut self, remote_path: &str, data: &[u8]) -> Result<(), String> {
        self.require_authenticated()?;
        Self::validate_name(remote_path)?;
        let data_endpoint = self.prepare_data_connection()?;
        self.send_command(&format!("STOR {}", remote_path))?;
        let preliminary = self.read_response()?;
        if !preliminary.starts_with('1') {
            return Err(format!("STOR failed: {preliminary}"));
        }
        let mut data_conn = self
            .open_data_stream(data_endpoint, "STOR")
            .inspect_err(|_| {
                let _ = self.read_final_transfer_response("STOR");
            })?;
        let mut errors = Vec::new();
        if let Err(error) = data_conn.write_all(data) {
            errors.push(format!("Upload failed: {error}"));
        }
        // Close the data connection before waiting for the final response on
        // both success and failure so the server observes EOF immediately
        // instead of waiting for the 30 second data timeout.
        if let Err(error) = data_conn.shutdown_write() {
            errors.push(format!("Shutdown failed: {error}"));
        }
        // Consume pending TLS records (such as TLS 1.3 session tickets) and
        // the server's close_notify before dropping the socket. Closing a
        // Windows socket with unread receive data sends a TCP RST, which can
        // make the server abort the upload instead of returning 226/426.
        data_conn.drain_after_shutdown(DATA_SHUTDOWN_DRAIN_TIMEOUT);
        drop(data_conn);
        // Always drain the final control response so the session stays in
        // sync, even when the data transfer itself failed partway.
        if let Err(error) = self.read_final_transfer_response("STOR") {
            errors.push(error);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    /// Delete a remote file.
    pub fn delete(&mut self, remote_path: &str) -> Result<(), String> {
        self.require_authenticated()?;
        Self::validate_name(remote_path)?;
        self.send_command(&format!("DELE {}", remote_path))?;
        let resp = self.read_response()?;
        if resp.starts_with("250") {
            Ok(())
        } else {
            Err(format!("Delete failed: {resp}"))
        }
    }

    /// Create a remote directory.
    pub fn mkdir(&mut self, dir: &str) -> Result<(), String> {
        self.require_authenticated()?;
        Self::validate_name(dir)?;
        self.send_command(&format!("MKD {}", dir))?;
        let resp = self.read_response()?;
        if resp.starts_with("257") {
            Ok(())
        } else {
            Err(format!("MKD failed: {resp}"))
        }
    }

    /// Remove a remote directory.
    pub fn rmdir(&mut self, dir: &str) -> Result<(), String> {
        self.require_authenticated()?;
        Self::validate_name(dir)?;
        self.send_command(&format!("RMD {}", dir))?;
        let resp = self.read_response()?;
        if resp.starts_with("250") {
            Ok(())
        } else {
            Err(format!("RMD failed: {resp}"))
        }
    }

    /// Gracefully close the connection.
    pub fn quit(&mut self) {
        let _ = self.send_command("QUIT");
        let _ = self.reader.get_mut().flush_stream();
    }

    // ---- internal helpers ----

    fn send_command(&mut self, cmd: &str) -> Result<(), String> {
        if cmd.contains('\r') || cmd.contains('\n') {
            return Err("Invalid FTP command: contains CR or LF character".to_string());
        }
        let line = format!("{}\r\n", cmd);
        let stream = self.reader.get_mut();
        stream
            .write_all(line.as_bytes())
            .map_err(|e| format!("Send failed: {e}"))?;
        stream
            .flush_stream()
            .map_err(|e| format!("Send failed: {e}"))
    }

    /// Open a data connection (plain for FTP and FTPS `PROT C`, TLS-wrapped
    /// for FTPS `PROT P`) and apply the standard 30 second read/write
    /// timeouts. In active mode the server connects to our listener; the TLS
    /// handshake is still initiated by the FTP client (RFC 4217) regardless
    /// of which side opened TCP.
    fn open_data_stream(&self, endpoint: DataEndpoint, label: &str) -> Result<FtpStream, String> {
        let stream = match endpoint {
            DataEndpoint::Passive(target) => {
                TcpStream::connect_timeout(&target, DATA_CONNECT_TIMEOUT)
                    .map_err(|e| format!("Data connection failed: {e}"))?
            }
            DataEndpoint::Active(listener) => accept_active_data_connection(
                listener,
                self.control_addr.map(|addr| addr.ip()),
                label,
                DATA_CONNECT_TIMEOUT,
            )?,
        };
        let _ = stream.set_read_timeout(Some(FTP_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(FTP_IO_TIMEOUT));
        match (self.tls.as_ref(), self.data_protection) {
            (Some(context), FtpDataProtection::Private) => {
                tls::wrap_tls(stream, context, &format!("{label} data TLS handshake"))
            }
            _ => Ok(FtpStream::plain(stream)),
        }
    }

    /// Fail fast if the session has not completed a successful login.
    /// Validate that a path/name argument does not contain characters that
    /// could break the FTP control protocol (CR, LF).
    fn validate_name(name: &str) -> Result<(), String> {
        if name.contains('\r') || name.contains('\n') {
            return Err("Invalid FTP path: contains CR or LF character".to_string());
        }
        Ok(())
    }

    fn require_authenticated(&self) -> Result<(), String> {
        if self.authenticated {
            Ok(())
        } else {
            Err("Not logged in".to_string())
        }
    }

    /// Read the final FTP response that signals data-transfer completion.
    /// Must be called after every data operation (LIST, RETR, STOR) so the
    /// control session does not desync.  Returns `Ok` when the code is 2xx.
    fn read_final_transfer_response(&mut self, label: &str) -> Result<(), String> {
        let resp = self.read_response()?;
        if resp.starts_with('2') {
            Ok(())
        } else {
            Err(format!("{label} failed: {resp}"))
        }
    }

    /// Read one response. FTP responses may be multi-line: a line whose fourth
    /// byte is `-` (`NNN-…`) is followed by continuation lines until one
    /// repeats the code with a space (`NNN …`). Reads use the session's single
    /// buffered reader, so nothing read ahead is discarded.
    fn read_response(&mut self) -> Result<String, String> {
        let mut text = String::new();
        self.read_line(&mut text)?;
        if text.len() >= 4 && text.as_bytes()[3] == b'-' {
            let code = text[..3].to_string();
            let mut continuation_lines = 0usize;
            loop {
                continuation_lines += 1;
                if continuation_lines > MAX_FTP_RESPONSE_LINES {
                    return Err("FTP response has too many continuation lines".to_string());
                }
                let mut cont = String::new();
                self.read_line(&mut cont)?;
                text.push('\n');
                text.push_str(&cont);
                if cont.starts_with(&code) && cont.as_bytes().get(3) == Some(&b' ') {
                    break;
                }
            }
        }
        Ok(text)
    }

    /// Read one line (without its CRLF/LF) into `out`. Errors on EOF or when
    /// the line exceeds [`MAX_FTP_LINE`].
    fn read_line(&mut self, out: &mut String) -> Result<(), String> {
        out.clear();
        let mut raw = Vec::new();
        let n = (&mut self.reader)
            .take(MAX_FTP_LINE as u64 + 1)
            .read_until(b'\n', &mut raw)
            .map_err(|e| match self.tls.as_ref() {
                Some(context) => tls::format_tls_error("Read", context.host(), e),
                None => format!("Read failed: {e}"),
            })?;
        if n == 0 {
            return Err("Connection closed by server".to_string());
        }
        if raw.len() > MAX_FTP_LINE {
            return Err("FTP response line too long".to_string());
        }
        let line = String::from_utf8_lossy(&raw);
        *out = line.trim_end_matches(['\r', '\n']).to_string();
        Ok(())
    }

    /// Negotiate the data endpoint for the next transfer. Passive mode asks
    /// the server for a listening port (EPSV for IPv6, PASV for IPv4); active
    /// mode binds a local listener and tells the server where to connect with
    /// PORT (IPv4) or EPRT (IPv6).
    fn prepare_data_connection(&mut self) -> Result<DataEndpoint, String> {
        if !self.passive {
            let listener = self.prepare_active_data_connection()?;
            return Ok(DataEndpoint::Active(listener));
        }
        let control_is_ipv6 = self.control_addr.is_some_and(|addr| addr.is_ipv6());
        if control_is_ipv6 {
            self.send_command("EPSV")?;
            let resp = self.read_response()?;
            let port =
                parse_epsv_response(&resp).ok_or_else(|| format!("EPSV parse failed: {resp}"))?;
            let peer_ip = self
                .control_addr
                .map(|addr| addr.ip())
                .ok_or_else(|| "Missing control peer address".to_string())?;
            return Ok(DataEndpoint::Passive(SocketAddr::new(peer_ip, port)));
        }
        self.send_command("PASV")?;
        let resp = self.read_response()?;
        let addr = parse_pasv_response(&resp, self.control_addr.as_ref())
            .ok_or_else(|| format!("PASV parse failed: {resp}"))?;
        let target = addr
            .parse::<SocketAddr>()
            .map_err(|e| format!("Bad PASV address {addr}: {e}"))?;
        Ok(DataEndpoint::Passive(target))
    }

    /// Bind a local listener for active mode and send PORT (IPv4) or EPRT
    /// (IPv6). The listener stays alive until the transfer completes.
    fn prepare_active_data_connection(&mut self) -> Result<TcpListener, String> {
        let local = self.local_addr.ok_or_else(|| {
            "Active FTP mode requires the local control connection address".to_string()
        })?;
        let bind_addr = SocketAddr::new(local.ip(), 0);
        let listener = TcpListener::bind(bind_addr)
            .map_err(|e| format!("Active data listener bind failed on {}: {e}", local.ip()))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Active data listener address failed: {e}"))?
            .port();
        if port == 0 {
            return Err("Active data listener returned port 0".to_string());
        }
        let command = active_mode_command(local.ip(), port)?;
        let verb = if command.starts_with("PORT ") {
            "PORT"
        } else {
            "EPRT"
        };
        self.send_command(&command)?;
        let resp = self.read_response()?;
        if !resp.starts_with("200") {
            return Err(format!("{verb} failed: {resp}"));
        }
        Ok(listener)
    }
}

/// Join a name to a remote POSIX directory path. Absolute names replace the
/// current directory; relative names are appended with a single `/`.
pub fn join_remote_path(pwd: &str, name: &str) -> String {
    if name.starts_with('/') {
        return name.to_string();
    }
    let base = pwd.trim_end_matches('/');
    if base.is_empty() {
        format!("/{name}")
    } else {
        format!("{base}/{name}")
    }
}

/// Validate a remote path: non-empty, bounded, no NUL/control/backslash and
/// no `..` traversal segments. Absolute paths must start with `/`.
pub fn validate_remote_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("Invalid remote path: empty path".to_string());
    }
    if path.len() > 4096 {
        return Err("Invalid remote path: path too long".to_string());
    }
    if path
        .chars()
        .any(|ch| ch == '\0' || ch == '\\' || ch.is_control())
    {
        return Err("Invalid remote path: contains a forbidden character".to_string());
    }
    if path.split('/').any(|segment| segment == "..") {
        return Err("Invalid remote path: contains '..' segment".to_string());
    }
    Ok(())
}

/// Port, initial remote directory and key file resolved from the quick-connect form.
#[derive(Clone, PartialEq, Eq)]
pub struct QuickConnectSettings {
    /// TCP port used for the connection.
    pub port: u16,
    /// Initial remote directory; empty input resolves to `/`.
    pub remote_dir: String,
    /// Normalized key file path; empty selects password authentication unless
    /// `use_ssh_agent` is true.
    pub key_path: String,
    /// Key file passphrase stored verbatim; empty means no passphrase.
    pub key_passphrase: String,
    /// Use the local SSH agent when `key_path` is empty.
    pub use_ssh_agent: bool,
}

impl std::fmt::Debug for QuickConnectSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuickConnectSettings")
            .field("port", &self.port)
            .field("remote_dir", &self.remote_dir)
            .field("key_path", &self.key_path)
            .field(
                "key_passphrase",
                &if self.key_passphrase.is_empty() {
                    ""
                } else {
                    "***"
                },
            )
            .field("use_ssh_agent", &self.use_ssh_agent)
            .finish()
    }
}

/// Parse quick-connect port text. Empty text means the protocol's default
/// port (FTP 21 / explicit FTPS 21 / implicit FTPS 990 / SFTP 22); non-empty
/// text must be `1..=65535`.
pub fn parse_remote_port(protocol: RemoteProtocol, value: &str) -> Result<u16, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(protocol.default_port());
    }
    let port = trimmed
        .parse::<u16>()
        .map_err(|_| format!("Invalid port: {trimmed}"))?;
    if port == 0 {
        return Err("Invalid port: must be between 1 and 65535".to_string());
    }
    Ok(port)
}

/// Normalize quick-connect remote directory text. Empty text means `/`;
/// non-empty text must be a valid remote POSIX path.
pub fn normalize_remote_dir(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok("/".to_string());
    }
    validate_remote_path(trimmed)?;
    Ok(trimmed.to_string())
}

/// Normalize quick-connect key file path text. Empty text means password
/// authentication (`""`). Non-empty text is trimmed and checked for control
/// characters, excessive length and a trailing directory separator.
/// File existence is checked only when connecting.
pub fn normalize_key_path(value: &str) -> Result<String, String> {
    if value.chars().any(|ch| ch == '\0' || ch.is_control()) {
        return Err("Invalid key file path: contains a forbidden character".to_string());
    }
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 4096 {
        return Err("Invalid key file path: path too long".to_string());
    }
    if trimmed.ends_with('/') || trimmed.ends_with('\\') {
        return Err("Invalid key file path: must name a file, not a directory".to_string());
    }
    Ok(trimmed.to_string())
}

/// Normalize the optional FTPS custom CA certificate file path. Empty text
/// means no extra CA file (`""`). Non-empty text is trimmed and checked for
/// control characters, excessive length and a trailing directory separator.
pub fn normalize_ca_cert_path(value: &str) -> Result<String, String> {
    normalize_optional_file_path(value, "CA certificate")
}

/// Normalize the optional FTPS client certificate PEM path.
pub fn normalize_client_cert_path(value: &str) -> Result<String, String> {
    normalize_optional_file_path(value, "client certificate")
}

/// Normalize the optional FTPS client private key path.
pub fn normalize_client_key_path(value: &str) -> Result<String, String> {
    normalize_optional_file_path(value, "client private key")
}

fn normalize_optional_file_path(value: &str, label: &str) -> Result<String, String> {
    if value.chars().any(|ch| ch == '\0' || ch.is_control()) {
        return Err(format!(
            "Invalid {label} path: contains a forbidden character"
        ));
    }
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 4096 {
        return Err(format!("Invalid {label} path: path too long"));
    }
    if trimmed.ends_with('/') || trimmed.ends_with('\\') {
        return Err(format!(
            "Invalid {label} path: must name a file, not a directory"
        ));
    }
    Ok(trimmed.to_string())
}

/// Expand a leading `~` in a local CA certificate path.
pub(crate) fn expand_home_path(path: &str) -> Result<PathBuf, String> {
    expand_home_path_for(path, "CA certificate")
}

/// Expand a leading `~` in a local certificate/key path with a descriptive label.
pub(crate) fn expand_home_path_for(path: &str, label: &str) -> Result<PathBuf, String> {
    if path == "~" {
        return home_directory_path().ok_or_else(|| {
            format!("Cannot expand '~' in {label} path: home directory is not available")
        });
    }
    #[cfg(windows)]
    let rest = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"));
    #[cfg(not(windows))]
    let rest = path.strip_prefix("~/");
    if let Some(rest) = rest {
        let home = home_directory_path().ok_or_else(|| {
            format!("Cannot expand '~' in {label} path: home directory is not available")
        })?;
        return Ok(home.join(rest));
    }
    Ok(PathBuf::from(path))
}

fn home_directory_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let preferred = ["USERPROFILE", "HOME"];
    #[cfg(not(windows))]
    let preferred = ["HOME", "USERPROFILE"];
    preferred
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
}

/// Validate the FTPS data protection setting for a protocol. Empty or
/// "private" (`PROT P`, TLS-protected data) is the default for all protocols;
/// "clear" (`PROT C`, plaintext data) is only accepted for explicit and
/// implicit FTPS and is rejected for FTP/SFTP before saving or connecting.
pub fn validate_ftps_data_protection(
    protocol: RemoteProtocol,
    data_protection_text: &str,
) -> Result<FtpDataProtection, String> {
    let protection = FtpDataProtection::parse(data_protection_text)?;
    if !protocol.uses_tls() && protection == FtpDataProtection::Clear {
        return Err("PROT C (clear data protection) is only supported for FTPS".to_string());
    }
    Ok(protection)
}

/// Validate FTPS certificate options for a protocol. CA file paths and the
/// insecure verification override are only accepted for FTPS; for plain FTP
/// and SFTP they are rejected before saving or connecting.
pub fn validate_tls_options(
    protocol: RemoteProtocol,
    accept_invalid_certs: bool,
    ca_cert_path_text: &str,
) -> Result<(bool, String), String> {
    let ca_cert_path = normalize_ca_cert_path(ca_cert_path_text)?;
    if !protocol.uses_tls() {
        if accept_invalid_certs {
            return Err(
                "Disabling TLS certificate verification is only supported for FTPS".to_string(),
            );
        }
        if !ca_cert_path.is_empty() {
            return Err("CA certificate file is only supported for FTPS".to_string());
        }
    }
    Ok((accept_invalid_certs, ca_cert_path))
}

/// Validate FTPS client certificate authentication options.
///
/// Client certificate, client private key and passphrase are only accepted
/// for FTPS. When FTPS client authentication is used, both the certificate
/// PEM path and private key PEM path are required; the passphrase is stored
/// verbatim (never trimmed) and is only valid together with a private key.
/// Returns `(cert_path, key_path, passphrase)` normalized paths.
pub fn validate_client_auth_options(
    protocol: RemoteProtocol,
    client_cert_path_text: &str,
    client_key_path_text: &str,
    client_key_passphrase: &str,
) -> Result<(String, String, String), String> {
    let cert_path = normalize_client_cert_path(client_cert_path_text)?;
    let key_path = normalize_client_key_path(client_key_path_text)?;
    if !protocol.uses_tls() {
        if !cert_path.is_empty() || !key_path.is_empty() || !client_key_passphrase.is_empty() {
            return Err("Client certificate authentication is only supported for FTPS".to_string());
        }
        return Ok((String::new(), String::new(), String::new()));
    }
    if cert_path.is_empty() && key_path.is_empty() {
        if !client_key_passphrase.is_empty() {
            return Err(
                "Client key passphrase requires a client certificate and private key".to_string(),
            );
        }
        return Ok((String::new(), String::new(), String::new()));
    }
    if cert_path.is_empty() || key_path.is_empty() {
        return Err(
            "Client certificate and private key must both be specified for FTPS client authentication"
                .to_string(),
        );
    }
    Ok((cert_path, key_path, client_key_passphrase.to_string()))
}

/// Port field text after switching the quick-connect protocol.
///
/// Empty fields and the previous protocol's default port follow the new
/// protocol default (FTP 21 / explicit FTPS 21 / implicit FTPS 990 / SFTP 22);
/// a custom port is kept.
pub fn port_text_after_protocol_switch(
    current_text: &str,
    previous: RemoteProtocol,
    next: RemoteProtocol,
) -> String {
    let trimmed = current_text.trim();
    if trimmed.is_empty() || trimmed == previous.default_port().to_string() {
        next.default_port().to_string()
    } else {
        current_text.to_string()
    }
}

/// Resolve the quick-connect port, remote directory and key file fields.
///
/// Empty port/remote_dir fields keep the matching existing profile's values
/// (same name and protocol) and otherwise fall back to protocol defaults
/// (port 21/990/22, remote directory `/`). Non-empty fields are validated and
/// override any existing profile value.
///
/// The key file field is a credential like the password: empty text always
/// selects password authentication unless `use_ssh_agent` is enabled (it does
/// not fall back to an existing profile's key path). The key passphrase is
/// stored verbatim (never trimmed) and also not inherited from the existing
/// profile; an empty field means no passphrase. A non-empty key path, key
/// passphrase or `use_ssh_agent` is only accepted for SFTP; when both key path
/// and agent are given, the key file takes precedence at connect time.
pub fn resolve_quick_connect_settings(
    protocol: RemoteProtocol,
    port_text: &str,
    remote_dir_text: &str,
    key_path_text: &str,
    key_passphrase_text: &str,
    use_ssh_agent: bool,
    existing: Option<&RemoteConnection>,
) -> Result<QuickConnectSettings, String> {
    let matching = existing.filter(|old| {
        old.protocol_kind()
            .is_ok_and(|old_protocol| old_protocol == protocol)
    });
    let port = if port_text.trim().is_empty() {
        matching
            .map(|old| old.port)
            .filter(|&port| port != 0)
            .unwrap_or_else(|| protocol.default_port())
    } else {
        parse_remote_port(protocol, port_text)?
    };
    let remote_dir = if remote_dir_text.trim().is_empty() {
        match matching.map(|old| old.remote_dir.as_str()) {
            Some(dir) if !dir.trim().is_empty() => normalize_remote_dir(dir)?,
            _ => "/".to_string(),
        }
    } else {
        normalize_remote_dir(remote_dir_text)?
    };
    let key_path = normalize_key_path(key_path_text)?;
    if !key_path.is_empty() && protocol != RemoteProtocol::Sftp {
        return Err("Key file authentication is only supported for SFTP".to_string());
    }
    if !key_passphrase_text.is_empty() && protocol != RemoteProtocol::Sftp {
        return Err("Key passphrase is only supported for SFTP".to_string());
    }
    if use_ssh_agent && protocol != RemoteProtocol::Sftp {
        return Err("SSH agent authentication is only supported for SFTP".to_string());
    }
    Ok(QuickConnectSettings {
        port,
        remote_dir,
        key_path,
        key_passphrase: key_passphrase_text.to_string(),
        use_ssh_agent,
    })
}

/// Parent directory of a remote POSIX path, clamped at `/`.
pub fn parent_remote_path(pwd: &str) -> String {
    let mut parts: Vec<&str> = pwd.split('/').filter(|s| !s.is_empty()).collect();
    parts.pop();
    format!("/{}", parts.join("/"))
}

/// An active remote session over FTP or SFTP.
pub enum RemoteSession {
    Ftp(FtpSession),
    Sftp(SftpSession),
}

/// Result of an interactive remote connection attempt.
///
/// FTP connections always return `Connected`. SFTP returns `UnknownHostKey`
/// when the server key is not in `known_hosts`, so the UI can show the
/// fingerprint and ask the user before appending it (TOFU).
pub enum RemoteConnectOutcome {
    /// The connection is ready for listing and transfers.
    Connected(RemoteSession),
    /// The SFTP server host key is unknown and awaits user approval.
    UnknownHostKey(HostKeyChallenge),
}

/// Validate a profile's protocol and SFTP-only credentials before network I/O.
fn validate_remote_profile(conn: &RemoteConnection) -> Result<RemoteProtocol, String> {
    let key_path = normalize_key_path(&conn.key_path)?;
    let protocol = conn.protocol_kind()?;
    if protocol != RemoteProtocol::Sftp {
        if !key_path.is_empty() {
            return Err("Key file authentication is only supported for SFTP".to_string());
        }
        if !conn.key_passphrase.is_empty() {
            return Err("Key passphrase is only supported for SFTP".to_string());
        }
        if conn.use_ssh_agent {
            return Err("SSH agent authentication is only supported for SFTP".to_string());
        }
    }
    let _ = validate_tls_options(protocol, conn.accept_invalid_certs, &conn.ca_cert_path)?;
    let _ = validate_client_auth_options(
        protocol,
        &conn.client_cert_path,
        &conn.client_key_path,
        &conn.client_key_passphrase,
    )?;
    let _ = validate_ftps_data_protection(protocol, &conn.data_protection)?;
    validate_ftp_data_mode(protocol, conn.passive)?;
    Ok(protocol)
}

impl RemoteSession {
    /// Connect using the profile's protocol ("ftp", "ftps", "ftpsi" or
    /// "sftp").
    ///
    /// Key file paths are validated on every connection path; FTP/FTPS profiles
    /// with a key path, key passphrase or ssh-agent authentication are rejected
    /// before any network I/O. SFTP host keys use strict verification: unknown
    /// keys are rejected and never learned automatically.
    pub fn connect(conn: &RemoteConnection) -> Result<Self, String> {
        match validate_remote_profile(conn)? {
            RemoteProtocol::Ftp | RemoteProtocol::Ftps | RemoteProtocol::Ftpsi => {
                FtpSession::connect(conn).map(Self::Ftp)
            }
            RemoteProtocol::Sftp => SftpSession::connect(conn).map(Self::Sftp),
        }
    }

    /// Connect for interactive use (the UI confirmation flow).
    ///
    /// Unlike [`Self::connect`], an unknown SFTP host key is returned as
    /// [`RemoteConnectOutcome::UnknownHostKey`] with its SHA256 fingerprint and
    /// key type so the user can approve or reject it. Changed keys, unreadable
    /// or malformed `known_hosts` files and all FTP profiles behave exactly
    /// like [`Self::connect`].
    pub fn connect_interactive(conn: &RemoteConnection) -> Result<RemoteConnectOutcome, String> {
        match validate_remote_profile(conn)? {
            RemoteProtocol::Ftp | RemoteProtocol::Ftps | RemoteProtocol::Ftpsi => {
                FtpSession::connect(conn)
                    .map(|session| RemoteConnectOutcome::Connected(Self::Ftp(session)))
            }
            RemoteProtocol::Sftp => match SftpSession::connect_interactive(conn)? {
                SftpConnectOutcome::Connected(session) => {
                    Ok(RemoteConnectOutcome::Connected(Self::Sftp(session)))
                }
                SftpConnectOutcome::UnknownHostKey(challenge) => {
                    Ok(RemoteConnectOutcome::UnknownHostKey(challenge))
                }
            },
        }
    }

    /// Protocol of this active session.
    pub fn protocol(&self) -> RemoteProtocol {
        match self {
            Self::Ftp(session) => session.protocol,
            Self::Sftp(_) => RemoteProtocol::Sftp,
        }
    }

    /// Current remote directory.
    pub fn pwd(&self) -> &str {
        match self {
            Self::Ftp(session) => &session.pwd,
            Self::Sftp(session) => &session.pwd,
        }
    }

    /// Change remote directory.
    pub fn cwd(&mut self, dir: &str) -> Result<(), String> {
        match self {
            Self::Ftp(session) => session.cwd(dir),
            Self::Sftp(session) => session.cwd(dir),
        }
    }

    /// List the current directory.
    pub fn list(&mut self) -> Result<Vec<RemoteFile>, String> {
        match self {
            Self::Ftp(session) => session.list(),
            Self::Sftp(session) => session.list(),
        }
    }

    /// Download a remote file into memory (64 MiB in-memory cap).
    pub fn retrieve(&mut self, remote_path: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::Ftp(session) => session.retrieve(remote_path),
            Self::Sftp(session) => session.retrieve(remote_path),
        }
    }

    /// Stream a remote file into `writer` in chunks using `options`.
    pub fn download_to_writer<W: Write>(
        &mut self,
        remote_path: &str,
        writer: &mut W,
        options: DownloadOptions,
    ) -> Result<u64, String> {
        match self {
            Self::Ftp(session) => session.download_to_writer(remote_path, writer, options),
            Self::Sftp(session) => session.download_to_writer(remote_path, writer, options),
        }
    }

    /// Stream a remote file into `local_path` through a private (0600)
    /// sibling temporary file and atomically replace the target on success.
    /// Symlink targets are refused and the temporary file is removed on any
    /// failure. Returns the number of bytes written.
    pub fn download_to_file(
        &mut self,
        remote_path: &str,
        local_path: &Path,
        options: DownloadOptions,
    ) -> Result<u64, String> {
        let mut file =
            crate::atomic::AtomicPrivateFile::create(local_path).map_err(|e| e.to_string())?;
        let bytes = self.download_to_writer(remote_path, &mut file, options)?;
        file.finish()
            .map_err(|e| format!("Download write failed: {e}"))?;
        Ok(bytes)
    }

    /// Upload data to a remote file.
    pub fn store(&mut self, remote_path: &str, data: &[u8]) -> Result<(), String> {
        match self {
            Self::Ftp(session) => session.store(remote_path, data),
            Self::Sftp(session) => session.store(remote_path, data),
        }
    }

    /// Delete a remote file.
    pub fn delete(&mut self, remote_path: &str) -> Result<(), String> {
        match self {
            Self::Ftp(session) => session.delete(remote_path),
            Self::Sftp(session) => session.delete(remote_path),
        }
    }

    /// Create a remote directory.
    pub fn mkdir(&mut self, dir: &str) -> Result<(), String> {
        match self {
            Self::Ftp(session) => session.mkdir(dir),
            Self::Sftp(session) => session.mkdir(dir),
        }
    }

    /// Remove a remote directory.
    pub fn rmdir(&mut self, dir: &str) -> Result<(), String> {
        match self {
            Self::Ftp(session) => session.rmdir(dir),
            Self::Sftp(session) => session.rmdir(dir),
        }
    }

    /// Gracefully close the connection.
    pub fn quit(&mut self) {
        match self {
            Self::Ftp(session) => session.quit(),
            Self::Sftp(session) => session.quit(),
        }
    }
}

/// Data endpoint negotiated for one FTP transfer.
enum DataEndpoint {
    /// Passive mode: client connects to the server's address.
    Passive(SocketAddr),
    /// Active mode: server connects to the client's listening socket.
    Active(TcpListener),
}

/// Validate the FTP data connection mode for a protocol. Active mode uses the
/// FTP data channel (PORT/EPRT), so it is only valid for FTP and FTPS.
pub fn validate_ftp_data_mode(protocol: RemoteProtocol, passive: bool) -> Result<(), String> {
    if protocol == RemoteProtocol::Sftp && !passive {
        return Err("Active FTP mode is only supported for FTP/FTPS".to_string());
    }
    Ok(())
}

/// Build the active-mode command for the local address: `PORT` for IPv4
/// (RFC 959) and `EPRT |2|addr|port|` for IPv6 (RFC 2428).
fn active_mode_command(ip: IpAddr, port: u16) -> Result<String, String> {
    if port == 0 {
        return Err("Invalid active mode port: 0".to_string());
    }
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            Ok(format!(
                "PORT {},{},{},{},{},{}",
                o[0],
                o[1],
                o[2],
                o[3],
                port / 256,
                port % 256
            ))
        }
        IpAddr::V6(v6) => Ok(format!("EPRT |2|{}|{}|", v6, port)),
    }
}

/// Accept one incoming active-mode data connection with a bounded wait and
/// verify that it comes from the control connection's peer IP.
fn accept_active_data_connection(
    listener: TcpListener,
    expected_peer: Option<IpAddr>,
    label: &str,
    timeout: Duration,
) -> Result<TcpStream, String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("{label} active data listener setup failed: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((stream, peer)) => {
                if let Some(expected) = expected_peer
                    && peer.ip() != expected
                {
                    return Err(format!(
                        "Active data connection rejected from unexpected peer {peer}"
                    ));
                }
                // On Windows an accepted socket inherits the listener's
                // non-blocking mode, unlike POSIX. Reset it so subsequent data
                // transfers and TLS handshakes block instead of failing with
                // WouldBlock (os error 10035).
                stream
                    .set_nonblocking(false)
                    .map_err(|e| format!("{label} active data stream setup failed: {e}"))?;
                return Ok(stream);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let now = Instant::now();
                if now >= deadline {
                    return Err(format!(
                        "{label} active data connection timed out after {} seconds",
                        timeout.as_secs()
                    ));
                }
                let remaining = deadline.saturating_duration_since(now);
                std::thread::sleep(remaining.min(Duration::from_millis(10)));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("{label} active data connection failed: {e}")),
        }
    }
}

/// Parse an EPSV reply (`229 Entering Extended Passive Mode (|||port|)`) into
/// the advertised port. The host is always taken from the control connection.
fn parse_epsv_response(resp: &str) -> Option<u16> {
    let paren = resp.find('(')?;
    let rest = &resp[paren + 1..];
    let close_rel = rest.find(')')?;
    let inner = &rest[..close_rel];
    let delimiter = inner.chars().next()?;
    if !delimiter.is_ascii_graphic() || delimiter.is_ascii_digit() {
        return None;
    }
    let fields: Vec<&str> = inner.split(delimiter).collect();
    if fields.len() != 5 || !fields[1].is_empty() || !fields[2].is_empty() {
        return None;
    }
    let port = fields[3].parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }
    Some(port)
}

/// Parse a PASV reply (`227 Entering Passive Mode (h1,h2,h3,h4,p1,p2).`) into
/// `host:port`. The `)` is looked up after the `(` so a stray `)` earlier in
/// the line cannot invert the slice, and the port halves are range-checked
/// before the `p1 * 256 + p2` arithmetic.
///
/// If the server returns `0.0.0.0` (common in NAT environments), fall back to
/// the control connection's IP address.
fn parse_pasv_response(resp: &str, control_addr: Option<&SocketAddr>) -> Option<String> {
    let paren = resp.find('(')?;
    let rest = &resp[paren + 1..];
    let rel = rest.find(')')?;
    let close = paren + 1 + rel;
    let nums: Vec<&str> = resp[paren + 1..close].split(',').collect();
    if nums.len() != 6 {
        return None;
    }
    let p1 = nums[4].trim().parse::<u32>().ok()?;
    let p2 = nums[5].trim().parse::<u32>().ok()?;
    if p1 > 255 || p2 > 255 {
        return None;
    }
    let host = format!("{}.{}.{}.{}", nums[0], nums[1], nums[2], nums[3]);
    let port = p1 * 256 + p2;
    if port == 0 {
        return None;
    }
    // Ignore the host advertised in PASV and always use the control
    // connection's peer IP, preventing FTP bounce / SSRF to other hosts.
    if let Some(addr) = control_addr {
        return Some(format!("{}:{}", addr.ip(), port));
    }
    if host == "0.0.0.0" {
        Some(format!("127.0.0.1:{port}"))
    } else {
        Some(format!("{host}:{port}"))
    }
}

/// Parse a Unix-style `ls -l` listing into structured entries.
fn parse_list_output(lines: &[String]) -> Vec<RemoteFile> {
    let mut files = Vec::new();
    for line in lines {
        let line = line.trim();
        if line.is_empty() || line.starts_with("total") {
            continue;
        }
        let is_dir = line.starts_with('d');
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 9 {
            // Try Windows FTP listing format: "02-04-24  10:30AM       <DIR>          folder name"
            let win_parts: Vec<&str> = line.split_whitespace().collect();
            if win_parts.len() >= 3 && win_parts.contains(&"<DIR>") {
                // Name is everything after the last column of metadata.
                // The metadata columns are: date, time, <DIR>, size (if present).
                // The date/time have fixed width; after them "<DIR>" or a size
                // precedes the name.
                let name_start = win_parts
                    .iter()
                    .position(|&s| s == "<DIR>")
                    .map(|i| i + 1)
                    .unwrap_or(win_parts.len().max(1) - 1);
                let name = win_parts[name_start..].join(" ");
                files.push(RemoteFile {
                    name: name.trim().to_string(),
                    is_dir: true,
                    size: 0,
                    mod_time: None,
                });
            } else if win_parts.len() >= 4 {
                // Non-directory: columns are date, time, size, name...
                let name = win_parts[3..].join(" ");
                let size = win_parts
                    .get(2)
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                files.push(RemoteFile {
                    name: name.trim().to_string(),
                    is_dir: false,
                    size,
                    mod_time: Some(win_parts[..2].join(" ")),
                });
            }
            continue;
        }
        let size = parts[4].parse::<u64>().unwrap_or(0);
        // Name starts at column 8 (0-indexed).  For symlinks the listing
        // contains `name -> target`; strip the arrow to get the link name.
        let name_field = parts[8..].join(" ");
        let name = if line.starts_with('l') {
            name_field
                .split(" -> ")
                .next()
                .unwrap_or(&name_field)
                .to_string()
        } else {
            name_field
        };
        files.push(RemoteFile {
            name,
            is_dir,
            size,
            mod_time: Some(format!("{} {} {}", parts[5], parts[6], parts[7])),
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use std::fs;

    #[test]
    fn parses_a_normal_pasv_reply() {
        assert_eq!(
            parse_pasv_response("227 Entering Passive Mode (192,168,0,1,10,20).", None).as_deref(),
            Some("192.168.0.1:2580")
        );
    }

    #[test]
    fn pasv_reply_with_a_stray_close_paren_before_open_does_not_panic() {
        // `resp.find(')')` used to find this early `)`, making the slice start
        // after its end.
        assert_eq!(
            parse_pasv_response("227 )bad(1,2,3,4,5,6)", None).as_deref(),
            Some("1.2.3.4:1286")
        );
    }

    #[test]
    fn pasv_uses_control_peer_ip_and_rejects_zero_port() {
        let control: SocketAddr = "10.0.0.5:2121".parse().unwrap();
        assert_eq!(
            parse_pasv_response("227 (127,0,0,1,10,20)", Some(&control)).as_deref(),
            Some("10.0.0.5:2580")
        );
        assert_eq!(parse_pasv_response("227 (1,2,3,4,0,0)", None), None);
    }

    #[test]
    fn rejects_out_of_range_or_malformed_pasv_replies() {
        // p1 > 255 must not overflow the port arithmetic.
        assert_eq!(parse_pasv_response("227 (1,2,3,4,300,1)", None), None);
        assert_eq!(parse_pasv_response("227 (1,2,3)", None), None);
        assert_eq!(parse_pasv_response("227 no parentheses", None), None);
        assert_eq!(parse_pasv_response("227 (1,2,3,4,x,6)", None), None);
    }

    /// A session connected to a local server that sends `payload` once, then
    /// closes. Returns the session and the server thread handle.
    fn session_with(payload: &'static [u8]) -> (FtpSession, std::thread::JoinHandle<()>) {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = sock.write_all(payload);
        });
        let stream = TcpStream::connect(addr).unwrap();
        // Guard against a regression hanging the suite.
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let session = FtpSession {
            reader: BufReader::new(FtpStream::plain(stream)),
            authenticated: false,
            pwd: "/".to_string(),
            control_addr: None,
            local_addr: None,
            protocol: RemoteProtocol::Ftp,
            passive: true,
            data_protection: FtpDataProtection::Private,
            tls: None,
        };
        (session, handle)
    }

    #[test]
    fn reads_a_multiline_response() {
        let (mut session, handle) = session_with(b"220-Welcome\r\n220 Ready\r\n");
        assert_eq!(session.read_response().unwrap(), "220-Welcome\n220 Ready");
        handle.join().unwrap();
    }

    #[test]
    fn consecutive_responses_are_not_lost() {
        // Both lines arrive in one write; the second must still be readable.
        let (mut session, handle) = session_with(b"220 first\r\n331 second\r\n");
        assert_eq!(session.read_response().unwrap(), "220 first");
        assert_eq!(session.read_response().unwrap(), "331 second");
        handle.join().unwrap();
    }

    #[test]
    fn parse_unix_list_output() {
        let lines = vec![
            "total 42".to_string(),
            "drwxr-xr-x 2 user group 4096 Jan 15 10:30 folder".to_string(),
            "-rw-r--r-- 1 user group  123 Jan 15 10:31 file.txt".to_string(),
            "lrwxrwxrwx 1 user group   10 Jan 15 10:32 link -> target".to_string(),
        ];
        let files = parse_list_output(&lines);
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].name, "folder");
        assert!(files[0].is_dir);
        assert_eq!(files[1].name, "file.txt");
        assert!(!files[1].is_dir);
        assert_eq!(files[1].size, 123);
        // Symlink name must not include the " -> target" arrow.
        assert_eq!(files[2].name, "link");
        assert!(!files[2].is_dir);
    }

    #[test]
    fn parse_symlink_with_spaces_keeps_only_the_link_name() {
        let lines = vec![
            "lrwxrwxrwx 1 user group   10 Jan 15 10:32 my link -> /very long target/file.txt"
                .to_string(),
            "lrwxrwxrwx 1 user group   10 Jan 15 10:32 arrow -> -> target".to_string(),
        ];
        let files = parse_list_output(&lines);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name, "my link");
        assert_eq!(files[1].name, "arrow");
        assert!(!files[0].is_dir);
    }

    #[test]
    fn parse_windows_list_output() {
        let lines = vec![
            "02-04-24  10:30AM       <DIR>          folder".to_string(),
            "02-04-24  10:31AM                 456 file.txt".to_string(),
        ];
        let files = parse_list_output(&lines);
        assert_eq!(files.len(), 2);
        assert!(files[0].is_dir);
        assert!(!files[1].is_dir);
        assert_eq!(files[1].size, 456);
    }

    #[test]
    fn parse_windows_short_line_does_not_panic() {
        // A 3-column non-DIR line must not cause index-out-of-bounds.
        let files = parse_list_output(&["01-01-24  12:00PM  123".to_string()]);
        assert!(files.is_empty(), "short line silently skipped: {files:?}");
    }

    #[test]
    fn empty_list() {
        assert!(parse_list_output(&[]).is_empty());
    }

    #[test]
    fn protocol_selection_and_default_ports() {
        assert_eq!(RemoteProtocol::parse("ftp").unwrap(), RemoteProtocol::Ftp);
        assert_eq!(RemoteProtocol::parse("FTP").unwrap(), RemoteProtocol::Ftp);
        assert_eq!(
            RemoteProtocol::parse(" sftp ").unwrap(),
            RemoteProtocol::Sftp
        );
        assert_eq!(RemoteProtocol::parse("SFTP").unwrap(), RemoteProtocol::Sftp);
        assert_eq!(RemoteProtocol::parse("").unwrap(), RemoteProtocol::Ftp);
        assert!(RemoteProtocol::parse("scp").is_err());
        assert_eq!(RemoteProtocol::Ftp.default_port(), 21);
        assert_eq!(RemoteProtocol::Sftp.default_port(), 22);
        assert_eq!(RemoteProtocol::Sftp.as_str(), "sftp");
        assert_eq!(RemoteProtocol::Sftp.label(), "SFTP");
    }

    #[test]
    fn connection_defaults_and_serde_backward_compatibility() {
        let default = RemoteConnection::default();
        assert_eq!(default.protocol, "ftp");
        assert_eq!(default.port, 21);
        assert_eq!(default.protocol_kind().unwrap(), RemoteProtocol::Ftp);

        // Older profiles may omit newer fields; defaults must stay FTP/21.
        let legacy: RemoteConnection =
            serde_json::from_str(r#"{"name":"old","host":"example.com"}"#).unwrap();
        assert_eq!(legacy.protocol, "ftp");
        assert_eq!(legacy.port, 21);
        assert_eq!(legacy.remote_dir, "/");
        assert_eq!(legacy.key_path, "");
        assert_eq!(legacy.key_passphrase, "");
        assert!(!legacy.use_ssh_agent);
        assert_eq!(legacy.data_protection, "private");

        let sftp: RemoteConnection = serde_json::from_str(
            r#"{"name":"ssh","host":"example.com","port":2222,"username":"u","password":"p","remote_dir":"/srv","protocol":"sftp","key_path":"/home/u/.ssh/id_ed25519","key_passphrase":"key secret"}"#,
        )
        .unwrap();
        assert_eq!(sftp.protocol_kind().unwrap(), RemoteProtocol::Sftp);
        assert_eq!(sftp.port, 2222);
        assert_eq!(sftp.key_path, "/home/u/.ssh/id_ed25519");
        assert_eq!(sftp.key_passphrase, "key secret");
        assert!(!sftp.use_ssh_agent);
        let roundtrip = serde_json::to_string(&sftp).unwrap();
        assert_eq!(
            serde_json::from_str::<RemoteConnection>(&roundtrip).unwrap(),
            sftp
        );

        let agent: RemoteConnection = serde_json::from_str(
            r#"{"name":"agent","host":"example.com","protocol":"sftp","use_ssh_agent":true}"#,
        )
        .unwrap();
        assert!(agent.use_ssh_agent);
        let roundtrip = serde_json::to_string(&agent).unwrap();
        assert_eq!(
            serde_json::from_str::<RemoteConnection>(&roundtrip).unwrap(),
            agent
        );
    }

    #[test]
    fn validate_remote_name_and_path_reject_traversal_and_controls() {
        assert!(validate_remote_name("notes.txt").is_ok());
        for bad in ["", ".", "..", "a/b", "../x", "a\\b", "a\0b", "line\nbreak"] {
            assert!(validate_remote_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_remote_path("/home/user/file.txt").is_ok());
        assert!(validate_remote_path("relative/file.txt").is_ok());
        for bad in ["", "/a/../b", "../secret", "/a\\b", "/a\0b", "/a\nb"] {
            assert!(validate_remote_path(bad).is_err(), "{bad:?}");
        }
        let debug = format!(
            "{:?}",
            RemoteConnection {
                name: "n".to_string(),
                host: "h".to_string(),
                username: "u".to_string(),
                password: "secret".to_string(),
                key_path: "/home/u/.ssh/id_ed25519".to_string(),
                key_passphrase: "key-secret-phrase".to_string(),
                use_ssh_agent: true,
                ..RemoteConnection::default()
            }
        );
        assert!(!debug.contains("secret"), "{debug}");
        assert!(!debug.contains("key-secret-phrase"), "{debug}");
        assert!(debug.contains("***"), "{debug}");
        assert!(debug.contains("key_passphrase: \"***\""), "{debug}");
        assert!(debug.contains("/home/u/.ssh/id_ed25519"), "{debug}");
        assert!(debug.contains("use_ssh_agent: true"), "{debug}");
    }

    #[test]
    fn remote_path_helpers_match_ftp_listing_semantics() {
        assert_eq!(join_remote_path("/", "file.txt"), "/file.txt");
        assert_eq!(
            join_remote_path("/home/user", "file.txt"),
            "/home/user/file.txt"
        );
        assert_eq!(
            join_remote_path("/home/user/", "file.txt"),
            "/home/user/file.txt"
        );
        assert_eq!(join_remote_path("/home/user", "/etc/hosts"), "/etc/hosts");
        assert_eq!(parent_remote_path("/home/user"), "/home");
        assert_eq!(parent_remote_path("/home"), "/");
        assert_eq!(parent_remote_path("/"), "/");
        assert_eq!(parent_remote_path("relative/dir"), "/relative");
    }

    #[test]
    fn quick_connect_port_field_follows_defaults_and_keeps_custom_values() {
        use RemoteProtocol::{Ftp, Sftp};
        assert_eq!(port_text_after_protocol_switch("", Ftp, Sftp), "22");
        assert_eq!(port_text_after_protocol_switch("21", Ftp, Sftp), "22");
        assert_eq!(port_text_after_protocol_switch(" 21 ", Ftp, Sftp), "22");
        assert_eq!(port_text_after_protocol_switch("22", Sftp, Ftp), "21");
        assert_eq!(port_text_after_protocol_switch("2222", Ftp, Sftp), "2222");
        assert_eq!(port_text_after_protocol_switch("2121", Sftp, Ftp), "2121");
        assert_eq!(port_text_after_protocol_switch("", Sftp, Sftp), "22");
        assert_eq!(port_text_after_protocol_switch("21", Ftp, Ftp), "21");
    }

    #[test]
    fn quick_connect_resolves_custom_and_default_settings() {
        use RemoteProtocol::{Ftp, Sftp};
        assert_eq!(
            resolve_quick_connect_settings(Sftp, "", "", "", "", false, None).unwrap(),
            QuickConnectSettings {
                port: 22,
                remote_dir: "/".to_string(),
                key_path: String::new(),
                key_passphrase: String::new(),
                use_ssh_agent: false,
            }
        );
        assert_eq!(
            resolve_quick_connect_settings(Ftp, "  ", " ", "  ", "", false, None).unwrap(),
            QuickConnectSettings {
                port: 21,
                remote_dir: "/".to_string(),
                key_path: String::new(),
                key_passphrase: String::new(),
                use_ssh_agent: false,
            }
        );

        let custom = resolve_quick_connect_settings(
            Sftp,
            " 2222 ",
            " /srv/app ",
            " /home/u/.ssh/id_ed25519 ",
            " pass phrase ",
            false,
            None,
        )
        .unwrap();
        assert_eq!(custom.port, 2222);
        assert_eq!(custom.remote_dir, "/srv/app");
        assert_eq!(custom.key_path, "/home/u/.ssh/id_ed25519");
        assert_eq!(custom.key_passphrase, " pass phrase ");
        assert!(!custom.use_ssh_agent);
        let debug = format!("{custom:?}");
        assert!(debug.contains("key_passphrase: \"***\""), "{debug}");
        assert!(!debug.contains("pass phrase"), "{debug}");

        let agent =
            resolve_quick_connect_settings(Sftp, "2222", "/srv", "", "", true, None).unwrap();
        assert_eq!(agent.port, 2222);
        assert_eq!(agent.remote_dir, "/srv");
        assert_eq!(agent.key_path, "");
        assert_eq!(agent.key_passphrase, "");
        assert!(agent.use_ssh_agent);
        assert_eq!(parse_remote_port(Sftp, "").unwrap(), 22);
        assert_eq!(parse_remote_port(Ftp, "2121").unwrap(), 2121);
        assert_eq!(normalize_remote_dir("").unwrap(), "/");
        assert_eq!(normalize_remote_dir("/home/user").unwrap(), "/home/user");
        assert_eq!(normalize_key_path("").unwrap(), "");
        assert_eq!(normalize_key_path("  ").unwrap(), "");
        assert_eq!(
            normalize_key_path(" ~/.ssh/id_ed25519 ").unwrap(),
            "~/.ssh/id_ed25519"
        );

        for bad in ["0", "65536", "abc", "-1", "22x", "22 22"] {
            assert!(
                resolve_quick_connect_settings(Sftp, bad, "", "", "", false, None).is_err(),
                "port {bad:?}"
            );
        }
        for bad in ["../secret", "/a/../b", "/a\\b", "/a\0b", "/a\nb"] {
            assert!(
                resolve_quick_connect_settings(Sftp, "22", bad, "", "", false, None).is_err(),
                "dir {bad:?}"
            );
        }
        for bad in [
            "/home/u/\0key",
            "/home/u/\nkey",
            "/home/u/key\n",
            "/home/u/",
            "/home/u\\",
        ] {
            assert!(
                resolve_quick_connect_settings(Sftp, "22", "/", bad, "", false, None).is_err(),
                "key {bad:?}"
            );
        }
        let long_key = format!("/home/u/{}", "a".repeat(4096));
        assert!(
            resolve_quick_connect_settings(Sftp, "22", "/", &long_key, "", false, None).is_err()
        );
        // Key file authentication is SFTP-only.
        assert!(
            resolve_quick_connect_settings(Ftp, "21", "/", "/home/u/id", "", false, None).is_err()
        );
        // ssh-agent authentication is SFTP-only.
        let error = resolve_quick_connect_settings(Ftp, "21", "/", "", "", true, None).unwrap_err();
        assert!(error.contains("SSH agent"), "{error}");
        // Key passphrases are SFTP-only too.
        let error =
            resolve_quick_connect_settings(Ftp, "21", "/", "", "secret-phrase", false, None)
                .unwrap_err();
        assert!(error.contains("passphrase"), "{error}");
        assert!(!error.contains("secret-phrase"), "{error}");
        // Both methods are kept; the key file takes precedence at connect time.
        let both = resolve_quick_connect_settings(
            Sftp,
            "22",
            "/",
            "/home/u/.ssh/id_ed25519",
            "secret-phrase",
            true,
            None,
        )
        .unwrap();
        assert!(both.use_ssh_agent);
        assert_eq!(both.key_path, "/home/u/.ssh/id_ed25519");
        assert_eq!(both.key_passphrase, "secret-phrase");
    }

    #[test]
    fn quick_connect_empty_fields_keep_existing_profile_values() {
        use RemoteProtocol::{Ftp, Sftp};
        let existing = RemoteConnection {
            name: "srv".to_string(),
            host: "example.com".to_string(),
            port: 2222,
            username: "u".to_string(),
            password: "p".to_string(),
            remote_dir: "/srv/data".to_string(),
            protocol: "sftp".to_string(),
            key_path: "/home/u/.ssh/id_ed25519".to_string(),
            key_passphrase: "old passphrase".to_string(),
            use_ssh_agent: true,
            ..RemoteConnection::default()
        };
        let kept =
            resolve_quick_connect_settings(Sftp, "", "", "", "", false, Some(&existing)).unwrap();
        assert_eq!(
            kept,
            QuickConnectSettings {
                port: 2222,
                remote_dir: "/srv/data".to_string(),
                key_path: String::new(),
                key_passphrase: String::new(),
                use_ssh_agent: false,
            }
        );

        let kept_agent =
            resolve_quick_connect_settings(Sftp, "", "", "", "", true, Some(&existing)).unwrap();
        assert!(kept_agent.use_ssh_agent);
        assert_eq!(kept_agent.key_path, "");
        assert_eq!(kept_agent.key_passphrase, "");
        assert_eq!(kept.key_passphrase, "");

        // Explicit form values override the existing profile.
        let overridden = resolve_quick_connect_settings(
            Sftp,
            "2200",
            "/home/u",
            "/home/u/.ssh/id_rsa",
            "new passphrase",
            false,
            Some(&existing),
        )
        .unwrap();
        assert_eq!(overridden.port, 2200);
        assert_eq!(overridden.remote_dir, "/home/u");
        assert_eq!(overridden.key_path, "/home/u/.ssh/id_rsa");
        assert_eq!(overridden.key_passphrase, "new passphrase");
        assert!(!overridden.use_ssh_agent);

        // A profile for another protocol is not reused.
        let other =
            resolve_quick_connect_settings(Ftp, "", "", "", "", false, Some(&existing)).unwrap();
        assert_eq!(
            other,
            QuickConnectSettings {
                port: 21,
                remote_dir: "/".to_string(),
                key_path: String::new(),
                key_passphrase: String::new(),
                use_ssh_agent: false,
            }
        );

        // A legacy profile without port/remote_dir falls back to defaults.
        let legacy = RemoteConnection {
            name: "old".to_string(),
            host: "example.com".to_string(),
            port: 0,
            remote_dir: String::new(),
            ..RemoteConnection::default()
        };
        let fallback =
            resolve_quick_connect_settings(Ftp, "", "", "", "", false, Some(&legacy)).unwrap();
        assert_eq!(fallback.port, 21);
        assert_eq!(fallback.remote_dir, "/");
        assert_eq!(fallback.key_path, "");
        assert!(!fallback.use_ssh_agent);

        // Invalid values carried by an existing profile are rejected rather
        // than passed through when the form fields are left empty.
        let corrupted = RemoteConnection {
            name: "bad".to_string(),
            host: "example.com".to_string(),
            port: 22,
            remote_dir: "../secret".to_string(),
            protocol: "sftp".to_string(),
            ..RemoteConnection::default()
        };
        assert!(
            resolve_quick_connect_settings(Sftp, "", "", "", "", false, Some(&corrupted)).is_err()
        );
        let bad_dir = RemoteConnection {
            remote_dir: "/a\\b".to_string(),
            ..corrupted
        };
        assert!(
            resolve_quick_connect_settings(Sftp, "", "", "", "", false, Some(&bad_dir)).is_err()
        );
    }

    #[test]
    fn save_and_load_connections() {
        let dir = std::env::temp_dir().join(format!("npp-ftp-{}", std::process::id()));
        let previous = std::env::var_os("NPP_CONFIG_DIR");
        unsafe {
            std::env::set_var("NPP_CONFIG_DIR", dir.to_str().unwrap_or(""));
        }
        let conns = vec![
            RemoteConnection {
                name: "test-server".to_string(),
                host: "example.com".to_string(),
                port: 21,
                username: "user".to_string(),
                password: "pass".to_string(),
                remote_dir: "/pub".to_string(),
                protocol: "ftp".to_string(),
                key_path: String::new(),
                key_passphrase: String::new(),
                use_ssh_agent: false,
                ..RemoteConnection::default()
            },
            RemoteConnection {
                name: "active-ftp".to_string(),
                host: "active.example.com".to_string(),
                port: 2121,
                username: "user".to_string(),
                password: "pass".to_string(),
                remote_dir: "/pub".to_string(),
                protocol: "ftp".to_string(),
                passive: false,
                ..RemoteConnection::default()
            },
            RemoteConnection {
                name: "ftps-clear".to_string(),
                host: "ftps.example.com".to_string(),
                port: 21,
                username: "user".to_string(),
                password: "pass".to_string(),
                remote_dir: "/pub".to_string(),
                protocol: "ftps".to_string(),
                data_protection: "clear".to_string(),
                ..RemoteConnection::default()
            },
            RemoteConnection {
                name: "ssh-server".to_string(),
                host: "sftp.example.com".to_string(),
                port: 22,
                username: "user".to_string(),
                password: "pass".to_string(),
                remote_dir: "/srv".to_string(),
                protocol: "sftp".to_string(),
                key_path: String::new(),
                key_passphrase: String::new(),
                use_ssh_agent: false,
                ..RemoteConnection::default()
            },
            RemoteConnection {
                name: "custom-sftp".to_string(),
                host: "sftp.example.com".to_string(),
                port: 2222,
                username: "user".to_string(),
                password: "pass".to_string(),
                remote_dir: "/srv/app".to_string(),
                protocol: "sftp".to_string(),
                key_path: "/home/user/.ssh/id_ed25519".to_string(),
                key_passphrase: "key passphrase".to_string(),
                use_ssh_agent: false,
                ..RemoteConnection::default()
            },
            RemoteConnection {
                name: "agent-sftp".to_string(),
                host: "sftp.example.com".to_string(),
                port: 22,
                username: "user".to_string(),
                password: String::new(),
                remote_dir: "/srv".to_string(),
                protocol: "sftp".to_string(),
                key_path: String::new(),
                key_passphrase: String::new(),
                use_ssh_agent: true,
                ..RemoteConnection::default()
            },
        ];
        save_connections(&conns).unwrap();
        let loaded = load_connections();
        assert_eq!(loaded, conns);
        // Restore the process-global variable so parallel tests are unaffected.
        unsafe {
            match previous {
                Some(value) => std::env::set_var("NPP_CONFIG_DIR", value),
                None => std::env::remove_var("NPP_CONFIG_DIR"),
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn session_connect_rejects_ftp_profile_with_key_path() {
        let conn = RemoteConnection {
            name: "ftp-key".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1,
            username: "u".to_string(),
            password: "secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            key_path: "/home/u/.ssh/id_ed25519".to_string(),
            key_passphrase: String::new(),
            use_ssh_agent: false,
            ..RemoteConnection::default()
        };
        let error = match RemoteSession::connect(&conn) {
            Ok(_) => panic!("FTP profile with key_path must be rejected"),
            Err(error) => error,
        };
        assert!(
            error.contains("only supported for SFTP"),
            "unexpected error: {error}"
        );
        assert!(!error.contains("secret-password"), "{error}");

        let invalid = RemoteConnection {
            key_path: "/home/u/id\nkey".to_string(),
            ..conn.clone()
        };
        let error = match RemoteSession::connect(&invalid) {
            Ok(_) => panic!("invalid key path must be rejected"),
            Err(error) => error,
        };
        assert!(error.contains("Invalid key file path"), "{error}");

        // FTP profiles enabling ssh-agent are rejected before any network I/O.
        let agent_ftp = RemoteConnection {
            name: "ftp-agent".to_string(),
            key_path: String::new(),
            use_ssh_agent: true,
            ..conn
        };
        let error = match RemoteSession::connect(&agent_ftp) {
            Ok(_) => panic!("FTP profile with use_ssh_agent must be rejected"),
            Err(error) => error,
        };
        assert!(error.contains("SSH agent"), "unexpected error: {error}");
        assert!(error.contains("only supported for SFTP"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");

        // FTP profiles with only a key passphrase are rejected before network I/O.
        let passphrase_ftp = RemoteConnection {
            name: "ftp-passphrase".to_string(),
            key_path: String::new(),
            key_passphrase: "secret-key-passphrase".to_string(),
            use_ssh_agent: false,
            ..agent_ftp
        };
        let error = match RemoteSession::connect(&passphrase_ftp) {
            Ok(_) => panic!("FTP profile with key_passphrase must be rejected"),
            Err(error) => error,
        };
        assert!(error.contains("passphrase"), "unexpected error: {error}");
        assert!(error.contains("only supported for SFTP"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        assert!(!error.contains("secret-key-passphrase"), "{error}");
    }

    #[test]
    fn ftps_protocol_selection_ports_and_tls_options() {
        use RemoteProtocol::{Ftp, Ftps, Ftpsi, Sftp};
        assert_eq!(RemoteProtocol::parse("ftps").unwrap(), Ftps);
        assert_eq!(RemoteProtocol::parse(" FTPS ").unwrap(), Ftps);
        assert_eq!(RemoteProtocol::parse("ftpes").unwrap(), Ftps);
        assert_eq!(Ftps.as_str(), "ftps");
        assert_eq!(Ftps.label(), "FTPS");
        assert_eq!(Ftps.default_port(), 21);
        assert!(Ftps.uses_tls());
        assert!(!Ftps.is_implicit_tls());
        assert_eq!(RemoteProtocol::parse("ftpsi").unwrap(), Ftpsi);
        assert_eq!(RemoteProtocol::parse(" FTPS_IMPLICIT ").unwrap(), Ftpsi);
        assert_eq!(RemoteProtocol::parse("ftps-implicit").unwrap(), Ftpsi);
        assert_eq!(Ftpsi.as_str(), "ftpsi");
        assert_eq!(Ftpsi.label(), "FTPS (implicit)");
        assert_eq!(Ftpsi.default_port(), 990);
        assert!(Ftpsi.uses_tls());
        assert!(Ftpsi.is_implicit_tls());
        assert_eq!(Ftp.default_port(), 21);
        assert_eq!(Sftp.default_port(), 22);
        assert!(!Ftp.uses_tls());
        assert!(!Sftp.uses_tls());

        // Protocol switch follows default ports (FTP/explicit FTPS 21,
        // implicit FTPS 990, SFTP 22) and keeps custom ports.
        assert_eq!(port_text_after_protocol_switch("21", Ftp, Ftps), "21");
        assert_eq!(port_text_after_protocol_switch("", Ftp, Ftps), "21");
        assert_eq!(port_text_after_protocol_switch("21", Ftps, Sftp), "22");
        assert_eq!(port_text_after_protocol_switch("22", Sftp, Ftps), "21");
        assert_eq!(port_text_after_protocol_switch("", Ftps, Ftp), "21");
        assert_eq!(port_text_after_protocol_switch("21", Ftps, Ftpsi), "990");
        assert_eq!(port_text_after_protocol_switch("", Ftp, Ftpsi), "990");
        assert_eq!(port_text_after_protocol_switch("990", Ftpsi, Sftp), "22");
        assert_eq!(port_text_after_protocol_switch("22", Sftp, Ftpsi), "990");
        assert_eq!(port_text_after_protocol_switch("990", Ftpsi, Ftp), "21");
        assert_eq!(port_text_after_protocol_switch("", Ftpsi, Ftpsi), "990");
        assert_eq!(port_text_after_protocol_switch("2121", Ftpsi, Ftp), "2121");
        assert_eq!(port_text_after_protocol_switch("2121", Ftp, Ftpsi), "2121");

        // Quick-connect defaults for FTPS use port 21/990 and reject SSH key auth.
        let settings = resolve_quick_connect_settings(Ftps, "", "", "", "", false, None).unwrap();
        assert_eq!(settings.port, 21);
        assert_eq!(settings.remote_dir, "/");
        assert_eq!(parse_remote_port(Ftps, "").unwrap(), 21);
        let implicit_settings =
            resolve_quick_connect_settings(Ftpsi, "", "", "", "", false, None).unwrap();
        assert_eq!(implicit_settings.port, 990);
        assert_eq!(implicit_settings.remote_dir, "/");
        assert_eq!(parse_remote_port(Ftpsi, "").unwrap(), 990);
        assert!(
            resolve_quick_connect_settings(Ftps, "21", "/", "/home/u/id", "", false, None).is_err()
        );
        assert!(resolve_quick_connect_settings(Ftps, "21", "/", "", "", true, None).is_err());
        assert!(
            resolve_quick_connect_settings(Ftpsi, "990", "/", "/home/u/id", "", false, None)
                .is_err()
        );
        assert!(resolve_quick_connect_settings(Ftpsi, "990", "/", "", "", true, None).is_err());

        // TLS certificate options are accepted for both FTPS modes and
        // rejected for plain FTP/SFTP.
        assert_eq!(
            validate_tls_options(Ftps, false, "  ").unwrap(),
            (false, String::new())
        );
        assert_eq!(
            validate_tls_options(Ftps, true, " /etc/ssl/ca.pem ").unwrap(),
            (true, "/etc/ssl/ca.pem".to_string())
        );
        assert_eq!(
            validate_tls_options(Ftpsi, false, "  ").unwrap(),
            (false, String::new())
        );
        assert_eq!(
            validate_tls_options(Ftpsi, true, " /etc/ssl/ca.pem ").unwrap(),
            (true, "/etc/ssl/ca.pem".to_string())
        );
        assert!(validate_tls_options(Ftp, true, "").is_err());
        assert!(validate_tls_options(Ftp, false, "/etc/ssl/ca.pem").is_err());
        assert!(validate_tls_options(Sftp, true, "").is_err());
        assert!(validate_tls_options(Sftp, false, "/etc/ssl/ca.pem").is_err());
        for bad in ["/etc/ssl/ca\0.pem", "/etc/ssl/ca\n.pem", "/etc/ssl/"] {
            assert!(normalize_ca_cert_path(bad).is_err(), "{bad:?}");
        }
        let long = format!("/etc/{}", "a".repeat(4096));
        assert!(normalize_ca_cert_path(&long).is_err());

        // Client certificate authentication options are accepted for both
        // FTPS modes (only as a cert+key pair) and rejected for FTP/SFTP.
        assert_eq!(
            validate_client_auth_options(Ftps, "  ", "", "").unwrap(),
            (String::new(), String::new(), String::new())
        );
        assert_eq!(
            validate_client_auth_options(
                Ftps,
                " /etc/ssl/client.pem ",
                " /etc/ssl/client.key ",
                " pass "
            )
            .unwrap(),
            (
                "/etc/ssl/client.pem".to_string(),
                "/etc/ssl/client.key".to_string(),
                " pass ".to_string()
            )
        );
        assert_eq!(
            validate_client_auth_options(Ftpsi, "/etc/ssl/client.pem", "/etc/ssl/client.key", "")
                .unwrap(),
            (
                "/etc/ssl/client.pem".to_string(),
                "/etc/ssl/client.key".to_string(),
                String::new()
            )
        );
        assert!(validate_client_auth_options(Ftps, "/etc/ssl/client.pem", "", "").is_err());
        assert!(validate_client_auth_options(Ftps, "", "/etc/ssl/client.key", "").is_err());
        assert!(validate_client_auth_options(Ftps, "", "", "secret").is_err());
        for bad in [
            "/etc/ssl/client\0.pem",
            "/etc/ssl/client\n.pem",
            "/etc/ssl/",
        ] {
            assert!(
                validate_client_auth_options(Ftps, bad, "/etc/ssl/client.key", "").is_err(),
                "{bad:?}"
            );
            assert!(
                validate_client_auth_options(Ftps, "/etc/ssl/client.pem", bad, "").is_err(),
                "{bad:?}"
            );
        }
        let error = validate_client_auth_options(
            Ftp,
            "/etc/ssl/client.pem",
            "/etc/ssl/client.key",
            "secret-passphrase",
        )
        .unwrap_err();
        assert!(error.contains("only supported for FTPS"), "{error}");
        assert!(!error.contains("secret-passphrase"), "{error}");
        assert!(
            validate_client_auth_options(Sftp, "/etc/ssl/client.pem", "/etc/ssl/client.key", "")
                .is_err()
        );
        assert!(validate_client_auth_options(Ftp, "", "", "secret-passphrase").is_err());

        // `~/` expansion applies to client certificate/key paths.
        if let Some(home) = home_directory_path() {
            assert_eq!(
                expand_home_path_for("~/client.pem", "client certificate").unwrap(),
                home.join("client.pem")
            );
            assert_eq!(
                expand_home_path_for("~/client.key", "client private key").unwrap(),
                home.join("client.key")
            );
        }
    }

    #[test]
    fn ftps_profile_serde_defaults_roundtrip_and_debug_masks_secrets() {
        let legacy: RemoteConnection =
            serde_json::from_str(r#"{"name":"old","host":"example.com"}"#).unwrap();
        assert_eq!(legacy.protocol_kind().unwrap(), RemoteProtocol::Ftp);
        assert_eq!(legacy.port, 21);
        assert_eq!(legacy.ca_cert_path, "");
        assert!(!legacy.accept_invalid_certs);
        assert_eq!(legacy.client_cert_path, "");
        assert_eq!(legacy.client_key_path, "");
        assert_eq!(legacy.client_key_passphrase, "");

        let malicious: RemoteConnection = serde_json::from_str(
            r#"{"name":"ftps","host":"example.com","port":21,"username":"u","password":"p","remote_dir":"/","protocol":"ftps","ca_cert_path":"/etc/ssl/private-ca.pem","accept_invalid_certs":true,"client_cert_path":"/etc/ssl/client.pem","client_key_path":"/etc/ssl/client.key","client_key_passphrase":"client-key-secret"}"#,
        )
        .unwrap();
        assert_eq!(malicious.protocol_kind().unwrap(), RemoteProtocol::Ftps);
        assert_eq!(malicious.ca_cert_path, "/etc/ssl/private-ca.pem");
        assert!(malicious.accept_invalid_certs);
        assert_eq!(malicious.client_cert_path, "/etc/ssl/client.pem");
        assert_eq!(malicious.client_key_path, "/etc/ssl/client.key");
        assert_eq!(malicious.client_key_passphrase, "client-key-secret");
        let roundtrip = serde_json::to_string(&malicious).unwrap();
        assert_eq!(
            serde_json::from_str::<RemoteConnection>(&roundtrip).unwrap(),
            malicious
        );
        let implicit = RemoteConnection {
            protocol: "ftpsi".to_string(),
            port: 990,
            ..malicious.clone()
        };
        assert_eq!(implicit.protocol_kind().unwrap(), RemoteProtocol::Ftpsi);
        let roundtrip = serde_json::to_string(&implicit).unwrap();
        assert_eq!(
            serde_json::from_str::<RemoteConnection>(&roundtrip).unwrap(),
            implicit
        );
        let debug = format!(
            "{:?}",
            RemoteConnection {
                password: "ftps-secret-password".to_string(),
                key_passphrase: "ftps-key-secret".to_string(),
                client_key_passphrase: "ftps-client-key-secret".to_string(),
                ..malicious
            }
        );
        assert!(!debug.contains("ftps-secret-password"), "{debug}");
        assert!(!debug.contains("ftps-key-secret"), "{debug}");
        assert!(!debug.contains("ftps-client-key-secret"), "{debug}");
        assert!(debug.contains("client_key_passphrase: \"***\""), "{debug}");
        assert!(debug.contains("accept_invalid_certs: true"), "{debug}");
    }

    #[test]
    fn session_connect_rejects_tls_options_for_non_ftps_and_keeps_secret() {
        let base = RemoteConnection {
            name: "bad".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1,
            username: "u".to_string(),
            password: "secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            ..RemoteConnection::default()
        };
        let insecure_ftp = RemoteConnection {
            accept_invalid_certs: true,
            ..base.clone()
        };
        let error = connect_error(&insecure_ftp);
        assert!(error.contains("only supported for FTPS"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");

        let ca_ftp = RemoteConnection {
            ca_cert_path: "/etc/ssl/ca.pem".to_string(),
            ..base.clone()
        };
        let error = connect_error(&ca_ftp);
        assert!(error.contains("only supported for FTPS"), "{error}");

        let ftps_key = RemoteConnection {
            protocol: "ftps".to_string(),
            key_path: "/home/u/.ssh/id_ed25519".to_string(),
            ..ca_ftp
        };
        let error = connect_error(&ftps_key);
        assert!(error.contains("only supported for SFTP"), "{error}");

        let client_auth_ftp = RemoteConnection {
            protocol: "ftp".to_string(),
            client_cert_path: "/etc/ssl/client.pem".to_string(),
            client_key_path: "/etc/ssl/client.key".to_string(),
            client_key_passphrase: "client-secret".to_string(),
            ..base
        };
        let error = connect_error(&client_auth_ftp);
        assert!(error.contains("only supported for FTPS"), "{error}");
        assert!(!error.contains("client-secret"), "{error}");
        let client_auth_sftp = RemoteConnection {
            protocol: "sftp".to_string(),
            ..client_auth_ftp
        };
        let error = connect_error(&client_auth_sftp);
        assert!(error.contains("only supported for FTPS"), "{error}");
        assert!(!error.contains("client-secret"), "{error}");
    }

    // Test CA and server certificates for 127.0.0.1/localhost (RSA 2048,
    // generated for local TLS tests only, DER base64). The server certs are
    // signed by the test CA (CA:FALSE, serverAuth) so chain and host name
    // verification can be exercised with ca_cert_path.
    const FTPS_TEST_CA_B64: &str = "MIIDKTCCAhGgAwIBAgIUV6AQCIF1u5mcnShox//7lQiyoVwwDQYJKoZIhvcNAQELBQAwHDEaMBgGA1UEAwwRTm90ZXBhZHBwIFRlc3QgQ0EwHhcNMjYxMjMwMTYyMzM3WhcNMzYxMjI3MTYyMzM3WjAcMRowGAYDVQQDDBFOb3RlcGFkcHAgVGVzdCBDQTCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoCggEBAJAkoIqGyTLxokzYYu9XO4NFx/Y2wmjGpnEgrXrZRlRBAEDh7YBmURU6Vq4Kb09+8MBs6pPMvA6Zfv5d8HlUpWqs8AOVukGhiXamKtOPKrbuVQkfBaX8cMkzBglG4vJ7Pqvne5xwbUKsgcF7oez+Ia1OD0RFf95nTI/eiBmYhceNtdXAHttYrlHP26KNflqPtmsStaDJy2y5N9jsESrZ5WLCRienpX54JP2PHmEXslaKzrIgb4Ti1BCcSnPZRG9cYWESnUgQVj07CQQGMwnLtBzNX+hWS7iidNiE5gGunu/k+zRCsdzcpUeGOeRE1hZB6N0nr6iYxta6Mx7W74tq4w0CAwEAAaNjMGEwHQYDVR0OBBYEFPngsm0vTFku/iCgOdXDD8OoThthMB8GA1UdIwQYMBaAFPngsm0vTFku/iCgOdXDD8OoThthMA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgEGMA0GCSqGSIb3DQEBCwUAA4IBAQCBK16i537mAB38ncLyaFWx5dbhKrkzghgHpyeytMPluo92oaFvi7klzIsQvnog6TOIskSb51d7I5dJQbuU7Xe9kngwPBmTqaploD9bgywMRYvM4qasf9WoC/9Faaar2qLI4xoR/x92bME+Kvp5Ydk7xkQN1lcW52s2SPwrwCJ+H791ECL0HJo+IoHvT84Kmp+RId3DmqRGBgMA9amwfUDFHvQcAvryCEVvqfvLRYSB7khR1LLU31eMFVWZfScZF736u1w5u9IqAg/Mhzqmzw8Ada92zW65bRHK9n8YnR5ymgCEekDwx0EVf4uWYt4mDax32uKEfYsZkr8bYVPf0z4j";
    const FTPS_TEST_CERT_B64: &str = "MIIDUTCCAjmgAwIBAgIUU/kbB3CutStwLlOFiT5Cr4GwIiMwDQYJKoZIhvcNAQELBQAwHDEaMBgGA1UEAwwRTm90ZXBhZHBwIFRlc3QgQ0EwHhcNMjYxMjMwMTYyMzM3WhcNMzYxMjI3MTYyMzM3WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIBAQCd7S3vTkRBSM5P70TOdTUHRQ+2X+wJ6BUH2iy1JKWsdvocTiJh+0ZNChEbaxeQcnXYa2JuGMpyX5rpyTHgATxFPckoOWJNOMSGpp3eqfVcn5+2EJz45TTr+LbD/wofRB0VuncJsBzo+8pyd9P/r3wOBoULPOyXhvIgMTz3Lc/RjS0qpCZ0pucQmO5R8/j3SJOVqn1Fom2h2mrTpQAmNDL/17wTH8vIQg7RZDPlAcU4S1ICZnXMZD+m0ouKM3o2zfWXt/NUVOzN7BThdOGfZVTgrbGCrlIsm0JwcfnrZWgcPQDFU9Gz6OA5yjYDoL/MvtOUmTLpFuUFbFZCdmIj8PbpAgMBAAGjgZIwgY8wGgYDVR0RBBMwEYIJbG9jYWxob3N0hwR/AAABMAwGA1UdEwEB/wQCMAAwDgYDVR0PAQH/BAQDAgWgMBMGA1UdJQQMMAoGCCsGAQUFBwMBMB0GA1UdDgQWBBSCZTzq320Lq0+D5Mdh30uTMp2TYTAfBgNVHSMEGDAWgBT54LJtL0xZLv4goDnVww/DqE4bYTANBgkqhkiG9w0BAQsFAAOCAQEAXa/YlqZ/m/PHpSNIe3YkSUU7EeLJGLy9vgmIoaYCF86uAnB2MGQruOP5l/raGzMnqLGPgK5WUUrrmfn2Fzkhxdr8ZT0w9O+zVlXAYBGt51fexxV4DISg1MG3A7AsiwKCxeOKNL6xYVgc0zAC3McGABRrMWGdLmmRU6yhvYQ6g9Owyk+YI2e1Ch/0ylKhooRLl9TcrygE/VJtG2mAvpGrfVIcR6yz+bxwwAJ9/IqdS1m1xN+3lm+taqWF1I670bfPS16XhbvkLnFtFR620anz90BksS46ilUfDb34QBXUjXMTfW/dE6iukQWjXV1kEyto0IjXh8KoSe/bl+heacbBPg==";
    const FTPS_TEST_KEY_B64: &str = "MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCd7S3vTkRBSM5P70TOdTUHRQ+2X+wJ6BUH2iy1JKWsdvocTiJh+0ZNChEbaxeQcnXYa2JuGMpyX5rpyTHgATxFPckoOWJNOMSGpp3eqfVcn5+2EJz45TTr+LbD/wofRB0VuncJsBzo+8pyd9P/r3wOBoULPOyXhvIgMTz3Lc/RjS0qpCZ0pucQmO5R8/j3SJOVqn1Fom2h2mrTpQAmNDL/17wTH8vIQg7RZDPlAcU4S1ICZnXMZD+m0ouKM3o2zfWXt/NUVOzN7BThdOGfZVTgrbGCrlIsm0JwcfnrZWgcPQDFU9Gz6OA5yjYDoL/MvtOUmTLpFuUFbFZCdmIj8PbpAgMBAAECggEAAtg9XhSmVRi3Iqh4MFHbKSzcyhezPEBydIhBCuhElbU07yKXKvWoQAYA5eIJdCAjsEjK5pnKt8GyHCj0HYlYKRUiVPenpiVyIMzKhjLAiTEU4uYsta0HRYLe4+vppkOHVJddwo5qDuZOML6o0m+6R9RlPB0WU+pp3RuV8gvgtPETUcWgjvYfkJTkLauKj6PpaJdZHbqaNrsRPoU+C2chJTiJMPaHN2uxHSqh+jQ8AFX64oRx0JTnBSI8FrSoELTwT/ZRF7GBVkcJvm24ZYLJxP5wseH4WAJndhVmyXAz6Oza1PJmYZMZT2NFxsvHeoaxlhu0OarO5QCq5jgGlh+k2wKBgQDRZ+X1cQPJ/zLYxPezYS+RcosLwwQjqMrwK9P7ErESU5LSwWr2rX+DhMmr2ehB71/l7qGJAuF7J1pfiJ3K+Xabbvp5EsbSnPZZJdc3WBq5IIjzcqq21yDdprO5xmsrUPdTXnRseOckdwCLzYNJjPnwAmktNvMvS5qsl+5j3bC0xwKBgQDBEO56njeL8i5LpK8FP6+a6ZmY9ifltmyf75lhwE9JzMIqYGezZPHrgZJeOa2U8Ye6eMDXUAYNdmoi6T5XOadeTQkmHP5RwPru6x2KWa8rW3ntKLM2SGmzugz/coGW3tciAXENaKjY0pm0LATlwYVTS6VgzcgTA/iAYSQsNzzmzwKBgE0OYnxy3eYS1m8V6+BCPvLSp3/ofzlv/11pg1O8iRQpVLnhGq8zIN0Qm/V09hZtM2i06xQzzy02Sfclmor6ST7hE6JB2o/d2njrh8qBzTOaWUrcQx2NBDcMBM6zyPPjk19GPqk7xDKS58yKD2mdSsua14Ef21ToCT7BmaN+DGw5AoGBALdFX1y+vHP4ncHovsv4vLYNcmUlppIFLfBU/gExERM5cEfR5B8DgDLTeSJBFmoBLZrx7f12VYiKFA634xnh/OMjtb+cXj81Nf9+6TfgEszRtVhP/m9VJiIaRyRmimWxe/8n5y2XYFES+h1ye+OuZOXBNWhDb929MzSLAk+G0CU5AoGBAMwxsorOXpKAfzwX7a/KA1k3+Kh6lU3S3HymWGJftINgvc6hhlPSgcLTPt0XCub2EA3wpweSeJlLckDH6osKdFzjL65u2I3yBpBBIs8F1z9PI/9HYK1OBycc8+aj51n8UhBRi4dP0UGSc5QmsN4QyKqFPHoarUgr1p3lGgvYJbym";
    // Signed by the same test CA but valid for wrong.example only (hostname
    // mismatch test).
    const FTPS_WRONG_CERT_B64: &str = "MIIDUzCCAjugAwIBAgIUU/kbB3CutStwLlOFiT5Cr4GwIiQwDQYJKoZIhvcNAQELBQAwHDEaMBgGA1UEAwwRTm90ZXBhZHBwIFRlc3QgQ0EwHhcNMjYxMjMwMTYyMzM4WhcNMzYxMjI3MTYyMzM4WjAYMRYwFAYDVQQDDA13cm9uZy5leGFtcGxlMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEArcotMlHuZMPdZj0cVpQUBYhdMkOGTP1jaaML0yDGE/k10PsBUnjdRktKA4juZy2oZzyPB/4zwr5RyfhrfNiODEFNMB1C3lUV3sZB4CxkEyF1yR9gECaFBG6D74+O0o8KuEtXu9SLxd7xBA/Ug0RY54VFiAc0jF0JWR3EU3+JmQ81URDW5UYpnvxYla2kHjK3V7rL2bv3RiJ5+ZdTtG+lH+NGdzxyUJLCd60GR8VfeAP0qQVla4lhFavYyknSoyU+O/5xd4jcYpjTkZmJrDOWAR1CQfHJhqk0KTWuNbGCK/0niLX7f081/IIsTarPByqXJaFKSRjAtuq702CTZho9fwIDAQABo4GQMIGNMBgGA1UdEQQRMA+CDXdyb25nLmV4YW1wbGUwDAYDVR0TAQH/BAIwADAOBgNVHQ8BAf8EBAMCBaAwEwYDVR0lBAwwCgYIKwYBBQUHAwEwHQYDVR0OBBYEFCvDSanIeGYgyHawysyc4k8wvfaSMB8GA1UdIwQYMBaAFPngsm0vTFku/iCgOdXDD8OoThthMA0GCSqGSIb3DQEBCwUAA4IBAQAT9SG65oDcLPauYT/a5bO322WXvqE8q7XlXpif9XXRmVNF1J2vKooXkGcmw4HOlraNGuBlLgKvnxUKBnghAsjGnPnEZ3NMIsUaR0ZIizFTNLo8qNvGV0AEvpWrBCJ2JjY7sa5a13QY1WyqPrImAcKZcH9YdG7TJ5Nn81RyRC872oipcrZV5lTl6JCNAYd13sxc020EtkTMZ9j/30CyI/ZhxetjKrOTYIDWvV+gOeL3/egwuJo+FxG0VBb0Dk4ONwlZ1Xoz78KlSK9Nt+0hB0mO+P+MS7yRO42l2qSbgZFcxG6rX29f6vZHMMfYlrFLO0D2sGI4CiXtXMU8R13x0N0D";
    const FTPS_WRONG_KEY_B64: &str = "MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCtyi0yUe5kw91mPRxWlBQFiF0yQ4ZM/WNpowvTIMYT+TXQ+wFSeN1GS0oDiO5nLahnPI8H/jPCvlHJ+Gt82I4MQU0wHULeVRXexkHgLGQTIXXJH2AQJoUEboPvj47Sjwq4S1e71IvF3vEED9SDRFjnhUWIBzSMXQlZHcRTf4mZDzVRENblRime/FiVraQeMrdXusvZu/dGInn5l1O0b6Uf40Z3PHJQksJ3rQZHxV94A/SpBWVriWEVq9jKSdKjJT47/nF3iNximNORmYmsM5YBHUJB8cmGqTQpNa41sYIr/SeItft/TzX8gixNqs8HKpcloUpJGMC26rvTYJNmGj1/AgMBAAECggEAUcnziVoLwrp3KNWbz5cy8QOjMLOcsgESVzXXq84hymafkDGBBspBAQMP2ygHYuGW/rb+bXmR7JXbMh1KoN/dwiC9beZngPE0MLrHZ/QcSPCXWUb907v9H//O8eBzC98r4V379TbrbP0mGo5Eql5xJMyQ05rofSKP8rPSoKVGIZTBeMh9YuLdYIKOGcB9e1V7536YRsRK1jcYsWXK1XH644K7w/tApyvq6zZ7XiVAI5tWC8rdVfiFITilyPKowB2awrv1MYjCKkm/xSURNTfJ6Wyuyc7teqyA8y5Jr8Zv1BxkJUB6IZIbzTp4+nxlEkgutOYokombyS78zpE5ek7cUQKBgQDwfi2zWCDkxk8AMu+iDf5owPvLi0s0LPCOP3zrby9haGo6XIy8r4468xshj/0qKhHWVLfrz0S0lkXWI/xDuSIHX0iNi8lnDCp7FTfKhuM/GwjbJB+0UOR7K2a4WGulfPZ/nBo+HLCB9tHZh6fzpQEKq1Fz3aNpNM4adptly5CrZwKBgQC4/u2LuQjQYnN4zajCA0xGlFW9wNHG52lbohQhaRvoRTmfuVFXIxm14ZG23OldYOhV5bzcf8qz+EqR9mdOw7aDnEEXht5ts34S6DF0KQhEwuHg2ZiebjvyyaPs7LOmmH9peA2dLjHLZHtgEhH3gcI4i+ahQHh8IUjlFAtjaKamKQKBgQCIldEUy5ea9voFTeiFbFcyXXBkMM9caa2RzIMBH9uUAf5a+RdBTp+D4XBmRmXtXYlV5jWy6rvFqJcvQK7UM8Ac2cPWCC8xpFo4H1vZXXSQ8aS8+S48dbjeL08eobE5gthor1rELf0dQvX6Cq6blPobeiM/oABgDwqDQxuM2+llPwKBgC5en9Y05BOvibgO/KzcvMK4LaGpciuEF7GDN76EJR2cNGxnvA62WpxvVOHcD5Z7UuEs+6DdW0avBqn9dDmW7umgQeSOxrQCmKhOkQ7Hti3eF1YP1KRphxc9GZyqXAF3GgCquebbDFop7o7PGLfMS41267EhgtHCWg4pbw1Uzui5AoGBAOcKR2uOfrMboD7A/8UlLtGV8TV9pJgEju7c9WBT/XkTKoTJJaYrzS/9mW8diR6ObFOtNzn+jIE3qD+K/zDb8HHVjy3MX+LGuOFqpcLjl9JchdyCrwAMNbIN2bAe7JBVGgyV3lhPwDXgR9NNsa4L8wgTzx4KiWvuKFLXg4POY+AW";

    // FTPS client authentication test fixtures (RSA 2048, generated for local
    // TLS tests only). The client certificate is signed by the client CA and
    // carries the clientAuth extended key usage.
    const FTPS_CLIENT_CA_B64: &str = "MIIDNzCCAh+gAwIBAgIUOAJx74Ig2ozU0eOfQVwjrqvpksAwDQYJKoZIhvcNAQELBQAwIzEhMB8GA1UEAwwYTm90ZXBhZHBwIEZUUFMgQ2xpZW50IENBMB4XDTI2MTIzMDIwMDg0MFoXDTM2MTIyNzIwMDg0MFowIzEhMB8GA1UEAwwYTm90ZXBhZHBwIEZUUFMgQ2xpZW50IENBMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqG7/449GfYCvfbnbPoYcTjJOKmbO5BSveLT0Is9Kpc34+WRQ59nB5Goj+dSQtg62nKhKPzBbC00KC2L6IZm1r/j/0cTusyWQerW0fkuHdsQpXK318YZWPeTlGPRQa1j6IkNE3C89lHyfbnH3XnGuRh1NC80D1J+jsA0Fj7vLKuxuN8p2ronloKcV1Glq1NE8aGUWL8FWyoaxQfEDPhwQwcrIBQvBJiQplewhbeaKwyuoXztKuU+grY71RceTOXkfSXZ1xw2poVmLBLlqdzRf7rouRBigtoAb16/cs5E0+X07iKMh/2c8jMiv2bQ8sH7NKeLq+Zfxy0hbheiRj2TAfwIDAQABo2MwYTAdBgNVHQ4EFgQUDt4GW7+G5/EK6ALryoe+j8nAlmswHwYDVR0jBBgwFoAUDt4GW7+G5/EK6ALryoe+j8nAlmswDwYDVR0TAQH/BAUwAwEB/zAOBgNVHQ8BAf8EBAMCAQYwDQYJKoZIhvcNAQELBQADggEBAAjfg+AWq/ct92B+sE1cz3bohlyH/w1WCK09rRlDfa7CjZpDDe4CphhPTWNR4g/1rUaHmnFH7vJKOZd/RqI8alv5ydWp5hpqaWi5XzUPTxu63QGOLpVMNJRDVKuonVXuVCOCfAkXIg9P3wuIo5c2J1/eun5u6uQZzi20C0ptzosq94fcyWGG6ZfpA+UibppCBjF4zmiwcBLRfHOsBArXboaUAUn55WSLM2DAtHNSAqnPnpBZXM/+62bRxdU1LrJc3hHsM6AfqSBDpoqwxpAFITBOBwJ/tbKrHqk7B7PTzJ08pzwqJwA0wy8GIq5bTKfC6Ov1FU/d0IujLTvnzVh2Kzc=";
    const FTPS_CLIENT_CERT_B64: &str = "MIIDQDCCAiigAwIBAgIUcnOMXE0f7q8usXlDVln7G0iaxm0wDQYJKoZIhvcNAQELBQAwIzEhMB8GA1UEAwwYTm90ZXBhZHBwIEZUUFMgQ2xpZW50IENBMB4XDTI2MTIzMDIwMDg0MloXDTM2MTIyNzIwMDg0MlowIDEeMBwGA1UEAwwVbm90ZXBhZHBwLWZ0cHMtY2xpZW50MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqbX6NRqJrVn/4AMTT10LnPWVuX3zLLTGWUk6urO90AZkHtjyns9Pgm8LoXGuNLqdb7qha0+Rc6U0WTC5uJQXqxCkJ8QAAla2/8qIdiZKuM/fV0QhVlS4QaThyECRjHZSTR7JxF527TUtiPrs48otA6AfdJmiLiinVoDRKT1i8dQ5P3cGz9m8NSeSZmyl4OqRHjrNf0ZWNeYNQE0GtLM6rnUfYRrXF3hG1Lx/vCfGkjL6ly5d1C6LtMorzUfOQlbuLKtJnELjL2yWpI9u9FcbCdxgsZZeZWRuwl2skCPBO07LBV86LdAHC1AEmvEm0Mepbf+PBwKsNQPcuyCTqO77LQIDAQABo28wbTAJBgNVHRMEAjAAMAsGA1UdDwQEAwIFoDATBgNVHSUEDDAKBggrBgEFBQcDAjAdBgNVHQ4EFgQUXebnA/gVeBNksWkyPhqX6a6L4XUwHwYDVR0jBBgwFoAUDt4GW7+G5/EK6ALryoe+j8nAlmswDQYJKoZIhvcNAQELBQADggEBAH5PE27MsDO3/7fjenThM0IRAqeHql7sNy1Ei2LYvlAkBUmXVUPBZmNJl7qeDjWBDRN/NnZGcLOQg/eKv6wXuAf6oTJWi/MaN72Zn9oOC8LrJ5j19JZX5c1kHCRN4U619JjRuJin66pZn0xXs9q1MwUtROG6zpvMeHC0RvawSdnylpzQ9//glVNyRXYPC0YIvNhFwVkZArHURelv8ZNaDDBs+8AtwxdhWNZGbWUH66Hv0gxp6jA73vLV4bxrPmJ/YQkrtLnNlvtOiiswVLw89AczllsFpik9koHPciVJVapnpJOvN2R3aeU+PS2+5LVBYdJI6s62drNcHLFS9HfmOxI=";
    const FTPS_CLIENT_KEY_B64: &str = "MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCptfo1GomtWf/gAxNPXQuc9ZW5ffMstMZZSTq6s73QBmQe2PKez0+Cbwuhca40up1vuqFrT5FzpTRZMLm4lBerEKQnxAACVrb/yoh2Jkq4z99XRCFWVLhBpOHIQJGMdlJNHsnEXnbtNS2I+uzjyi0DoB90maIuKKdWgNEpPWLx1Dk/dwbP2bw1J5JmbKXg6pEeOs1/RlY15g1ATQa0szqudR9hGtcXeEbUvH+8J8aSMvqXLl3ULou0yivNR85CVu4sq0mcQuMvbJakj270VxsJ3GCxll5lZG7CXayQI8E7TssFXzot0AcLUASa8SbQx6lt/48HAqw1A9y7IJOo7vstAgMBAAECggEAD91lpvo0naJ4s4nGD9i8Ya9pkD4QcgDyO92HInX0DBLU4DdasvLhVWmpFi4I4YACgLPbLCtzhvKOKrpN2k3pyoGTPu5pK87Ma6wUxqq8uHsiP0essCPaV7SgsLYshQt4lSIILZXBG1qpx5DhfUfknl6lIiLMkPEW95SyON82tTGBLUN6esN44g4hEYoQfb1tAX7scefBWqoVfpmwJ/GxAobYQjuXsF6Hwf8eT0J1TtHyOoV+dcBYcmCQgFbCBUsW7J3mz7bBxwbkxR49kod9Igkc9ku2vfraCvnsPHgB/Bo3Jfb5oMEApdjwB7kzCP68oScvqccS0F7UpBtbvnOQ8QKBgQDW/zluf00Dbqk82WD4dhFrCKDcvPzB80ofnpEKcSjvi4zf2zQ9nhSdEDpvaEw8pwSf45WFBBJpyTKEh6DX1zCGtkVk6ChreaOz5HDn3kfY6OEpLXry0PWLGNZfWIYG+NV4Zjt7a011G6WLD5KBaqCz2CtAMaEL3hzr/fRyZTwleQKBgQDKE8DVaoWB848Qbi5rwmSJGU1kPaa6v4etK25w/JLXMV8DE6o482pNQMNR+lzCFoCQy2J8CdhOWZ0XMvaR9rBPB7cLTwVdv9O3exwYnUvh7+olwsyXB2G0ePQ/uZnn9/YwVDZ2Fb3eOORKVzuDsNUt9XFTSQNqqwgTcc/aPJpaVQKBgDxmv8/XW9+W+1zpBWFIamRTrD3XqnsiyrRPbBgu6n1CC3Xos6iL/OaTZJdgCesQUTBKU/tmxXWK3PJ22C1Le4qdMqnCv3hSWDd1+nJp9G1wH7Hd4SjOo+1MMQ3gZOcYiYCl2Bg4cS5xcfS7j0Fkn3lnRd9nEgOvhxiV5FMvNdKhAoGBAKqgXT2W0R42MoGUFzxECrG8nJ1cdTDQUlaFCp76lV6AwJIPg7bMyeBrI8FPng0ABRS9tu23Pl6BymPxU0NSQfKpOASjd4t+Ut1lZQbfolgnRNUXk7qesAA79TjtlafJtqV+JfI1T3mZHiIrYARFRuukiEjjqK/jtFD+05uZeld1AoGBAIUpM/fyhw8jGKT31S/vCjQ44tVVFNsCOkGLMevijvjnnIDh8wAUO5Jf2PAzE0uwX8HGnV5n70BwRqSZI3VxzyXjxOjdS0pwU5mwvLn521Xtk8zBqD/w3wH8Rc2ngaSakHWKmr5pB/Wnne6nmIjKHvGCkpVhFjCV0MG5ADdTZ7Lm";
    const FTPS_CLIENT_ENCRYPTED_PKCS8_B64: &str = "MIIFLTBXBgkqhkiG9w0BBQ0wSjApBgkqhkiG9w0BBQwwHAQIEwOfw2t+ORkCAggAMAwGCCqGSIb3DQIJBQAwHQYJYIZIAWUDBAEqBBBs7G1VB5EJmYI3z9iQMMnqBIIE0FTwHRqavAbQs60hGzoeFGllFqxEMRYcmYHjqXUjEPUYIZU7sy6iUu+CmLuOMEox/KuOl4pTtUCWtDYTbVRvTAJWz2CkrH2HhhCCFALMt0kkmZDORNLaUaVWqImdGOeWz9Rqteqk1/qJlDtrao7nxnQDP4491UzNMJPIvhkIkKA1rL+4Hz4Xh+axSzSll9Krx3HzYrMVXGLFuTmak5B0kl/wbWUOjDbrzyQkvdorUavqfY+QXx/fcyZ2yefjx6Kj3cmwR5rulkdMEGIpmoJeB3ZHznB0wdkm1+rVzer7Yju0Tn0r8amyoE5+r9Hkmp2Et7c2Ls8VMTIkUEPu32ypRv7GwjW1zVbaLNHlWSiZ5YMtFfbDQPptTy9telrI1GpXp0w5lWOzxgJDE4UV5pAugp2CbUu6HHAwdZQvXJj1t7mpbqwby7Z7rR9LVTLj5E5a2g2VEN/BsQS+gkyO/+zXWraTWZhgdBZdxiJM5iIqFR0kQ6d/S0o9lZB1HNcYF+WLUEN8XYTDYRE29NybHnZQ2GUjL2zFEVSkTM8rJV5bleATq00Wr7EchzwuouoxOpURgbSe/hUPT9KwK/zNrRIZrDWkIlihT/Y3zpKSdQez+px2Gwb7nmlg5akNOlwITonniwks8fCunjFgXegS37pi4b5U7xyP++Zua/X4Bb4NtO8yl7J32ANSqzdMbaCtzCCoplWUfYv7h6R1YTnMaQf3HKJhF9S6MkOkzaOfVse78Kmhp2NW71lqtL9iHGJiLR0qDJ+p9L8r2Vy0Inju1B7D80RTaxoDfjxPHJIdiIKmlzIz1asJ2cLopwWH+1dwAidQIVCOAmraLluhA5U8ftcH0B/vEJN5bWPrP5WyO7lz/vxiGxdlI3qEJuRbouFth6VsVU9izTDxgjNMyNRqJLgC9weGazGvvZ32q48nQBY8raOT/ItY0/m0hOzq4xDepCuo3603Ovrv5ziwhdb+IpaUowfhqpQUZc++wtldESh4Z2Yf1hTPdqNSFRrAsGFCkTgbCW2gMhx5ivWVAA+6f8jAkCd4s3EmBAGEvW12hJfFOkTgsWaLMD1Phn8zZnA0YGlAU+UnluAYe8/NFjfhEHuapWFPW1UeOYEXaBsHsaPiQeH//uqZQFUXwa/vAJv9yZjpnqMQV8ntNS+NWIsRxgy7t07J96JEkBIiDqpwYsykUHi3beDjwahLa7kCOKvgoRzayNLgVGFofg7GmrdkAPcShJOpcxC35a8/j6OiuuRR2XoQkUxjqKt0J2rkmsPkCRLrkT2mgtsUxp90mW3eDwyYlhY8BtQYf5Cy8lxx6SwB5j3aCX+NAmeBaEsMyRCG0/KXAdHANSr0gC3LVhVoSfeTMvS0wLIaXkKn/fspMIt/BQnZXxDBi/y+xstGVCEYA0QKba6gtJChgirBfbaMKiFX7qySuYSpenNSIU9IIz/r9REvLw/AV+DnN8+A0UTLYIscxTXCpWK7euwPnTxVyuscG7cPNEundS4yz3gfIw1356NjRPSCYUKRKin+4W2An7RG9te6HFMKuvuDdGgcHOjYABTChn/oqUojk5KFR8TIPsQ7QDKuBQY4MPXG0P0gPHjwYlCpfTprYw0floFogBAugZTTf8NUjL64F5c1wtpG9bgu";
    const FTPS_CLIENT_ENCRYPTED_LEGACY_PEM: &str = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,9DD681D0B9DEF50BBA9B0156514D0FB2\n\nRjeYcwWpaDEK9+PR+8eLjTDKt89YjSNTAs4pqwLGOu+kECFqfzWFlTA44WQfW+F6\n+7XC9UoZh35JtLAdHnkz9mj19v7njD9Lffh7DGO537b/I/0VvforluMFFFzjw26G\nsCca23hjzIfYGoaYD4R/8Rz/DY6BS1CiNJJgb/a8/si3+Q5lQx62Px5EoOOCDy9M\nkYAqX6mtBV63FFF6WdvXuM7EVvHr/TgiBsOW4PWiGuhApfbZ52dPD6GQoJQjn+w6\nm/uJ1wXEa/bUWkibadMGBl5dGRIHN4z/2Yr0GoNNOlVwDwWN4cZxYP2c5EmbAYC9\n3g6fHoRDBlN620KkM1WLMUs54GX0IVISO+StfYfP3dHRU5TS7dK9Aezh0iCC1IkM\nGLlBTwbtETAmjpwRvjr6RZqDtXsyEhvpB/vChs5TaNEYoC18J6tOe15wTnNm768R\nLnV14XapgQdYj4K4HBBfbKuI49KjlAmjZaAveeuqoS8qTHkHioYrN4RzsSXy2LT8\nO7MP8q/kVS42xLGV7lR1gZoTHn1JEwz5cpMYvjcGukU+i7ZZR7BstrUW3oswjs+D\nUA1Wpcnva3iUQf579drn0AggvoKGrvFERNJUzs220Vm6sEERIddtD1jaL0yhaG2l\nmuWiCWh2VOkbpjIIW6tkV1NKXp9US3tVzqgZ+oAd6IAyo+pQSw6pDY/ZS0AZ7JNi\nfZffWOQ4k38SCtJjtRRrFuKnqCG2UJmyR278FPuJqC9JerQx69dp0v/65k2RodxU\nadMpQ9EUS7pznV3V/bCPQKkHwPkQIEguwvm+5RtHg8ZdnlWrzxj/PHe9ABocEMB2\nzjM78sUmNN/NKQPCLnbVp7eyDSh4Vi06dq/FnQE2mIscxJvI5/OW4FDByUKKDYFj\n9ajsHzHMP2qr6pRYvWwzxa+86PFcOKYPtFs/ceGwRYFLSq4GLGoKsLTQqV+T7lJ4\nvbbbcOpk5yLRtx8mCq73PwxvVGkNUjc6kW/MFQo6RkRD0yLxPbGhIuqVYVCATcl5\nc5CGvV9qOtORKnlkkW7V/6+nt+et6ewTuicVxfkJFupJmM6jvfUxdyQ4/+HSow4R\nDe8tpYxh+0h90lt+8FgfpaVhR9RzQ29NqWCBFxC/KgLLGaNYIeIfqmpEHzHPDpMm\nIgGCfYSramSLd/zDzoDzg+jfvcDeb4d3VjvaBB5s/E5KWHIzSqFMZT92R30xxTXr\n1MApibz7Hn15WI0MlWtW78IkZYdVt97pQSqhmPPkhFVAXI3iN3Chvnm3k4kl88iu\n39ZU+kM2fd3FujfQk58midFpTBBqcOfB82FD87K2Xgubhm5UfUzB7gNkLtMqY7Ey\n/vzPDTa5J52wllMNdgKlisOVVwRgE/GSnS3i2z1Vp5ks+Pc8wrnNCYGzBHRhTgz7\nvHg9JEXmGNRJ0KfQXJH/C3gru/bB20R8CvPI/+cCcPvUy7/ecbibzuZA7jcH70s6\nDavuKuC1Brwa+HF52e5xxVJTMu6dgyZCT8nxVHa3Fvn3mjh5TYCkP6bSUMUSsjBA\nf9GssbXNGwTNFrGEU5WQpKS0TVrYg1TUpnkfhiCjV0tdPZg+hboLNWcCbTLL42+d\n-----END RSA PRIVATE KEY-----\n";

    // OpenSSH client authentication fixtures. The client CA signs the
    // Ed25519/ECDSA/RSA public keys from the existing SFTP OpenSSH key
    // fixtures (remote/sftp.rs) plus the encrypted Ed25519 key (passphrase
    // "testpass"), so those fixtures are reused for FTPS client auth.
    const FTPS_OPENSSH_CLIENT_CA_B64: &str = "MIIDRzCCAi+gAwIBAgIUQdLA/nGoPWKWy6uC72FzhzCl5mgwDQYJKoZIhvcNAQELBQAwKzEpMCcGA1UEAwwgTm90ZXBhZHBwIEZUUFMgT3BlblNTSCBDbGllbnQgQ0EwHhcNMjYxMjMwMjE0OTEwWhcNMzYxMjI3MjE0OTEwWjArMSkwJwYDVQQDDCBOb3RlcGFkcHAgRlRQUyBPcGVuU1NIIENsaWVudCBDQTCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoCggEBAN51cT50cTNqoxwZFgkyfCRC3UIoW0O0xQyFIsZ2kk3wSxccmiaydnyhHOK1YfR3iIFAmXIjZSqC9jinYpPQkT7QUNV0lnO1d0NwjA2RoYm/4m1+ur5jr5CCaiouC+Gy22JpoofzN0NB4s3RrlYptxdFcu9Cf9uTVbuWjGMaxOhOQgl+Q65aPTfNYM5lm8B1zhhVVxUzL94+QDOLouGtpCJkNGJ7sc+/ffzssKE33ixRO29fRaiuRsXKW7WWqEwyXE5C0tzeh3Hsnmcdyh+LU+xXkZgw3TrAEWTzRiXVIj5YiizBc65FolBJQmqooRgaBYpQLQ48LwnZ9J4QPDDsIIkCAwEAAaNjMGEwHQYDVR0OBBYEFEzU923wEac7BDj/jEnb9BbQH6l0MB8GA1UdIwQYMBaAFEzU923wEac7BDj/jEnb9BbQH6l0MA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgEGMA0GCSqGSIb3DQEBCwUAA4IBAQB435ixXOgLHth26jb5o0wZKwyeNCtNmndtNepTlFDAy0uhFYOsVHWOe3foashZB+Gt1Yi2EDpbsNX1fT1D1RDopw5b2Wy8mwrOoBNOCs0QN1jJcxytrdE5YbjnYpelJMAhSmFzfarp14ex60emIBhvNE1wZq6+SFK+6RnxeWVlY1fGbd5Q3LRRjxfy8iPZkNQnBo6A3Ecr5XON+vzPHucd5DiVMgG3jxW80S5L+WX0Bs82FN6+08GYsLd4glWcS6agfrUowzV+16rl+kXxpb7HstW4NxCW/zFq5gzUZWyrmm9t6vSOyxo4v5Ugoh+sHXWFOKUCY+Wj9K/AKcGKTJWW";
    const FTPS_OPENSSH_ED25519_CERT_B64: &str = "MIICQTCCASmgAwIBAgIBZDANBgkqhkiG9w0BAQsFADArMSkwJwYDVQQDDCBOb3RlcGFkcHAgRlRQUyBPcGVuU1NIIENsaWVudCBDQTAeFw0yNjEyMzAyMTQ5MjBaFw0zNjEyMjcyMTQ5MjBaMCAxHjAcBgNVBAMMFW5vdGVwYWRwcC1mdHBzLWNsaWVudDAqMAUGAytlcAMhAMubjuRD+jZiv0YsIHDHcvZdAjLuLu9NE0XBdVKiOkQro3UwczAMBgNVHRMBAf8EAjAAMA4GA1UdDwEB/wQEAwIHgDATBgNVHSUEDDAKBggrBgEFBQcDAjAdBgNVHQ4EFgQUYsWu4rbYDpdIlNY5PkBr+a5ETy8wHwYDVR0jBBgwFoAUTNT3bfARpzsEOP+MSdv0FtAfqXQwDQYJKoZIhvcNAQELBQADggEBAAedrZyypB88RggSPlPjGce8Njp+MP/Y9SP25DdCsPOkfwgLxZAHQ7cu2/96CmRbAtMlVrZLPlCzZDNRfVYtqt5AKMIj/yVzaxw941IBerPoZTuGPJpavhCkYp2PG+zL1JbkhpM6yzVvrLvaZnC7a09FOt4wxvOmZ+LSpHj9PC44M2kWum7mrirslXLGUViLEUrSoE86IeXrcvGQHDSCt1jfRneRtmwAdj45g3ZvyLDWcdqh5vqLR7g+5ss69/Pg++imvaiTHps5wTX0bqz7wr+qKRdUZo0D1tb7gfzPDM7oTSENfFoD4hpbx0x5S2VNPZ8gONllSIfWM6YhXFSzHK8=";
    const FTPS_OPENSSH_ECDSA_CERT_B64: &str = "MIICcDCCAVigAwIBAgIBZTANBgkqhkiG9w0BAQsFADArMSkwJwYDVQQDDCBOb3RlcGFkcHAgRlRQUyBPcGVuU1NIIENsaWVudCBDQTAeFw0yNjEyMzAyMTQ5MjBaFw0zNjEyMjcyMTQ5MjBaMCAxHjAcBgNVBAMMFW5vdGVwYWRwcC1mdHBzLWNsaWVudDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABO9gqSiRfA1aw+jlls9EeOQ7ctdj+QqWGcMaLW3REBlNWFqmWQZ8AC8bl+mNL1s/bX0Ne2nw7B480Q2Ccv7EIjOjdTBzMAwGA1UdEwEB/wQCMAAwDgYDVR0PAQH/BAQDAgeAMBMGA1UdJQQMMAoGCCsGAQUFBwMCMB0GA1UdDgQWBBTKzaT86yCjLCeK4TsnlyAdgiTzYjAfBgNVHSMEGDAWgBRM1Pdt8BGnOwQ4/4xJ2/QW0B+pdDANBgkqhkiG9w0BAQsFAAOCAQEAoPz84KwlH78qgvefKJFQlD4HPVIGsbQX6mk9oVKq3j5giw5+bCGnmJ18eAzDqnnKbBp4D+rXUi+2izPNZAKoKiRhF2A3TRt3I+DSCT42Au2tEfS+iuNkFByFwpr57H4rN5JLEgwCjuruYZzTYc4L4SQuFJz7biLtupUjBNhDZV50mixV7DNY6hOL8MdyoFUG9YyXZVDmvBDZJaEpWXO0p7hQvjMu1+x44//+4pgrxAA/aEQHgghyduq8sISl0KNh4743u+zznB6QVnoY3/dNjaXWFhV6ybIW0nru0CU50ueSCUn/FWHZcCqwWttBWX39GTdptWqCmOP1InIObfHbOQ==";
    const FTPS_OPENSSH_RSA_CERT_B64: &str = "MIIDOzCCAiOgAwIBAgIBZjANBgkqhkiG9w0BAQsFADArMSkwJwYDVQQDDCBOb3RlcGFkcHAgRlRQUyBPcGVuU1NIIENsaWVudCBDQTAeFw0yNjEyMzAyMTQ5MjBaFw0zNjEyMjcyMTQ5MjBaMCAxHjAcBgNVBAMMFW5vdGVwYWRwcC1mdHBzLWNsaWVudDCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoCggEBAIfknDOaLFYjq7zNjW2UHDnlg5rK8cic0xBQmK3LdLQQWAxtg8iaFWbvjkJI4xiv4QiFNiwlWb+bIzIxtgydI+YYD3AzU9j4fijmqRT+BcRG0DLh60G6TMdI9UxdH6KxtzeWuSGxALknImDxWTLBQSyyEmBfB+xmrChovAj1gXKXdi3uMMGD0p/c8/oP6XhiPxINLrmjy6US/9AbO73juOQB4V0f3iHQXc6biwULvx/QkXQu9ea/22NKsZPguN9uxJdRIUeZMW/T3zxp/UzRvzHpvop8wzr1M/xri5wWlg8qBPVUeHHcc+aTNG7/IwjwdA4WiMniqaqKo7lOA3J2ymECAwEAAaN1MHMwDAYDVR0TAQH/BAIwADAOBgNVHQ8BAf8EBAMCB4AwEwYDVR0lBAwwCgYIKwYBBQUHAwIwHQYDVR0OBBYEFER1KJZYk5Oq+PbGCkQHzCXg7yTYMB8GA1UdIwQYMBaAFEzU923wEac7BDj/jEnb9BbQH6l0MA0GCSqGSIb3DQEBCwUAA4IBAQClW1UjQGmf0WtnT52fsq7/557RiDoAfaz0LRVfKgWbqqUtwBytGwZe8C7dK0lZj89q3dTuyB/8ZWaPhi+rhYs0F1234kAmPJ2zC/I1HRy0WDE0ykRnQTfshIXljse7BU9fVpq3ExDDlxrlnmhJHSan66C+eEoHHPDi09VpxYBzjYEoqETp/uiBYjwGlAHm5jPeK4YEZJc3yAYxSEYH2xqPUoUQJOnjjkaGtU6NgIscy9ozhEff37ORMyW3ngj90Lez5I+WjF/mIhUqxkaWXSstw8S5W1zwTrWRMjvXQDaPZemT7AFuXBmc4lJGb9O4HV1iMmBRdlXHlCagIU/NuY5N";
    const FTPS_OPENSSH_ENCRYPTED_ED25519_CERT_B64: &str = "MIICQTCCASmgAwIBAgIBZzANBgkqhkiG9w0BAQsFADArMSkwJwYDVQQDDCBOb3RlcGFkcHAgRlRQUyBPcGVuU1NIIENsaWVudCBDQTAeFw0yNjEyMzAyMTQ5MjBaFw0zNjEyMjcyMTQ5MjBaMCAxHjAcBgNVBAMMFW5vdGVwYWRwcC1mdHBzLWNsaWVudDAqMAUGAytlcAMhAK1KosTy7SO3qrb5ujAajP+gPvISzoFAnw1xn39oXGKco3UwczAMBgNVHRMBAf8EAjAAMA4GA1UdDwEB/wQEAwIHgDATBgNVHSUEDDAKBggrBgEFBQcDAjAdBgNVHQ4EFgQUdsW5ZOXW7u5SFlTWoZ/c5jkREc8wHwYDVR0jBBgwFoAUTNT3bfARpzsEOP+MSdv0FtAfqXQwDQYJKoZIhvcNAQELBQADggEBAEdxgagrC2nPfx6IVXZc5ksvcL/qgRQ2WfpWyrNBxUrG+R+7rCQh/DWnv1SYoSiK2w4x4N09mqg0rM9DetTtqLByGY/fXjJxp84O0QTsC/bIWZ33alwk6+HmgyRvP+/A4/c7xSCHkVo5E7khrWZXE6KDhr9zIgzYYopz/qaI4nwj0kCeLWhQI11ZV1hCRXVmrrjTzfXxCA1dfg0EGnd6NZiY568b6cmc4IykPEFE30cvwXJQoTWJZ7Mznla5NFedNRp30KYFF2/ubMmfZ2JyKrVShNMma3vh/gAJw5bgQw05FoGg675wUXzACEGD0vzBh0GfCrQyJsShQ+P7Hd9Q5ew=";
    const FTPS_OPENSSH_ED25519_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACDLm47kQ/o2Yr9GLCBwx3L2XQIy7i7vTRNFwXVSojpEKwAAAJgwrVfBMK1X
wQAAAAtzc2gtZWQyNTUxOQAAACDLm47kQ/o2Yr9GLCBwx3L2XQIy7i7vTRNFwXVSojpEKw
AAAEBbtHLwWVZ/lD0+ZzBFBB+/xrby2N882WkpqVwdnij6NMubjuRD+jZiv0YsIHDHcvZd
AjLuLu9NE0XBdVKiOkQrAAAAFW5vdGVwYWRwcC1ycyB0ZXN0IGtleQ==
-----END OPENSSH PRIVATE KEY-----
"#;
    const FTPS_OPENSSH_ECDSA_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAaAAAABNlY2RzYS
1zaGEyLW5pc3RwMjU2AAAACG5pc3RwMjU2AAAAQQTvYKkokXwNWsPo5ZbPRHjkO3LXY/kK
lhnDGi1t0RAZTVhaplkGfAAvG5fpjS9bP219DXtp8OwePNENgnL+xCIzAAAAsHfB5zB3we
cwAAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBO9gqSiRfA1aw+jl
ls9EeOQ7ctdj+QqWGcMaLW3REBlNWFqmWQZ8AC8bl+mNL1s/bX0Ne2nw7B480Q2Ccv7EIj
MAAAAgaLw+gQoG844j3ATMgI5Q8U2031bwW8Dnk2zc7jOD4EcAAAAVbm90ZXBhZHBwLXJz
IHRlc3Qga2V5AQID
-----END OPENSSH PRIVATE KEY-----
"#;
    const FTPS_OPENSSH_RSA_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAABFwAAAAdzc2gtcn
NhAAAAAwEAAQAAAQEAh+ScM5osViOrvM2NbZQcOeWDmsrxyJzTEFCYrct0tBBYDG2DyJoV
Zu+OQkjjGK/hCIU2LCVZv5sjMjG2DJ0j5hgPcDNT2Ph+KOapFP4FxEbQMuHrQbpMx0j1TF
0forG3N5a5IbEAuSciYPFZMsFBLLISYF8H7GasKGi8CPWBcpd2Le4wwYPSn9zz+g/peGI/
Eg0uuaPLpRL/0Bs7veO45AHhXR/eIdBdzpuLBQu/H9CRdC715r/bY0qxk+C4327El1EhR5
kxb9PfPGn9TNG/Mem+inzDOvUz/GuLnBaWDyoE9VR4cdxz5pM0bv8jCPB0DhaIyeKpqoqj
uU4DcnbKYQAAA9COS4X0jkuF9AAAAAdzc2gtcnNhAAABAQCH5JwzmixWI6u8zY1tlBw55Y
OayvHInNMQUJity3S0EFgMbYPImhVm745CSOMYr+EIhTYsJVm/myMyMbYMnSPmGA9wM1PY
+H4o5qkU/gXERtAy4etBukzHSPVMXR+isbc3lrkhsQC5JyJg8VkywUEsshJgXwfsZqwoaL
wI9YFyl3Yt7jDBg9Kf3PP6D+l4Yj8SDS65o8ulEv/QGzu947jkAeFdH94h0F3Om4sFC78f
0JF0LvXmv9tjSrGT4LjfbsSXUSFHmTFv0988af1M0b8x6b6KfMM69TP8a4ucFpYPKgT1VH
hx3HPmkzRu/yMI8HQOFojJ4qmqiqO5TgNydsphAAAAAwEAAQAAAQASuVckbQvK2qNhIllo
Tc4N1Cfr/iaOY71ZNCG1YKE15kKbg8NysnhcdIl/bJeN4T36dJBgSM0y72dMFTlmR4iYvZ
vy87+L18FaVV3avJ2Cy9cIC8Tki4zksJLL8NDZE++Qwz3C/KaC3HeKL/cAXUxjoi2SBcYL
tqHl93hhK6KobS6/CqsEtmVyDhzHqXsChvhWW/wF0Vh8/WtbTfiLW2nfbmpCJ2ZPpg3w1o
r0eei7aSN3zE+HXZTyiefJYOwuFPGRZNbJkM1O+7zkeltqGHrHJNObKK0eD1yuALvCu2ja
m2gGctMWLqN5fUpMv6AHmwN+X0r3G7+qgaRagfifuf0ZAAAAgARZ/uG2sRoomBbdFq4EfV
rKoV0W35bfQaeNI5bsGkYBY6zmTONy1CUrxcDJuWMix1jch7MmiBJLlMgb7ZhFOPoUkEYm
oYK4gA2OT3ko5ptpg9W0w/jSMQkZ4WF/+Bb9OgsksgpQQZcoto8c83NseoSzDLOHHgs5I7
qcXSDiV1Q1AAAAgQC7ezH8Rt/0K7/tvxSmA9Tq0/t8BOG7sqA3CE5obFs3On22BPYZcHg/
kWjLME3fBJ7fxz103MP/svgCKlizTVIk2JcEFnTYfXkzwLvRpwUwy5Df65tbBT1yguZmK0
gMi4AX4dLR/dyvpDWG0txgb7HI+Bwv2g3jKs8Rlsxkbl2r9wAAAIEAuY7N1kLrtAd9Keap
UCfk9mxTvhu+MrHQKMC7TzoPh+ANrOMzc2l+vgz9WAqVBGnXLRWsof2mAXKNeUi9GvmOqE
wRe8GC9GyDRT9CcZo8OvK/ThfQOBuCREyhY7ZYKNcs4oi826pwU1269JjZbNVfsXQiVvDj
Ycrvtdn6XB5jtmcAAAAVbm90ZXBhZHBwLXJzIHRlc3Qga2V5AQIDBAUG
-----END OPENSSH PRIVATE KEY-----
"#;
    // Encrypted with the passphrase "testpass" (same fixture as SFTP tests).
    const FTPS_OPENSSH_ENCRYPTED_ED25519_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABC8nb/c94
0HRWRvSLbQU529AAAAGAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIK1KosTy7SO3qrb5
ujAajP+gPvISzoFAnw1xn39oXGKcAAAAoIIyEHA1Vbqy5CHvCnMFnb1qf9evvQq1FqyY2H
dmuD0rN5l4cMjTxCoGczWP0IjZe7YsSY8J6Q2QRlrWqBDeo0iZXPwFJDWjX0C6hCawgZ/d
XLfAtXE/z5i670zge4Ql/E3PmT7mBwtOmqhDUVucV79Y9pylZZgqVtPBgkx2l8RpKR1/Ao
UvYP6Ob5bwT7BKe9/l3MqMtqIHyIHDfTsXCPc=
-----END OPENSSH PRIVATE KEY-----
"#;
    const FTPS_OPENSSH_P521_UNSUPPORTED_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAArAAAABNlY2RzYS
1zaGEyLW5pc3RwNTIxAAAACG5pc3RwNTIxAAAAhQQB6bTUfMjG7XEMd/ZUoQedtndHFDw+
5rNhWYvdioFqmJl2rQrywDhj+bqj6c4Im3OdsEZkncVH83ZIgVA3hWbZIxUByCzE4tsPtb
4ZulfFDgoiDkjrjqOsXhDWYylJfmC+akhNmtnpVX8xg4mSAyiVm+/MVqm+eqHWTUQ5ndxU
J20bOKoAAAEYVN92wlTfdsIAAAATZWNkc2Etc2hhMi1uaXN0cDUyMQAAAAhuaXN0cDUyMQ
AAAIUEAem01HzIxu1xDHf2VKEHnbZ3RxQ8PuazYVmL3YqBapiZdq0K8sA4Y/m6o+nOCJtz
nbBGZJ3FR/N2SIFQN4Vm2SMVAcgsxOLbD7W+GbpXxQ4KIg5I646jrF4Q1mMpSX5gvmpITZ
rZ6VV/MYOJkgMolZvvzFapvnqh1k1EOZ3cVCdtGziqAAAAQgHiGxfLB2GENQSTzeyzRL2y
6NZI7aDFmBGOiT3mbTw1n7CExMVHMYn/xOhWgvvGktTlBuJglLbJ7ErZiJG07oSH+QAAAB
pub3RlcGFkcHAtcnMgcDUyMSB0ZXN0IGtleQ==
-----END OPENSSH PRIVATE KEY-----
"#;

    enum MockControl {
        Plain(TcpStream),
        Tls(Box<rustls::StreamOwned<rustls::ServerConnection, TcpStream>>),
    }

    impl Read for MockControl {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self {
                Self::Plain(stream) => stream.read(buf),
                Self::Tls(stream) => stream.read(buf),
            }
        }
    }

    impl Write for MockControl {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            match self {
                Self::Plain(stream) => stream.write(buf),
                Self::Tls(stream) => stream.write(buf),
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            match self {
                Self::Plain(stream) => stream.flush(),
                Self::Tls(stream) => stream.flush(),
            }
        }
    }

    impl MockControl {
        fn read_line(&mut self) -> Option<String> {
            let mut raw = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                match self.read(&mut byte) {
                    Ok(0) | Err(_) => return None,
                    Ok(_) => {
                        raw.push(byte[0]);
                        if byte[0] == b'\n' {
                            break;
                        }
                        if raw.len() > MAX_FTP_LINE {
                            return None;
                        }
                    }
                }
            }
            Some(
                String::from_utf8_lossy(&raw)
                    .trim_end_matches(['\r', '\n'])
                    .to_string(),
            )
        }

        fn write_line(&mut self, line: &str) {
            let _ = self.write_all(format!("{line}\r\n").as_bytes());
            let _ = self.flush();
        }

        fn close_data(&mut self) {
            match self {
                Self::Plain(stream) => {
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                }
                Self::Tls(stream) => {
                    stream.conn.send_close_notify();
                    while stream.conn.wants_write() {
                        if stream.conn.write_tls(&mut stream.sock).unwrap_or(0) == 0 {
                            break;
                        }
                    }
                    let _ = stream.sock.flush();
                    let _ = stream.sock.shutdown(std::net::Shutdown::Write);
                }
            }
        }
    }

    #[allow(deprecated)]
    fn mock_tls_server_config(
        cert_b64: &str,
        key_b64: &str,
        client_ca_b64: Option<&str>,
    ) -> rustls::ServerConfig {
        let cert_der = STANDARD.decode(cert_b64).unwrap();
        let key_der = STANDARD.decode(key_b64).unwrap();
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let builder = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap();
        let builder = match client_ca_b64 {
            Some(ca_b64) => {
                let mut roots = rustls::RootCertStore::empty();
                roots
                    .add(rustls::pki_types::CertificateDer::from(
                        STANDARD.decode(ca_b64).unwrap(),
                    ))
                    .unwrap();
                let verifier =
                    rustls::server::WebPkiClientVerifier::builder(std::sync::Arc::new(roots))
                        .build()
                        .unwrap();
                builder.with_client_cert_verifier(verifier)
            }
            None => builder.with_no_client_auth(),
        };
        builder
            .with_single_cert(
                vec![rustls::pki_types::CertificateDer::from(cert_der)],
                rustls::pki_types::PrivateKeyDer::Pkcs8(
                    rustls::pki_types::PrivatePkcs8KeyDer::from(key_der),
                ),
            )
            .unwrap()
    }

    fn accept_mock_tls(
        stream: TcpStream,
        config: std::sync::Arc<rustls::ServerConfig>,
    ) -> Result<rustls::StreamOwned<rustls::ServerConnection, TcpStream>, String> {
        let conn = rustls::ServerConnection::new(config).map_err(|e| e.to_string())?;
        let mut tls = rustls::StreamOwned::new(conn, stream);
        if tls.conn.is_handshaking()
            && let Err(error) = tls.conn.complete_io(&mut tls.sock)
        {
            // Flush a queued TLS alert and drain pending peer bytes before
            // closing. On Windows, closing with unread data sends a TCP RST
            // that can hide the alert from the client.
            while tls.conn.wants_write() {
                if tls.conn.write_tls(&mut tls.sock).is_err() {
                    break;
                }
            }
            let _ = tls.sock.flush();
            let _ = tls.sock.shutdown(std::net::Shutdown::Write);
            let _ = tls
                .sock
                .set_read_timeout(Some(std::time::Duration::from_millis(100)));
            let mut drain = [0u8; 512];
            let _ = tls.sock.read(&mut drain);
            let _ = tls.sock.shutdown(std::net::Shutdown::Both);
            return Err(error.to_string());
        }
        Ok(tls)
    }

    #[derive(Clone)]
    struct MockFtpOptions {
        reject_auth_tls: bool,
        implicit_tls: bool,
        reject_active_mode: bool,
        reject_pbsz: bool,
        reject_prot: bool,
        reject_prot_c: bool,
        abort_store: bool,
        client_ca_b64: Option<&'static str>,
        retr_payload: Vec<u8>,
    }

    impl Default for MockFtpOptions {
        fn default() -> Self {
            Self {
                reject_auth_tls: false,
                implicit_tls: false,
                reject_active_mode: false,
                reject_pbsz: false,
                reject_prot: false,
                reject_prot_c: false,
                abort_store: false,
                client_ca_b64: None,
                retr_payload: b"hello".to_vec(),
            }
        }
    }

    #[derive(Default)]
    struct MockFtpTranscript {
        stored: Vec<u8>,
        verbs: Vec<String>,
        commands: Vec<String>,
        control_tls: bool,
        data_tls_connections: usize,
        data_plain_connections: usize,
        pasv_requests: usize,
        epsv_requests: usize,
        port_requests: usize,
        eprt_requests: usize,
    }

    fn parse_mock_port(rest: &str) -> Option<SocketAddr> {
        let nums: Vec<u32> = rest
            .trim()
            .split(',')
            .map(|part| part.trim().parse::<u32>().ok())
            .collect::<Option<Vec<_>>>()?;
        if nums.len() != 6 || nums.iter().any(|&n| n > 255) {
            return None;
        }
        let port = nums[4] * 256 + nums[5];
        if port == 0 || port > u16::MAX as u32 {
            return None;
        }
        let ip =
            std::net::Ipv4Addr::new(nums[0] as u8, nums[1] as u8, nums[2] as u8, nums[3] as u8);
        Some(SocketAddr::new(IpAddr::V4(ip), port as u16))
    }

    fn parse_mock_eprt(rest: &str) -> Option<SocketAddr> {
        let delim = rest.chars().next()?;
        let fields: Vec<&str> = rest.split(delim).collect();
        if fields.len() != 5 || !fields[0].is_empty() || !fields[4].is_empty() {
            return None;
        }
        let port = fields[3].parse::<u16>().ok()?;
        if port == 0 {
            return None;
        }
        let ip: IpAddr = match fields[1] {
            "1" => IpAddr::V4(fields[2].parse().ok()?),
            "2" => IpAddr::V6(fields[2].parse().ok()?),
            _ => return None,
        };
        Some(SocketAddr::new(ip, port))
    }

    /// Spawn a local mock FTP server that supports explicit TLS (AUTH TLS,
    /// PBSZ 0, PROT P / PROT C), passive (PASV/EPSV) and active (PORT/EPRT)
    /// data connections. Returns the address and a handle yielding the
    /// transcript.
    fn spawn_mock_ftp_server(
        cert_b64: &'static str,
        key_b64: &'static str,
        reject_auth_tls: bool,
    ) -> (
        SocketAddr,
        std::thread::JoinHandle<Result<MockFtpTranscript, String>>,
    ) {
        spawn_mock_ftp_server_full(
            cert_b64,
            key_b64,
            MockFtpOptions {
                reject_auth_tls,
                ..MockFtpOptions::default()
            },
        )
    }

    /// Like [`spawn_mock_ftp_server`], but when `implicit_tls` is true the
    /// server performs the TLS handshake immediately on accept, sends the
    /// banner over TLS, rejects AUTH/FEAT, and expects PBSZ 0 / PROT P or
    /// PROT C after login (real implicit FTPS server behavior) before
    /// protecting or clearing data connections.
    fn spawn_mock_ftp_server_with_mode(
        cert_b64: &'static str,
        key_b64: &'static str,
        reject_auth_tls: bool,
        implicit_tls: bool,
    ) -> (
        SocketAddr,
        std::thread::JoinHandle<Result<MockFtpTranscript, String>>,
    ) {
        spawn_mock_ftp_server_full(
            cert_b64,
            key_b64,
            MockFtpOptions {
                reject_auth_tls,
                implicit_tls,
                ..MockFtpOptions::default()
            },
        )
    }

    /// Like [`spawn_mock_ftp_server_with_mode`], but when `client_ca_b64` is
    /// set the server requires a client certificate signed by that CA on both
    /// the control and data TLS connections.
    fn spawn_mock_ftp_server_with_mode_and_client_ca(
        cert_b64: &'static str,
        key_b64: &'static str,
        reject_auth_tls: bool,
        implicit_tls: bool,
        client_ca_b64: Option<&'static str>,
    ) -> (
        SocketAddr,
        std::thread::JoinHandle<Result<MockFtpTranscript, String>>,
    ) {
        spawn_mock_ftp_server_with_payload(
            cert_b64,
            key_b64,
            reject_auth_tls,
            implicit_tls,
            client_ca_b64,
            b"hello".to_vec(),
        )
    }

    /// Mock FTP server whose RETR data responses send `retr_payload`.
    fn spawn_mock_ftp_server_with_payload(
        cert_b64: &'static str,
        key_b64: &'static str,
        reject_auth_tls: bool,
        implicit_tls: bool,
        client_ca_b64: Option<&'static str>,
        retr_payload: Vec<u8>,
    ) -> (
        SocketAddr,
        std::thread::JoinHandle<Result<MockFtpTranscript, String>>,
    ) {
        spawn_mock_ftp_server_full(
            cert_b64,
            key_b64,
            MockFtpOptions {
                reject_auth_tls,
                implicit_tls,
                reject_active_mode: false,
                reject_pbsz: false,
                reject_prot: false,
                reject_prot_c: false,
                abort_store: false,
                client_ca_b64,
                retr_payload,
            },
        )
    }

    fn spawn_mock_ftp_server_full(
        cert_b64: &'static str,
        key_b64: &'static str,
        options: MockFtpOptions,
    ) -> (
        SocketAddr,
        std::thread::JoinHandle<Result<MockFtpTranscript, String>>,
    ) {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || -> Result<MockFtpTranscript, String> {
            let (tcp, _) = listener.accept().map_err(|e| e.to_string())?;
            tcp.set_read_timeout(Some(Duration::from_secs(5))).ok();
            tcp.set_write_timeout(Some(Duration::from_secs(5))).ok();
            let data_listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
            let config = std::sync::Arc::new(mock_tls_server_config(
                cert_b64,
                key_b64,
                options.client_ca_b64,
            ));
            let mut tls_config: Option<std::sync::Arc<rustls::ServerConfig>> = None;
            let mut protected = false;
            let mut transcript = MockFtpTranscript::default();
            let mut active_target: Option<SocketAddr> = None;
            let mut logged_in = false;
            let mut pbsz_done = false;
            let mut ctl = if options.implicit_tls {
                let tls = accept_mock_tls(tcp, config.clone())?;
                tls_config = Some(config.clone());
                transcript.control_tls = true;
                Some(MockControl::Tls(Box::new(tls)))
            } else {
                Some(MockControl::Plain(tcp))
            };
            ctl.as_mut().unwrap().write_line("220 mock ready");
            while let Some(line) = ctl.as_mut().unwrap().read_line() {
                let upper = line.to_ascii_uppercase();
                let verb = upper.split_whitespace().next().unwrap_or("");
                if !verb.is_empty() {
                    transcript.verbs.push(verb.to_string());
                }
                transcript.commands.push(line.clone());
                if options.implicit_tls && matches!(verb, "AUTH" | "FEAT") {
                    return Err(format!("unexpected explicit TLS command: {line}"));
                }
                if options.implicit_tls && matches!(verb, "PBSZ" | "PROT") && !logged_in {
                    return Err(format!("{verb} before login: {line}"));
                }
                match verb {
                    "AUTH" if upper == "AUTH TLS" => {
                        if options.reject_auth_tls {
                            ctl.as_mut()
                                .unwrap()
                                .write_line("502 AUTH TLS not supported");
                            continue;
                        }
                        ctl.as_mut().unwrap().write_line("234 AUTH TLS ok");
                        let old = ctl.take().unwrap();
                        let MockControl::Plain(stream) = old else {
                            return Err("control not plain".to_string());
                        };
                        let tls = accept_mock_tls(stream, config.clone())?;
                        tls_config = Some(config.clone());
                        transcript.control_tls = true;
                        ctl = Some(MockControl::Tls(Box::new(tls)));
                    }
                    "PBSZ" => {
                        if options.reject_pbsz {
                            ctl.as_mut().unwrap().write_line("503 PBSZ rejected");
                        } else if upper == "PBSZ 0" {
                            pbsz_done = true;
                            ctl.as_mut().unwrap().write_line("200 PBSZ ok");
                        } else {
                            ctl.as_mut().unwrap().write_line("501 Bad PBSZ");
                        }
                    }
                    "PROT" => {
                        if options.reject_prot {
                            ctl.as_mut().unwrap().write_line("534 PROT P rejected");
                        } else if upper == "PROT P" && pbsz_done {
                            protected = true;
                            ctl.as_mut().unwrap().write_line("200 PROT P ok");
                        } else if upper == "PROT C" && pbsz_done {
                            if options.reject_prot_c {
                                ctl.as_mut().unwrap().write_line("534 PROT C rejected");
                            } else {
                                protected = false;
                                ctl.as_mut().unwrap().write_line("200 PROT C ok");
                            }
                        } else {
                            ctl.as_mut().unwrap().write_line("503 PROT rejected");
                        }
                    }
                    "USER" => ctl.as_mut().unwrap().write_line("331 Password required"),
                    "PASS" => {
                        logged_in = true;
                        ctl.as_mut().unwrap().write_line("230 Logged in");
                    }
                    "TYPE" => ctl.as_mut().unwrap().write_line("200 Type set"),
                    "CWD" => ctl.as_mut().unwrap().write_line("250 CWD ok"),
                    "PWD" => ctl.as_mut().unwrap().write_line("257 \"/sub\""),
                    "MKD" => ctl.as_mut().unwrap().write_line("257 \"/newdir\" created"),
                    "RMD" | "DELE" => ctl.as_mut().unwrap().write_line("250 OK"),
                    "PASV" => {
                        transcript.pasv_requests += 1;
                        let port = data_listener
                            .local_addr()
                            .map_err(|e| e.to_string())?
                            .port();
                        ctl.as_mut().unwrap().write_line(&format!(
                            "227 Entering Passive Mode (127,0,0,1,{},{}).",
                            port / 256,
                            port % 256
                        ));
                    }
                    "EPSV" => {
                        transcript.epsv_requests += 1;
                        let port = data_listener
                            .local_addr()
                            .map_err(|e| e.to_string())?
                            .port();
                        ctl.as_mut().unwrap().write_line(&format!(
                            "229 Entering Extended Passive Mode (|||{}|)",
                            port
                        ));
                    }
                    "PORT" => {
                        transcript.port_requests += 1;
                        if options.reject_active_mode {
                            ctl.as_mut()
                                .unwrap()
                                .write_line("502 Active mode not supported");
                            continue;
                        }
                        let target = line.split_whitespace().nth(1).and_then(parse_mock_port);
                        match target {
                            Some(addr) => {
                                active_target = Some(addr);
                                ctl.as_mut().unwrap().write_line("200 PORT ok");
                            }
                            None => ctl.as_mut().unwrap().write_line("501 Bad PORT"),
                        }
                    }
                    "EPRT" => {
                        transcript.eprt_requests += 1;
                        if options.reject_active_mode {
                            ctl.as_mut()
                                .unwrap()
                                .write_line("502 Active mode not supported");
                            continue;
                        }
                        let target = line.split_whitespace().nth(1).and_then(parse_mock_eprt);
                        match target {
                            Some(addr) => {
                                active_target = Some(addr);
                                ctl.as_mut().unwrap().write_line("200 EPRT ok");
                            }
                            None => ctl.as_mut().unwrap().write_line("501 Bad EPRT"),
                        }
                    }
                    "LIST" | "RETR" | "STOR" => {
                        ctl.as_mut()
                            .unwrap()
                            .write_line("150 Opening data connection");
                        let data_tcp = if let Some(target) = active_target.take() {
                            TcpStream::connect_timeout(&target, Duration::from_secs(5))
                                .map_err(|e| format!("active connect to {target} failed: {e}"))?
                        } else {
                            let (tcp, _) = data_listener.accept().map_err(|e| e.to_string())?;
                            tcp
                        };
                        data_tcp.set_read_timeout(Some(Duration::from_secs(5))).ok();
                        data_tcp
                            .set_write_timeout(Some(Duration::from_secs(5)))
                            .ok();
                        if options.abort_store && verb == "STOR" {
                            // Abort the upload by closing the data connection
                            // immediately and sending the final error response.
                            drop(data_tcp);
                            ctl.as_mut().unwrap().write_line("426 Transfer aborted");
                            continue;
                        }
                        let mut data = if protected {
                            let Some(config) = tls_config.clone() else {
                                return Err("TLS config missing".to_string());
                            };
                            transcript.data_tls_connections += 1;
                            MockControl::Tls(Box::new(accept_mock_tls(data_tcp, config)?))
                        } else {
                            transcript.data_plain_connections += 1;
                            MockControl::Plain(data_tcp)
                        };
                        match verb {
                            "LIST" => {
                                data.write_line("-rw-r--r-- 1 user group 5 Jan 1 00:00 hello.txt");
                                data.close_data();
                                ctl.as_mut().unwrap().write_line("226 Transfer complete");
                            }
                            "RETR" => {
                                data.write_all(&options.retr_payload)
                                    .map_err(|e| e.to_string())?;
                                data.flush().map_err(|e| e.to_string())?;
                                data.close_data();
                                ctl.as_mut().unwrap().write_line("226 Transfer complete");
                            }
                            "STOR" => {
                                let mut payload = Vec::new();
                                data.read_to_end(&mut payload).map_err(|e| e.to_string())?;
                                transcript.stored = payload;
                                data.close_data();
                                ctl.as_mut().unwrap().write_line("226 Transfer complete");
                            }
                            _ => unreachable!(),
                        }
                    }
                    "QUIT" => {
                        ctl.as_mut().unwrap().write_line("221 Bye");
                        break;
                    }
                    _ => ctl
                        .as_mut()
                        .unwrap()
                        .write_line("502 Command not implemented"),
                }
            }
            Ok(transcript)
        });
        (addr, handle)
    }

    fn write_pem(dir: &std::path::Path, name: &str, label: &str, b64: &str) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        let body: Vec<&str> = b64
            .as_bytes()
            .chunks(64)
            .map(|chunk| std::str::from_utf8(chunk).unwrap())
            .collect();
        fs::write(
            &path,
            format!(
                "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
                body.join("\n")
            ),
        )
        .unwrap();
        path
    }

    fn write_cert_pem(dir: &std::path::Path, name: &str, b64: &str) -> PathBuf {
        write_pem(dir, name, "CERTIFICATE", b64)
    }

    fn ftps_temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("npp-ftps-{tag}-{}-{nanos}", std::process::id()))
    }

    fn connect_error(conn: &RemoteConnection) -> String {
        match RemoteSession::connect(conn) {
            Ok(_) => panic!("connection unexpectedly succeeded"),
            Err(error) => error,
        }
    }

    fn ftps_profile(
        port: u16,
        ca_cert_path: String,
        accept_invalid_certs: bool,
    ) -> RemoteConnection {
        RemoteConnection {
            name: "mock".to_string(),
            host: "127.0.0.1".to_string(),
            port,
            username: "u".to_string(),
            password: "secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "ftps".to_string(),
            key_path: String::new(),
            key_passphrase: String::new(),
            use_ssh_agent: false,
            ca_cert_path,
            accept_invalid_certs,
            client_cert_path: String::new(),
            client_key_path: String::new(),
            client_key_passphrase: String::new(),
            passive: true,
            data_protection: "private".to_string(),
        }
    }

    #[test]
    fn ftps_connect_with_custom_ca_runs_all_operations_over_tls() {
        let dir = ftps_temp_dir("ok");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let (addr, handle) = spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false);
        let me = resolve_quick_connect_settings(
            RemoteProtocol::Ftps,
            &addr.port().to_string(),
            "",
            "",
            "",
            false,
            None,
        )
        .unwrap();
        assert_eq!(me.port, addr.port());
        let conn = ftps_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        let mut session = RemoteSession::connect(&conn).expect("FTPS connect with custom CA");
        assert_eq!(session.protocol(), RemoteProtocol::Ftps);
        let files = session.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "hello.txt");
        assert_eq!(files[0].size, 5);
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session.store("/stored.txt", b"uploaded").unwrap();
        session.mkdir("/newdir").unwrap();
        session.rmdir("/newdir").unwrap();
        session.delete("/hello.txt").unwrap();
        session.cwd("/sub").unwrap();
        assert_eq!(session.pwd(), "/sub");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"uploaded");
        assert!(transcript.control_tls);
        assert_eq!(transcript.data_tls_connections, 3);
        assert_eq!(transcript.data_plain_connections, 0);
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PBSZ 0")
        );
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PROT P")
        );
        assert!(
            !transcript
                .commands
                .iter()
                .any(|command| command == "PROT C")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_data_protection_parse_validate_and_profile_roundtrip() {
        use RemoteProtocol::{Ftp, Ftps, Ftpsi, Sftp};
        assert_eq!(FtpDataProtection::default(), FtpDataProtection::Private);
        assert_eq!(FtpDataProtection::Private.as_str(), "private");
        assert_eq!(FtpDataProtection::Clear.as_str(), "clear");
        assert_eq!(FtpDataProtection::Private.command(), "PROT P");
        assert_eq!(FtpDataProtection::Clear.command(), "PROT C");
        assert!(FtpDataProtection::Private.protects_data());
        assert!(!FtpDataProtection::Clear.protects_data());
        for value in [
            "", "private", "PRIVATE", "private ", "prot_p", "prot-p", "p",
        ] {
            assert_eq!(
                FtpDataProtection::parse(value).unwrap(),
                FtpDataProtection::Private,
                "{value:?}"
            );
        }
        for value in ["clear", "CLEAR", " clear ", "prot_c", "prot-c", "c"] {
            assert_eq!(
                FtpDataProtection::parse(value).unwrap(),
                FtpDataProtection::Clear,
                "{value:?}"
            );
        }
        let error = FtpDataProtection::parse("bogus").unwrap_err();
        assert!(
            error.contains("Unsupported FTPS data protection"),
            "{error}"
        );

        assert_eq!(
            validate_ftps_data_protection(Ftps, "").unwrap(),
            FtpDataProtection::Private
        );
        assert_eq!(
            validate_ftps_data_protection(Ftps, "clear").unwrap(),
            FtpDataProtection::Clear
        );
        assert_eq!(
            validate_ftps_data_protection(Ftpsi, "prot_c").unwrap(),
            FtpDataProtection::Clear
        );
        assert_eq!(
            validate_ftps_data_protection(Ftp, "private").unwrap(),
            FtpDataProtection::Private
        );
        assert_eq!(
            validate_ftps_data_protection(Sftp, "").unwrap(),
            FtpDataProtection::Private
        );
        for protocol in [Ftp, Sftp] {
            let error = validate_ftps_data_protection(protocol, "clear").unwrap_err();
            assert!(error.contains("only supported for FTPS"), "{error}");
        }
        assert!(validate_ftps_data_protection(Ftps, "bogus").is_err());

        let legacy: RemoteConnection =
            serde_json::from_str(r#"{"name":"old","host":"example.com"}"#).unwrap();
        assert_eq!(legacy.data_protection, "private");
        assert_eq!(
            legacy.data_protection_kind().unwrap(),
            FtpDataProtection::Private
        );
        let clear: RemoteConnection = serde_json::from_str(
            r#"{"name":"c","host":"example.com","protocol":"ftps","data_protection":"clear"}"#,
        )
        .unwrap();
        assert_eq!(
            clear.data_protection_kind().unwrap(),
            FtpDataProtection::Clear
        );
        let roundtrip = serde_json::to_string(&clear).unwrap();
        assert_eq!(
            serde_json::from_str::<RemoteConnection>(&roundtrip).unwrap(),
            clear
        );
        let debug = format!("{clear:?}");
        assert!(debug.contains("data_protection: \"clear\""), "{debug}");

        // Connection APIs reject clear data protection for FTP/SFTP before
        // any network I/O and keep secrets out of the error.
        for protocol in ["ftp", "sftp"] {
            let conn = RemoteConnection {
                name: "bad".to_string(),
                host: "127.0.0.1".to_string(),
                port: 1,
                username: "u".to_string(),
                password: "secret-password".to_string(),
                remote_dir: "/".to_string(),
                protocol: protocol.to_string(),
                data_protection: "clear".to_string(),
                ..RemoteConnection::default()
            };
            let error = connect_error(&conn);
            assert!(error.contains("only supported for FTPS"), "{error}");
            assert!(!error.contains("secret-password"), "{error}");
            let error = match RemoteSession::connect_interactive(&conn) {
                Ok(_) => panic!("interactive connect unexpectedly succeeded"),
                Err(error) => error,
            };
            assert!(error.contains("only supported for FTPS"), "{error}");
            assert!(!error.contains("secret-password"), "{error}");
        }
    }

    #[test]
    fn ftps_explicit_prot_c_keeps_control_tls_and_uses_plain_data() {
        let dir = ftps_temp_dir("prot-c-explicit");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let (addr, handle) = spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false);
        let mut conn = ftps_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        conn.data_protection = "clear".to_string();
        let mut session = RemoteSession::connect(&conn).expect("explicit FTPS PROT C connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftps);
        let files = session.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "hello.txt");
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        let mut streamed = Vec::new();
        session
            .download_to_writer("/hello.txt", &mut streamed, DownloadOptions::in_memory())
            .unwrap();
        assert_eq!(streamed, b"hello");
        session.store("/stored.txt", b"uploaded-clear").unwrap();
        session.mkdir("/newdir").unwrap();
        session.rmdir("/newdir").unwrap();
        session.delete("/hello.txt").unwrap();
        session.cwd("/sub").unwrap();
        assert_eq!(session.pwd(), "/sub");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"uploaded-clear");
        assert!(transcript.control_tls);
        assert_eq!(transcript.data_tls_connections, 0);
        assert_eq!(transcript.data_plain_connections, 4);
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PBSZ 0")
        );
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PROT C")
        );
        assert!(
            !transcript
                .commands
                .iter()
                .any(|command| command == "PROT P")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_prot_c_reports_server_rejection_without_leaking_secrets() {
        let (addr, handle) = spawn_mock_ftp_server_full(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            MockFtpOptions {
                reject_prot_c: true,
                ..MockFtpOptions::default()
            },
        );
        let mut conn = ftps_profile(addr.port(), String::new(), true);
        conn.data_protection = "clear".to_string();
        let error = connect_error(&conn);
        assert!(error.contains("PROT C failed"), "{error}");
        assert!(error.contains("534"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let transcript = handle.join().unwrap().unwrap();
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PBSZ 0")
        );
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PROT C")
        );
    }

    #[test]
    fn implicit_ftps_prot_c_negotiates_after_login_and_uses_plain_data() {
        let dir = ftps_temp_dir("prot-c-implicit");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let (addr, handle) =
            spawn_mock_ftp_server_with_mode(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false, true);
        let mut conn = ftpsi_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        conn.data_protection = "clear".to_string();
        let mut session = RemoteSession::connect(&conn).expect("implicit FTPS PROT C connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftpsi);
        let files = session.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "hello.txt");
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session
            .store("/stored.txt", b"uploaded-implicit-clear")
            .unwrap();
        session.mkdir("/newdir").unwrap();
        session.rmdir("/newdir").unwrap();
        session.delete("/hello.txt").unwrap();
        session.cwd("/sub").unwrap();
        assert_eq!(session.pwd(), "/sub");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"uploaded-implicit-clear");
        assert!(transcript.control_tls);
        assert_eq!(transcript.data_tls_connections, 0);
        assert_eq!(transcript.data_plain_connections, 3);
        let pass = transcript
            .verbs
            .iter()
            .position(|verb| verb == "PASS")
            .expect("login must be sent");
        let pbsz = transcript
            .verbs
            .iter()
            .position(|verb| verb == "PBSZ")
            .expect("implicit FTPS must send PBSZ");
        let prot = transcript
            .verbs
            .iter()
            .position(|verb| verb == "PROT")
            .expect("implicit FTPS must send PROT");
        assert!(pass < pbsz && pbsz < prot, "{:?}", transcript.verbs);
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PBSZ 0")
        );
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PROT C")
        );
        assert!(
            !transcript
                .commands
                .iter()
                .any(|command| command == "PROT P")
        );
        assert!(!transcript.verbs.iter().any(|verb| verb == "AUTH"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_active_mode_prot_c_uses_plain_data_for_explicit_and_implicit() {
        let dir = ftps_temp_dir("prot-c-active");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        for implicit in [false, true] {
            let (addr, handle) = if implicit {
                spawn_mock_ftp_server_with_mode(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false, true)
            } else {
                spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false)
            };
            let mut conn = if implicit {
                ftpsi_profile(addr.port(), ca.to_string_lossy().into_owned(), false)
            } else {
                ftps_profile(addr.port(), ca.to_string_lossy().into_owned(), false)
            };
            conn.passive = false;
            conn.data_protection = "clear".to_string();
            let mut session = RemoteSession::connect(&conn).expect("active FTPS PROT C connect");
            let files = session.list().unwrap();
            assert_eq!(files[0].name, "hello.txt");
            assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
            session.store("/active-clear.txt", b"active-clear").unwrap();
            session.delete("/hello.txt").unwrap();
            session.mkdir("/newdir").unwrap();
            session.rmdir("/newdir").unwrap();
            session.cwd("/sub").unwrap();
            assert_eq!(session.pwd(), "/sub");
            session.quit();
            let transcript = handle.join().unwrap().unwrap();
            assert_eq!(transcript.stored, b"active-clear");
            assert!(transcript.control_tls);
            assert_eq!(transcript.data_tls_connections, 0);
            assert_eq!(transcript.data_plain_connections, 3);
            assert!(transcript.port_requests >= 3);
            assert_eq!(transcript.pasv_requests, 0);
            assert!(
                transcript
                    .commands
                    .iter()
                    .any(|command| command == "PROT C")
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_accept_invalid_certs_override_allows_self_signed_server() {
        let (addr, handle) = spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false);
        let conn = ftps_profile(addr.port(), String::new(), true);
        let mut session = RemoteSession::connect(&conn).expect("insecure FTPS connect");
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        session.quit();
        handle.join().unwrap().unwrap();
    }

    #[test]
    fn ftps_rejects_self_signed_and_hostname_mismatch_with_clear_errors() {
        let (addr, handle) = spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false);
        let conn = ftps_profile(addr.port(), String::new(), false);
        let error = connect_error(&conn);
        assert!(error.contains("certificate verification failed"), "{error}");
        assert!(error.contains("self-signed or unknown CA"), "{error}");
        assert!(error.contains("127.0.0.1"), "{error}");
        assert!(error.contains("ca_cert_path"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let _ = handle.join();

        let dir = ftps_temp_dir("wrong");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let (addr, handle) = spawn_mock_ftp_server(FTPS_WRONG_CERT_B64, FTPS_WRONG_KEY_B64, false);
        let conn = ftps_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        let error = connect_error(&conn);
        assert!(error.contains("does not match the host name"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let _ = handle.join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_reports_missing_auth_tls_and_invalid_ca_files() {
        let (addr, handle) = spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, true);
        let conn = ftps_profile(addr.port(), String::new(), true);
        let error = connect_error(&conn);
        assert!(error.contains("AUTH TLS failed"), "{error}");
        assert!(error.contains("502"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let _ = handle.join();

        let dir = ftps_temp_dir("ca");
        let missing = dir.join("missing.pem");
        let conn = ftps_profile(1, missing.to_string_lossy().into_owned(), false);
        let error = connect_error(&conn);
        assert!(
            error.contains("Failed to read CA certificate file"),
            "{error}"
        );
        assert!(!error.contains("secret-password"), "{error}");

        let empty = dir.join("empty.pem");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&empty, "not a certificate").unwrap();
        let conn = ftps_profile(1, empty.to_string_lossy().into_owned(), false);
        let error = connect_error(&conn);
        assert!(error.contains("no certificates found"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    fn ftpsi_profile(
        port: u16,
        ca_cert_path: String,
        accept_invalid_certs: bool,
    ) -> RemoteConnection {
        RemoteConnection {
            protocol: "ftpsi".to_string(),
            port,
            ..ftps_profile(port, ca_cert_path, accept_invalid_certs)
        }
    }

    #[test]
    fn implicit_ftps_connect_with_custom_ca_runs_all_operations_over_tls() {
        let dir = ftps_temp_dir("implicit-ok");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let (addr, handle) =
            spawn_mock_ftp_server_with_mode(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false, true);
        let quick = resolve_quick_connect_settings(
            RemoteProtocol::Ftpsi,
            &addr.port().to_string(),
            "",
            "",
            "",
            false,
            None,
        )
        .unwrap();
        assert_eq!(quick.port, addr.port());
        let conn = ftpsi_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        let mut session = RemoteSession::connect(&conn).expect("implicit FTPS connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftpsi);
        let files = session.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "hello.txt");
        assert_eq!(files[0].size, 5);
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session.store("/stored.txt", b"uploaded").unwrap();
        session.mkdir("/newdir").unwrap();
        session.rmdir("/newdir").unwrap();
        session.delete("/hello.txt").unwrap();
        session.cwd("/sub").unwrap();
        assert_eq!(session.pwd(), "/sub");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"uploaded");
        let pass = transcript
            .verbs
            .iter()
            .position(|verb| verb == "PASS")
            .expect("login must be sent");
        let pbsz = transcript
            .verbs
            .iter()
            .position(|verb| verb == "PBSZ")
            .expect("implicit FTPS must send PBSZ");
        let prot = transcript
            .verbs
            .iter()
            .position(|verb| verb == "PROT")
            .expect("implicit FTPS must send PROT");
        assert!(pass < pbsz && pbsz < prot, "{:?}", transcript.verbs);
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PBSZ 0")
        );
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PROT P")
        );
        assert!(transcript.control_tls);
        assert_eq!(transcript.data_tls_connections, 3);
        assert_eq!(transcript.data_plain_connections, 0);
        assert!(!transcript.verbs.iter().any(|verb| verb == "AUTH"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn implicit_ftps_reports_pbsz_and_prot_rejections() {
        let (addr, handle) = spawn_mock_ftp_server_full(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            MockFtpOptions {
                implicit_tls: true,
                reject_pbsz: true,
                ..MockFtpOptions::default()
            },
        );
        let conn = ftpsi_profile(addr.port(), String::new(), true);
        let error = connect_error(&conn);
        assert!(error.contains("PBSZ failed"), "{error}");
        assert!(error.contains("503"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let transcript = handle.join().unwrap().unwrap();
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PBSZ 0")
        );
        assert!(!transcript.verbs.iter().any(|verb| verb == "PROT"));

        let (addr, handle) = spawn_mock_ftp_server_full(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            MockFtpOptions {
                implicit_tls: true,
                reject_prot: true,
                ..MockFtpOptions::default()
            },
        );
        let conn = ftpsi_profile(addr.port(), String::new(), true);
        let error = connect_error(&conn);
        assert!(error.contains("PROT P failed"), "{error}");
        assert!(error.contains("534"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let transcript = handle.join().unwrap().unwrap();
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PBSZ 0")
        );
        assert!(
            transcript
                .commands
                .iter()
                .any(|command| command == "PROT P")
        );
    }

    #[test]
    fn implicit_ftps_accept_invalid_certs_override_allows_self_signed_server() {
        let (addr, handle) =
            spawn_mock_ftp_server_with_mode(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false, true);
        let conn = ftpsi_profile(addr.port(), String::new(), true);
        let mut session = RemoteSession::connect(&conn).expect("insecure implicit FTPS connect");
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        session.quit();
        handle.join().unwrap().unwrap();
    }

    #[test]
    fn implicit_ftps_rejects_self_signed_hostname_mismatch_and_invalid_ca() {
        let (addr, handle) =
            spawn_mock_ftp_server_with_mode(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false, true);
        let conn = ftpsi_profile(addr.port(), String::new(), false);
        let error = connect_error(&conn);
        assert!(error.contains("certificate verification failed"), "{error}");
        assert!(error.contains("self-signed or unknown CA"), "{error}");
        assert!(error.contains("127.0.0.1"), "{error}");
        assert!(error.contains("ca_cert_path"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let _ = handle.join();

        let dir = ftps_temp_dir("implicit-wrong");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let (addr, handle) =
            spawn_mock_ftp_server_with_mode(FTPS_WRONG_CERT_B64, FTPS_WRONG_KEY_B64, false, true);
        let conn = ftpsi_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        let error = connect_error(&conn);
        assert!(error.contains("does not match the host name"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let _ = handle.join();

        let missing = dir.join("missing.pem");
        let conn = ftpsi_profile(1, missing.to_string_lossy().into_owned(), false);
        let error = connect_error(&conn);
        assert!(
            error.contains("Failed to read CA certificate file"),
            "{error}"
        );
        assert!(!error.contains("secret-password"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn implicit_ftps_profile_rejects_sftp_credentials() {
        let conn = RemoteConnection {
            key_path: "/home/u/.ssh/id_ed25519".to_string(),
            ..ftpsi_profile(1, String::new(), false)
        };
        let error = connect_error(&conn);
        assert!(error.contains("only supported for SFTP"), "{error}");
        let conn = RemoteConnection {
            use_ssh_agent: true,
            ..ftpsi_profile(1, String::new(), false)
        };
        let error = connect_error(&conn);
        assert!(error.contains("SSH agent"), "{error}");
    }

    fn ftps_profile_with_client_auth(
        port: u16,
        ca_cert_path: String,
        client_cert_path: String,
        client_key_path: String,
        client_key_passphrase: &str,
    ) -> RemoteConnection {
        RemoteConnection {
            client_cert_path,
            client_key_path,
            client_key_passphrase: client_key_passphrase.to_string(),
            ..ftps_profile(port, ca_cert_path, false)
        }
    }

    #[test]
    fn ftps_client_cert_auth_works_for_explicit_and_implicit_tls() {
        let dir = ftps_temp_dir("client-explicit");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let cert = write_cert_pem(&dir, "client.pem", FTPS_CLIENT_CERT_B64);
        let key = write_pem(&dir, "client.key", "PRIVATE KEY", FTPS_CLIENT_KEY_B64);
        let cert_path = cert.to_string_lossy().into_owned();
        let key_path = key.to_string_lossy().into_owned();

        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            Some(FTPS_CLIENT_CA_B64),
        );
        let conn = ftps_profile_with_client_auth(
            addr.port(),
            ca.to_string_lossy().into_owned(),
            cert_path.clone(),
            key_path.clone(),
            "",
        );
        let mut session = RemoteSession::connect(&conn).expect("explicit FTPS client cert connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftps);
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session.store("/stored.txt", b"uploaded-client").unwrap();
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"uploaded-client");

        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            true,
            Some(FTPS_CLIENT_CA_B64),
        );
        let conn = RemoteConnection {
            protocol: "ftpsi".to_string(),
            ..ftps_profile_with_client_auth(
                addr.port(),
                ca.to_string_lossy().into_owned(),
                cert_path,
                key_path,
                "",
            )
        };
        let mut session = RemoteSession::connect(&conn).expect("implicit FTPS client cert connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftpsi);
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session.quit();
        handle.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_client_cert_auth_requires_valid_client_certificate() {
        let dir = ftps_temp_dir("client-required");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);

        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            Some(FTPS_CLIENT_CA_B64),
        );
        let conn = ftps_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        let error = connect_error(&conn);
        assert!(error.contains("client certificate"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let _ = handle.join();

        let untrusted_cert = write_cert_pem(&dir, "untrusted.pem", FTPS_TEST_CERT_B64);
        let untrusted_key = write_pem(&dir, "untrusted.key", "PRIVATE KEY", FTPS_TEST_KEY_B64);
        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            Some(FTPS_CLIENT_CA_B64),
        );
        let conn = ftps_profile_with_client_auth(
            addr.port(),
            ca.to_string_lossy().into_owned(),
            untrusted_cert.to_string_lossy().into_owned(),
            untrusted_key.to_string_lossy().into_owned(),
            "",
        );
        let error = connect_error(&conn);
        assert!(error.contains("client certificate"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        let _ = handle.join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_client_cert_auth_reports_missing_invalid_and_mismatched_files() {
        let dir = ftps_temp_dir("client-invalid");
        let cert = write_cert_pem(&dir, "client.pem", FTPS_CLIENT_CERT_B64);
        let key = write_pem(&dir, "client.key", "PRIVATE KEY", FTPS_CLIENT_KEY_B64);
        let cert_path = cert.to_string_lossy().into_owned();
        let key_path = key.to_string_lossy().into_owned();
        let base = ftps_profile(1, String::new(), false);

        let missing_cert = dir.join("missing-cert.pem");
        let conn = RemoteConnection {
            client_cert_path: missing_cert.to_string_lossy().into_owned(),
            client_key_path: key_path.clone(),
            ..base.clone()
        };
        let error = connect_error(&conn);
        assert!(
            error.contains("Failed to read client certificate file"),
            "{error}"
        );
        assert!(!error.contains("secret-password"), "{error}");

        let missing_key = dir.join("missing-key.pem");
        let conn = RemoteConnection {
            client_cert_path: cert_path.clone(),
            client_key_path: missing_key.to_string_lossy().into_owned(),
            ..base.clone()
        };
        let error = connect_error(&conn);
        assert!(
            error.contains("Failed to read client private key file"),
            "{error}"
        );
        assert!(!error.contains("secret-password"), "{error}");

        let bad_cert = dir.join("bad-cert.pem");
        fs::write(&bad_cert, "not a certificate").unwrap();
        let conn = RemoteConnection {
            client_cert_path: bad_cert.to_string_lossy().into_owned(),
            client_key_path: key_path.clone(),
            ..base.clone()
        };
        let error = connect_error(&conn);
        assert!(error.contains("no certificates found"), "{error}");

        let bad_key = dir.join("bad-key.pem");
        fs::write(&bad_key, "not a key").unwrap();
        let conn = RemoteConnection {
            client_cert_path: cert_path.clone(),
            client_key_path: bad_key.to_string_lossy().into_owned(),
            ..base.clone()
        };
        let error = connect_error(&conn);
        assert!(error.contains("not a PEM private key"), "{error}");

        let corrupt_key = write_pem(&dir, "corrupt-key.pem", "PRIVATE KEY", "AAAA");
        let conn = RemoteConnection {
            client_cert_path: cert_path.clone(),
            client_key_path: corrupt_key.to_string_lossy().into_owned(),
            ..base.clone()
        };
        let error = connect_error(&conn);
        assert!(error.contains("invalid private key data"), "{error}");

        let mismatched_key = write_pem(&dir, "mismatch.key", "PRIVATE KEY", FTPS_TEST_KEY_B64);
        let conn = RemoteConnection {
            client_cert_path: cert_path.clone(),
            client_key_path: mismatched_key.to_string_lossy().into_owned(),
            ..base.clone()
        };
        let error = connect_error(&conn);
        assert!(error.contains("do not match"), "{error}");

        let cert_only = RemoteConnection {
            client_cert_path: cert_path.clone(),
            ..base.clone()
        };
        let error = connect_error(&cert_only);
        assert!(error.contains("both be specified"), "{error}");
        let key_only = RemoteConnection {
            client_key_path: key_path,
            ..base.clone()
        };
        let error = connect_error(&key_only);
        assert!(error.contains("both be specified"), "{error}");
        let passphrase_only = RemoteConnection {
            client_key_passphrase: "orphan-passphrase".to_string(),
            ..base
        };
        let error = connect_error(&passphrase_only);
        assert!(error.contains("requires a client certificate"), "{error}");
        assert!(!error.contains("orphan-passphrase"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_client_cert_auth_decrypts_encrypted_pkcs8_and_legacy_pem_keys() {
        let dir = ftps_temp_dir("client-encrypted");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let cert = write_cert_pem(&dir, "client.pem", FTPS_CLIENT_CERT_B64);
        let enc_pkcs8 = write_pem(
            &dir,
            "enc-pkcs8.key",
            "ENCRYPTED PRIVATE KEY",
            FTPS_CLIENT_ENCRYPTED_PKCS8_B64,
        );
        let cert_path = cert.to_string_lossy().into_owned();
        let enc_pkcs8_path = enc_pkcs8.to_string_lossy().into_owned();
        let ca_path = ca.to_string_lossy().into_owned();

        let no_passphrase = ftps_profile_with_client_auth(
            1,
            ca_path.clone(),
            cert_path.clone(),
            enc_pkcs8_path.clone(),
            "",
        );
        let error = connect_error(&no_passphrase);
        assert!(error.contains("passphrase-protected"), "{error}");
        assert!(!error.contains("client-passphrase"), "{error}");

        let wrong_passphrase = ftps_profile_with_client_auth(
            1,
            ca_path.clone(),
            cert_path.clone(),
            enc_pkcs8_path.clone(),
            "wrong-client-passphrase",
        );
        let error = connect_error(&wrong_passphrase);
        assert!(error.contains("Failed to decrypt"), "{error}");
        assert!(!error.contains("wrong-client-passphrase"), "{error}");

        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            Some(FTPS_CLIENT_CA_B64),
        );
        let conn = ftps_profile_with_client_auth(
            addr.port(),
            ca_path.clone(),
            cert_path.clone(),
            enc_pkcs8_path,
            "client-passphrase",
        );
        let mut session =
            RemoteSession::connect(&conn).expect("encrypted PKCS#8 client key connect");
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        session.quit();
        handle.join().unwrap().unwrap();

        let legacy_path = dir.join("enc-legacy.key");
        fs::write(&legacy_path, FTPS_CLIENT_ENCRYPTED_LEGACY_PEM).unwrap();
        let legacy_path = legacy_path.to_string_lossy().into_owned();
        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            Some(FTPS_CLIENT_CA_B64),
        );
        let conn = ftps_profile_with_client_auth(
            addr.port(),
            ca_path.clone(),
            cert_path.clone(),
            legacy_path.clone(),
            "client-passphrase",
        );
        let mut session =
            RemoteSession::connect(&conn).expect("legacy encrypted PEM client key connect");
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        session.quit();
        handle.join().unwrap().unwrap();

        let legacy_wrong = ftps_profile_with_client_auth(
            1,
            ca_path,
            cert_path,
            legacy_path,
            "wrong-client-passphrase",
        );
        let error = connect_error(&legacy_wrong);
        assert!(error.contains("Failed to decrypt"), "{error}");
        assert!(!error.contains("wrong-client-passphrase"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_client_cert_auth_supports_openssh_keys() {
        let dir = ftps_temp_dir("client-openssh");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let ca_path = ca.to_string_lossy().into_owned();
        let cases = [
            (
                "id_ed25519",
                "ed25519.pem",
                FTPS_OPENSSH_ED25519_CERT_B64,
                FTPS_OPENSSH_ED25519_KEY,
                "",
            ),
            (
                "id_ecdsa",
                "ecdsa.pem",
                FTPS_OPENSSH_ECDSA_CERT_B64,
                FTPS_OPENSSH_ECDSA_KEY,
                "",
            ),
            (
                "id_rsa",
                "rsa.pem",
                FTPS_OPENSSH_RSA_CERT_B64,
                FTPS_OPENSSH_RSA_KEY,
                "",
            ),
            (
                "id_ed25519_encrypted",
                "encrypted.pem",
                FTPS_OPENSSH_ENCRYPTED_ED25519_CERT_B64,
                FTPS_OPENSSH_ENCRYPTED_ED25519_KEY,
                "testpass",
            ),
        ];
        for (key_name, cert_name, cert_b64, key_contents, passphrase) in cases {
            let cert = write_cert_pem(&dir, cert_name, cert_b64);
            let key = dir.join(key_name);
            fs::write(&key, key_contents).unwrap();
            let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
                FTPS_TEST_CERT_B64,
                FTPS_TEST_KEY_B64,
                false,
                false,
                Some(FTPS_OPENSSH_CLIENT_CA_B64),
            );
            let conn = ftps_profile_with_client_auth(
                addr.port(),
                ca_path.clone(),
                cert.to_string_lossy().into_owned(),
                key.to_string_lossy().into_owned(),
                passphrase,
            );
            let mut session = RemoteSession::connect(&conn)
                .unwrap_or_else(|error| panic!("OpenSSH client key {key_name} connect: {error}"));
            assert_eq!(session.list().unwrap()[0].name, "hello.txt");
            assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
            session.quit();
            handle.join().unwrap().unwrap();
        }

        let cert = write_cert_pem(
            &dir,
            "encrypted-implicit.pem",
            FTPS_OPENSSH_ENCRYPTED_ED25519_CERT_B64,
        );
        let key = dir.join("id_ed25519_encrypted");
        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            true,
            Some(FTPS_OPENSSH_CLIENT_CA_B64),
        );
        let conn = RemoteConnection {
            protocol: "ftpsi".to_string(),
            ..ftps_profile_with_client_auth(
                addr.port(),
                ca_path,
                cert.to_string_lossy().into_owned(),
                key.to_string_lossy().into_owned(),
                "testpass",
            )
        };
        let mut session =
            RemoteSession::connect(&conn).expect("implicit FTPS OpenSSH client key connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftpsi);
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        session.quit();
        handle.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_client_cert_auth_reports_openssh_key_errors() {
        let dir = ftps_temp_dir("client-openssh-errors");
        let cert = write_cert_pem(&dir, "ed25519.pem", FTPS_OPENSSH_ED25519_CERT_B64);
        let cert_path = cert.to_string_lossy().into_owned();
        let encrypted = dir.join("encrypted.key");
        fs::write(&encrypted, FTPS_OPENSSH_ENCRYPTED_ED25519_KEY).unwrap();
        let encrypted_path = encrypted.to_string_lossy().into_owned();

        let no_passphrase = ftps_profile_with_client_auth(
            1,
            String::new(),
            cert_path.clone(),
            encrypted_path.clone(),
            "",
        );
        let error = connect_error(&no_passphrase);
        assert!(error.contains("passphrase-protected"), "{error}");
        assert!(!error.contains("testpass"), "{error}");

        let wrong_passphrase = ftps_profile_with_client_auth(
            1,
            String::new(),
            cert_path.clone(),
            encrypted_path.clone(),
            "wrong-openssh-passphrase",
        );
        let error = connect_error(&wrong_passphrase);
        assert!(error.contains("Failed to decrypt"), "{error}");
        assert!(error.contains("wrong passphrase"), "{error}");
        assert!(!error.contains("wrong-openssh-passphrase"), "{error}");
        assert!(!error.contains("testpass"), "{error}");
        assert!(!error.contains("b3BlbnNzaC1rZXktdjEAAAAACmFl"), "{error}");

        let malformed = dir.join("malformed.key");
        fs::write(
            &malformed,
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n",
        )
        .unwrap();
        let malformed_conn = ftps_profile_with_client_auth(
            1,
            String::new(),
            cert_path.clone(),
            malformed.to_string_lossy().into_owned(),
            "",
        );
        let error = connect_error(&malformed_conn);
        assert!(
            error.contains("invalid OpenSSH private key data"),
            "{error}"
        );
        assert!(!error.contains("AAAA"), "{error}");

        let p521 = dir.join("id_ecdsa_p521");
        fs::write(&p521, FTPS_OPENSSH_P521_UNSUPPORTED_KEY).unwrap();
        let p521_conn = ftps_profile_with_client_auth(
            1,
            String::new(),
            cert_path.clone(),
            p521.to_string_lossy().into_owned(),
            "",
        );
        let error = connect_error(&p521_conn);
        assert!(
            error.contains("unsupported OpenSSH private key type"),
            "{error}"
        );
        assert!(error.contains("TLS client authentication"), "{error}");
        assert!(!error.contains("BEGIN OPENSSH PRIVATE KEY"), "{error}");

        let rsa_key = dir.join("id_rsa");
        fs::write(&rsa_key, FTPS_OPENSSH_RSA_KEY).unwrap();
        let mismatched = ftps_profile_with_client_auth(
            1,
            String::new(),
            cert_path,
            rsa_key.to_string_lossy().into_owned(),
            "",
        );
        let error = connect_error(&mismatched);
        assert!(error.contains("do not match"), "{error}");
        assert!(!error.contains("BEGIN OPENSSH PRIVATE KEY"), "{error}");

        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let ed25519_key = dir.join("id_ed25519");
        fs::write(&ed25519_key, FTPS_OPENSSH_ED25519_KEY).unwrap();
        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            Some(FTPS_CLIENT_CA_B64),
        );
        let rejected = ftps_profile_with_client_auth(
            addr.port(),
            ca.to_string_lossy().into_owned(),
            cert.to_string_lossy().into_owned(),
            ed25519_key.to_string_lossy().into_owned(),
            "",
        );
        let error = connect_error(&rejected);
        assert!(error.contains("client certificate"), "{error}");
        assert!(!error.contains("BEGIN OPENSSH PRIVATE KEY"), "{error}");
        let _ = handle.join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_ftp_regression_over_local_mock() {
        let (addr, handle) = spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false);
        let conn = RemoteConnection {
            name: "plain".to_string(),
            host: "127.0.0.1".to_string(),
            port: addr.port(),
            username: "u".to_string(),
            password: "secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            ..RemoteConnection::default()
        };
        let mut session = RemoteSession::connect(&conn).expect("plain FTP connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftp);
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session.store("/plain.txt", b"plain-upload").unwrap();
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"plain-upload");
        assert!(transcript.pasv_requests >= 3, "passive mode must use PASV");
        assert_eq!(transcript.port_requests, 0);
        assert_eq!(transcript.eprt_requests, 0);
    }

    #[test]
    fn ftp_passive_mode_profile_defaults_validation_and_debug() {
        let legacy: RemoteConnection =
            serde_json::from_str(r#"{"name":"old","host":"example.com"}"#).unwrap();
        assert!(
            legacy.passive,
            "missing passive field must default to passive mode"
        );

        let active: RemoteConnection =
            serde_json::from_str(r#"{"name":"act","host":"example.com","passive":false}"#).unwrap();
        assert!(!active.passive);
        let roundtrip = serde_json::to_string(&active).unwrap();
        assert_eq!(
            serde_json::from_str::<RemoteConnection>(&roundtrip).unwrap(),
            active
        );

        assert!(validate_ftp_data_mode(RemoteProtocol::Ftp, true).is_ok());
        assert!(validate_ftp_data_mode(RemoteProtocol::Ftp, false).is_ok());
        assert!(validate_ftp_data_mode(RemoteProtocol::Ftps, false).is_ok());
        assert!(validate_ftp_data_mode(RemoteProtocol::Ftpsi, false).is_ok());
        let error = validate_ftp_data_mode(RemoteProtocol::Sftp, false).unwrap_err();
        assert!(error.contains("Active FTP mode"), "{error}");
        assert!(validate_ftp_data_mode(RemoteProtocol::Sftp, true).is_ok());

        let sftp_active = RemoteConnection {
            protocol: "sftp".to_string(),
            passive: false,
            password: "sftp-secret".to_string(),
            ..RemoteConnection::default()
        };
        let error = match validate_remote_profile(&sftp_active) {
            Ok(_) => panic!("active mode must be rejected for SFTP"),
            Err(error) => error,
        };
        assert!(error.contains("Active FTP mode"), "{error}");
        assert!(!error.contains("sftp-secret"), "{error}");

        let ftp_active = RemoteConnection {
            protocol: "ftp".to_string(),
            passive: false,
            ..RemoteConnection::default()
        };
        assert_eq!(
            validate_remote_profile(&ftp_active).unwrap(),
            RemoteProtocol::Ftp
        );

        let debug_conn = RemoteConnection {
            password: "active-secret".to_string(),
            passive: false,
            ..RemoteConnection::default()
        };
        let debug = format!("{debug_conn:?}");
        assert!(debug.contains("passive: false"), "{debug}");
        assert!(!debug.contains("active-secret"), "{debug}");
    }

    #[test]
    fn active_mode_commands_and_epsv_parser() {
        assert_eq!(
            active_mode_command("127.0.0.1".parse().unwrap(), 2580).unwrap(),
            "PORT 127,0,0,1,10,20"
        );
        assert_eq!(
            active_mode_command("::1".parse().unwrap(), 2580).unwrap(),
            "EPRT |2|::1|2580|"
        );
        assert!(active_mode_command("127.0.0.1".parse().unwrap(), 0).is_err());

        assert_eq!(
            parse_epsv_response("229 Entering Extended Passive Mode (|||6446|)"),
            Some(6446)
        );
        assert_eq!(parse_epsv_response("229 ok (!!!1234!)"), Some(1234));
        assert_eq!(parse_epsv_response("229 (|||0|)"), None);
        assert_eq!(parse_epsv_response("229 no parentheses"), None);
        assert_eq!(parse_epsv_response("229 (|||99999|)"), None);
    }

    #[test]
    fn active_data_accept_times_out_and_rejects_foreign_peer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let started = Instant::now();
        let error = accept_active_data_connection(
            listener,
            Some(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
            "LIST",
            Duration::from_millis(80),
        )
        .unwrap_err();
        assert!(error.contains("LIST"), "{error}");
        assert!(error.contains("timed out"), "{error}");
        assert!(started.elapsed() >= Duration::from_millis(50));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let connector = std::thread::spawn(move || {
            let _ = TcpStream::connect(addr);
        });
        let error = accept_active_data_connection(
            listener,
            Some("192.0.2.1".parse().unwrap()),
            "RETR",
            Duration::from_secs(2),
        )
        .unwrap_err();
        assert!(error.contains("unexpected peer"), "{error}");
        connector.join().unwrap();
    }

    #[test]
    fn active_data_accept_returns_blocking_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let connector = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            // Delay so an accepted non-blocking socket would return WouldBlock
            // before the byte arrives (the Windows inheritance bug).
            std::thread::sleep(Duration::from_millis(80));
            stream.write_all(&[0x5a]).unwrap();
            std::thread::sleep(Duration::from_millis(100));
        });
        let mut accepted = accept_active_data_connection(
            listener,
            Some(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
            "LIST",
            Duration::from_secs(2),
        )
        .unwrap();
        accepted
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut byte = [0u8; 1];
        let read = accepted
            .read(&mut byte)
            .expect("accepted active data stream must be blocking");
        assert_eq!(read, 1);
        assert_eq!(byte[0], 0x5a);
        connector.join().unwrap();
    }

    #[test]
    fn store_write_failure_closes_data_connection_and_preserves_error() {
        let (addr, handle) = spawn_mock_ftp_server_full(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            MockFtpOptions {
                abort_store: true,
                ..MockFtpOptions::default()
            },
        );
        let conn = plain_ftp_connection(addr.port());
        let mut session = RemoteSession::connect(&conn).expect("plain FTP connect");
        let payload = vec![b'x'; 8 * 1024 * 1024];
        let started = Instant::now();
        let error = session.store("/fail.bin", &payload).unwrap_err();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(5),
            "store failure must not wait for the data timeout: {elapsed:?}"
        );
        // Windows may buffer the whole write before the peer's reset is
        // observed, so the failure can surface from the final 426 response
        // instead of the data write itself.
        assert!(
            error.contains("Upload failed")
                || error.contains("Shutdown failed")
                || error.contains("STOR failed"),
            "{error}"
        );
        assert!(error.contains("426"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        // The final response was drained, so the control session stays usable.
        session.delete("/hello.txt").unwrap();
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert!(transcript.verbs.iter().any(|verb| verb == "STOR"));
        assert_eq!(transcript.stored, Vec::<u8>::new());
    }

    #[test]
    fn ftps_client_key_der_is_zeroized_on_explicit_zeroize() {
        use zeroize::Zeroize;

        let pkcs8_pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{FTPS_CLIENT_KEY_B64}\n-----END PRIVATE KEY-----\n"
        );
        let cases = [
            ("pkcs8", pkcs8_pem.as_str()),
            ("openssh", FTPS_OPENSSH_ED25519_KEY),
        ];
        for (label, contents) in cases {
            let mut key =
                super::sftp_key::load_tls_client_key_der(Path::new("client.key"), contents, None)
                    .unwrap_or_else(|error| panic!("load {label} key: {error}"))
                    .expect("private key DER");
            assert!(!key.as_bytes().is_empty(), "{label}");
            assert!(key.as_bytes().iter().any(|&byte| byte != 0), "{label}");
            key.zeroize();
            assert!(
                key.as_bytes().iter().all(|&byte| byte == 0),
                "{label} DER must be zeroized"
            );
        }
    }

    #[test]
    fn plain_ftp_active_mode_runs_all_operations() {
        let (addr, handle) = spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false);
        let conn = RemoteConnection {
            name: "active".to_string(),
            host: "127.0.0.1".to_string(),
            port: addr.port(),
            username: "u".to_string(),
            password: "secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            passive: false,
            ..RemoteConnection::default()
        };
        let mut session = RemoteSession::connect(&conn).expect("active plain FTP connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftp);
        let files = session.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "hello.txt");
        assert_eq!(files[0].size, 5);
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session.store("/active.txt", b"active-upload").unwrap();
        session.delete("/hello.txt").unwrap();
        session.mkdir("/newdir").unwrap();
        session.rmdir("/newdir").unwrap();
        session.cwd("/sub").unwrap();
        assert_eq!(session.pwd(), "/sub");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"active-upload");
        assert!(transcript.port_requests >= 3, "active IPv4 must use PORT");
        assert_eq!(transcript.eprt_requests, 0);
        assert_eq!(transcript.pasv_requests, 0);
        assert_eq!(transcript.epsv_requests, 0);
        for verb in ["LIST", "RETR", "STOR", "DELE", "MKD", "RMD", "CWD"] {
            assert!(
                transcript.verbs.iter().any(|seen| seen == verb),
                "missing {verb} in {:?}",
                transcript.verbs
            );
        }
    }

    #[test]
    fn ftps_explicit_active_mode_protects_data_connection() {
        let dir = ftps_temp_dir("active-explicit");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let (addr, handle) = spawn_mock_ftp_server(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false);
        let mut conn = ftps_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        conn.passive = false;
        let mut session = RemoteSession::connect(&conn).expect("active explicit FTPS connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftps);
        let files = session.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "hello.txt");
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session.store("/active-ftps.txt", b"active-ftps").unwrap();
        session.delete("/hello.txt").unwrap();
        session.mkdir("/newdir").unwrap();
        session.rmdir("/newdir").unwrap();
        session.cwd("/sub").unwrap();
        assert_eq!(session.pwd(), "/sub");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"active-ftps");
        assert!(transcript.port_requests >= 3);
        assert_eq!(transcript.pasv_requests, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn implicit_ftps_active_mode_protects_data_connection() {
        let dir = ftps_temp_dir("active-implicit");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let (addr, handle) =
            spawn_mock_ftp_server_with_mode(FTPS_TEST_CERT_B64, FTPS_TEST_KEY_B64, false, true);
        let mut conn = ftpsi_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        conn.passive = false;
        let mut session = RemoteSession::connect(&conn).expect("active implicit FTPS connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftpsi);
        let files = session.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "hello.txt");
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session
            .store("/active-implicit.txt", b"active-implicit")
            .unwrap();
        session.delete("/hello.txt").unwrap();
        session.mkdir("/newdir").unwrap();
        session.rmdir("/newdir").unwrap();
        session.cwd("/sub").unwrap();
        assert_eq!(session.pwd(), "/sub");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"active-implicit");
        assert!(transcript.port_requests >= 3);
        assert_eq!(transcript.pasv_requests, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_client_cert_auth_works_with_active_mode() {
        let dir = ftps_temp_dir("client-active");
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let cert = write_cert_pem(&dir, "client.pem", FTPS_CLIENT_CERT_B64);
        let key = write_pem(&dir, "client.key", "PRIVATE KEY", FTPS_CLIENT_KEY_B64);
        let (addr, handle) = spawn_mock_ftp_server_with_mode_and_client_ca(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            Some(FTPS_CLIENT_CA_B64),
        );
        let mut conn = ftps_profile_with_client_auth(
            addr.port(),
            ca.to_string_lossy().into_owned(),
            cert.to_string_lossy().into_owned(),
            key.to_string_lossy().into_owned(),
            "",
        );
        conn.passive = false;
        let mut session = RemoteSession::connect(&conn).expect("active FTPS client cert connect");
        assert_eq!(session.protocol(), RemoteProtocol::Ftps);
        assert_eq!(session.list().unwrap()[0].name, "hello.txt");
        assert_eq!(session.retrieve("/hello.txt").unwrap(), b"hello");
        session
            .store("/active-client.txt", b"active-client-cert")
            .unwrap();
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.stored, b"active-client-cert");
        assert!(transcript.port_requests >= 3);
        assert_eq!(transcript.pasv_requests, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_mode_port_rejection_reports_clear_error_without_secret() {
        let (addr, handle) = spawn_mock_ftp_server_full(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            MockFtpOptions {
                reject_active_mode: true,
                ..MockFtpOptions::default()
            },
        );
        let conn = RemoteConnection {
            name: "active-reject".to_string(),
            host: "127.0.0.1".to_string(),
            port: addr.port(),
            username: "u".to_string(),
            password: "secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            passive: false,
            ..RemoteConnection::default()
        };
        let mut session = RemoteSession::connect(&conn).expect("connect succeeds");
        let error = session.list().unwrap_err();
        assert!(error.contains("PORT failed"), "{error}");
        assert!(error.contains("502"), "{error}");
        assert!(!error.contains("secret-password"), "{error}");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.port_requests, 1);
        assert_eq!(transcript.pasv_requests, 0);
    }

    fn plain_ftp_connection(port: u16) -> RemoteConnection {
        RemoteConnection {
            name: "plain".to_string(),
            host: "127.0.0.1".to_string(),
            port,
            username: "u".to_string(),
            password: "secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            ..RemoteConnection::default()
        }
    }

    #[test]
    fn download_options_default_allow_files_over_old_64_mib_limit() {
        let streaming = DownloadOptions::default();
        assert!(streaming.max_bytes.unwrap() > 64 * 1024 * 1024);
        assert_eq!(streaming.chunk_size, 32 * 1024);
        let in_memory = DownloadOptions::in_memory();
        assert_eq!(in_memory.max_bytes, Some(MAX_IN_MEMORY_DOWNLOAD_BYTES));
    }

    #[test]
    fn stream_download_writer_respects_chunk_boundaries_and_limit() {
        struct ChunkedReader {
            data: Vec<u8>,
            pos: usize,
        }
        impl Read for ChunkedReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let remaining = &self.data[self.pos..];
                let len = remaining.len().min(buf.len());
                buf[..len].copy_from_slice(&remaining[..len]);
                self.pos += len;
                Ok(len)
            }
        }

        #[derive(Default)]
        struct RecordingWriter {
            data: Vec<u8>,
            writes: Vec<usize>,
        }
        impl Write for RecordingWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.data.extend_from_slice(buf);
                self.writes.push(buf.len());
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let payload: Vec<u8> = (0..13).collect();
        let options = DownloadOptions {
            max_bytes: Some(13),
            chunk_size: 5,
        };
        let mut reader = ChunkedReader {
            data: payload.clone(),
            pos: 0,
        };
        let mut writer = RecordingWriter::default();
        let total = stream_download_to_writer(&mut reader, &mut writer, options).unwrap();
        assert_eq!(total, 13);
        assert_eq!(writer.data, payload);
        assert_eq!(writer.writes, vec![5, 5, 3]);
        assert!(writer.writes.iter().all(|&len| len <= 5));

        // Crossing the limit rejects the offending chunk before writing it.
        let mut reader = ChunkedReader {
            data: payload,
            pos: 0,
        };
        let mut writer = RecordingWriter::default();
        let error = stream_download_to_writer(
            &mut reader,
            &mut writer,
            DownloadOptions {
                max_bytes: Some(12),
                chunk_size: 5,
            },
        )
        .unwrap_err();
        assert!(error.contains("size limit"), "{error}");
        assert_eq!(writer.data.len(), 10);
        assert_eq!(writer.writes, vec![5, 5]);

        let error = stream_download_to_writer(
            &mut reader,
            &mut writer,
            DownloadOptions {
                max_bytes: None,
                chunk_size: 0,
            },
        )
        .unwrap_err();
        assert!(error.contains("chunk size"), "{error}");
    }

    #[test]
    fn streaming_ftp_download_writes_chunks_and_replaces_target() {
        let payload: Vec<u8> = (0..(128 * 1024 + 17)).map(|i| (i % 251) as u8).collect();
        let (addr, handle) = spawn_mock_ftp_server_with_payload(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            None,
            payload.clone(),
        );
        let conn = plain_ftp_connection(addr.port());
        let mut session = RemoteSession::connect(&conn).expect("plain FTP connect");
        let dir = ftps_temp_dir("stream-download");
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("large.bin");
        fs::write(&target, b"old").unwrap();
        let bytes = session
            .download_to_file(
                "/hello.txt",
                &target,
                DownloadOptions {
                    max_bytes: Some(256 * 1024),
                    chunk_size: 4096,
                },
            )
            .expect("stream download");
        assert_eq!(bytes, payload.len() as u64);
        assert_eq!(fs::read(&target).unwrap(), payload);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&target).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.pasv_requests, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn streaming_ftp_download_works_in_active_mode() {
        let payload: Vec<u8> = (0..(96 * 1024)).map(|i| (i % 239) as u8).collect();
        let (addr, handle) = spawn_mock_ftp_server_with_payload(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            None,
            payload.clone(),
        );
        let mut conn = plain_ftp_connection(addr.port());
        conn.passive = false;
        let mut session = RemoteSession::connect(&conn).expect("active FTP connect");
        let dir = ftps_temp_dir("stream-download-active");
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("active.bin");
        let bytes = session
            .download_to_file(
                "/hello.txt",
                &target,
                DownloadOptions {
                    max_bytes: Some(128 * 1024),
                    chunk_size: 4096,
                },
            )
            .expect("active stream download");
        assert_eq!(bytes, payload.len() as u64);
        assert_eq!(fs::read(&target).unwrap(), payload);
        session.quit();
        let transcript = handle.join().unwrap().unwrap();
        assert_eq!(transcript.port_requests, 1);
        assert_eq!(transcript.pasv_requests, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn streaming_download_limit_failure_removes_temp_file_and_keeps_session() {
        let payload: Vec<u8> = (0..100).map(|i| i as u8).collect();
        let (addr, handle) = spawn_mock_ftp_server_with_payload(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            None,
            payload.clone(),
        );
        let conn = plain_ftp_connection(addr.port());
        let mut session = RemoteSession::connect(&conn).expect("plain FTP connect");
        let dir = ftps_temp_dir("stream-limit");
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("partial.bin");
        fs::write(&target, b"keep").unwrap();
        let error = session
            .download_to_file(
                "/hello.txt",
                &target,
                DownloadOptions {
                    max_bytes: Some(40),
                    chunk_size: 16,
                },
            )
            .unwrap_err();
        assert!(error.contains("size limit"), "{error}");
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        // The failed RETR still drained its final control response.
        assert_eq!(session.retrieve("/hello.txt").unwrap(), payload);
        session.quit();
        let _ = handle.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn streaming_download_refuses_symlink_target_and_preserves_link() {
        let payload = b"downloaded".to_vec();
        let (addr, handle) = spawn_mock_ftp_server_with_payload(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            None,
            payload,
        );
        let conn = plain_ftp_connection(addr.port());
        let mut session = RemoteSession::connect(&conn).expect("plain FTP connect");
        let dir = ftps_temp_dir("stream-symlink");
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.bin");
        let link = dir.join("link.bin");
        fs::write(&target, b"safe").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let error = session
            .download_to_file("/hello.txt", &link, DownloadOptions::default())
            .unwrap_err();
        assert!(error.contains("symlink"), "{error}");
        assert_eq!(fs::read(&target).unwrap(), b"safe");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        session.quit();
        let _ = handle.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ftps_streams_download_to_file_over_tls() {
        let dir = ftps_temp_dir("ftps-stream");
        fs::create_dir_all(&dir).unwrap();
        let ca = write_cert_pem(&dir, "ca.pem", FTPS_TEST_CA_B64);
        let payload: Vec<u8> = (0..70_000).map(|i| (i % 241) as u8).collect();
        let (addr, handle) = spawn_mock_ftp_server_with_payload(
            FTPS_TEST_CERT_B64,
            FTPS_TEST_KEY_B64,
            false,
            false,
            None,
            payload.clone(),
        );
        let conn = ftps_profile(addr.port(), ca.to_string_lossy().into_owned(), false);
        let mut session = RemoteSession::connect(&conn).expect("FTPS connect with custom CA");
        let target = dir.join("downloaded.bin");
        let bytes = session
            .download_to_file(
                "/hello.txt",
                &target,
                DownloadOptions {
                    max_bytes: Some(128 * 1024),
                    chunk_size: 8192,
                },
            )
            .expect("FTPS stream download");
        assert_eq!(bytes, payload.len() as u64);
        assert_eq!(fs::read(&target).unwrap(), payload);
        session.quit();
        let _ = handle.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remote_cache_directory_and_paths_are_private_and_safe() {
        let config_dir = ftps_temp_dir("cache");
        fs::create_dir_all(&config_dir).unwrap();
        let cache = ensure_remote_cache_dir(&config_dir).expect("create cache dir");
        assert_eq!(cache, config_dir.join("remote-cache"));
        let metadata = fs::symlink_metadata(&cache).unwrap();
        assert!(metadata.is_dir());
        assert!(!metadata.file_type().is_symlink());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(metadata.permissions().mode() & 0o777, 0o700);
        }
        let path = remote_cache_file_path(&cache, "notes.txt").expect("safe name");
        assert_eq!(path.parent(), Some(cache.as_path()));
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("notes.txt")
        );
        for bad in ["../escape", "a/b", "a\\b", ".", "..", "", "nul\0byte"] {
            assert!(remote_cache_file_path(&cache, bad).is_err(), "{bad:?}");
        }
        let _ = fs::remove_dir_all(&config_dir);

        #[cfg(unix)]
        {
            let config_dir = ftps_temp_dir("cache-symlink");
            let target = ftps_temp_dir("cache-target");
            fs::create_dir_all(&config_dir).unwrap();
            fs::create_dir_all(&target).unwrap();
            std::os::unix::fs::symlink(&target, config_dir.join("remote-cache")).unwrap();
            let error = ensure_remote_cache_dir(&config_dir).unwrap_err();
            assert!(
                error.contains("Invalid remote download directory"),
                "{error}"
            );
            let _ = fs::remove_dir_all(&config_dir);
            let _ = fs::remove_dir_all(&target);
        }
    }
}
