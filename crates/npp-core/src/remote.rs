//! Remote file access: FTP/FTPS/SFTP connection management.
//!
//! Supports connecting to FTP servers (plain, explicit FTPS, and implicit FTPS
//! with TLS on the control and data connections) and SFTP (SSH) servers,
//! listing directories, and uploading/downloading/deleting files. SFTP uses
//! password, private key (OpenSSH, PEM, or PKCS#8, optionally
//! passphrase-protected), OpenSSH user certificate (sibling `-cert.pub` or
//! explicit certificate path), or ssh-agent authentication (including
//! certificate identities) and verifies the server host key against
//! `~/.ssh/known_hosts` before authenticating. Host certificates are trusted
//! only through matching `@cert-authority` entries. Strict connect rejects
//! unknown host keys; interactive connect returns a challenge so the caller
//! can show the fingerprint and trust it (TOFU) only on explicit user
//! confirmation. FTPS verifies the server certificate and host name by default
//! (optional custom CA file or explicit verification override in the
//! connection profile).

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::config::Config;

mod sftp;
mod sftp_key;
mod tls;
pub use sftp::{HostKeyChallenge, HostKeyInfo, SftpConnectOutcome, SftpSession};
use tls::FtpStream;
use tls::FtpTlsContext;

/// Maximum length of one FTP control response line.
const MAX_FTP_LINE: usize = 8 * 1024;
/// Maximum continuation lines in one multiline FTP response.
const MAX_FTP_RESPONSE_LINES: usize = 100;
/// Maximum entries accepted from one LIST response.
const MAX_LIST_LINES: usize = 100_000;
/// Maximum downloaded file size (64 MiB).
const MAX_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

/// Supported remote file transfer protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RemoteProtocol {
    /// Plain FTP (not FTPS).
    #[default]
    Ftp,
    /// Explicit FTPS (AUTH TLS on the control connection, PROT P for data).
    Ftps,
    /// Implicit FTPS (TLS handshake immediately after TCP connect, default
    /// port 990, TLS data connections; AUTH TLS is not used).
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

/// A saved remote connection profile.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConnection {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Password (stored in plain text — for local-only use; consider keyring).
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
    /// like `password`). Empty means no passphrase. Ignored for FTP (rejected
    /// on connect/save).
    #[serde(default)]
    pub key_passphrase: String,
    /// Use the local SSH agent for SFTP public key authentication when
    /// `key_path` is empty. Ignored for FTP/FTPS (rejected on connect/save).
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
}

impl RemoteConnection {
    /// Resolve the profile's protocol, rejecting unknown values.
    pub fn protocol_kind(&self) -> Result<RemoteProtocol, String> {
        RemoteProtocol::parse(&self.protocol)
    }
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

/// Saved connection profiles file.
fn connections_path() -> PathBuf {
    Config::config_dir().join("remote-connections.json")
}

/// Load saved connections. Malformed individual entries are skipped so one
/// hand-edited profile cannot discard every other saved connection.
pub fn load_connections() -> Vec<RemoteConnection> {
    let path = connections_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(values) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else {
        return Vec::new();
    };
    values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect()
}

/// Save connections.
pub fn save_connections(connections: &[RemoteConnection]) -> io::Result<()> {
    let path = connections_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(connections)?;
    crate::atomic::atomic_write_private_str(path.as_path(), &text)?;
    Ok(())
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
    /// The address we connected to (for PASV 0.0.0.0 fallback).
    control_addr: Option<SocketAddr>,
    /// Negotiated protocol (`Ftp`, `Ftps` or `Ftpsi`).
    protocol: RemoteProtocol,
    /// TLS context for the control and data connections (FTPS only).
    tls: Option<FtpTlsContext>,
}

impl FtpSession {
    /// Connect and log in to the server. For explicit FTPS, upgrades the
    /// control connection with AUTH TLS and negotiates PBSZ 0 / PROT P. For
    /// implicit FTPS, performs the TLS handshake immediately after TCP connect
    /// (the server assumes PBSZ 0 / PROT P) and does not send AUTH TLS. Both
    /// FTPS modes apply TLS to every data connection.
    pub fn connect(conn: &RemoteConnection) -> Result<Self, String> {
        let protocol = conn.protocol_kind()?;
        let tls_context = if protocol.uses_tls() {
            Some(tls::build_context(
                &conn.host,
                &conn.ca_cert_path,
                conn.accept_invalid_certs,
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
        let stream = TcpStream::connect_timeout(&target, Duration::from_secs(15))
            .map_err(|e| format!("Connection timed out: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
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
            protocol,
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
    /// AUTH TLS, TLS handshake, PBSZ 0 and PROT P (protected data channel).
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
        self.send_command("PBSZ 0")?;
        let pbsz = self.read_response()?;
        if !pbsz.starts_with('2') {
            return Err(format!("PBSZ failed: {pbsz}"));
        }
        self.send_command("PROT P")?;
        let prot = self.read_response()?;
        if !prot.starts_with("200") {
            return Err(format!("PROT P failed: {prot}"));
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
        let data_addr = self.get_data_address()?;
        self.send_command("LIST")?;
        // Preliminary response (150/125) arrives before the data stream.
        let preliminary = self.read_response()?;
        if !preliminary.starts_with('1') {
            return Err(format!("LIST failed: {preliminary}"));
        }
        let data = self.open_data_stream(&data_addr, "LIST").inspect_err(|_| {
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

    /// Download a remote file into a local buffer.
    pub fn retrieve(&mut self, remote_path: &str) -> Result<Vec<u8>, String> {
        self.require_authenticated()?;
        Self::validate_name(remote_path)?;
        let data_addr = self.get_data_address()?;
        self.send_command(&format!("RETR {}", remote_path))?;
        let preliminary = self.read_response()?;
        if !preliminary.starts_with('1') {
            return Err(format!("RETR failed: {preliminary}"));
        }
        let data = self.open_data_stream(&data_addr, "RETR").inspect_err(|_| {
            let _ = self.read_final_transfer_response("RETR");
        })?;
        let mut buf = Vec::new();
        let reader = BufReader::new(data);
        let mut limited = reader.take(MAX_DOWNLOAD_BYTES + 1);
        let read_res = limited
            .read_to_end(&mut buf)
            .map_err(|e| format!("Download failed: {e}"));
        let read_ok = read_res.is_ok();
        let too_large = buf.len() as u64 > MAX_DOWNLOAD_BYTES;
        // Always drain the final control response so the session stays in
        // sync, even when the data transfer itself failed partway.
        let transfer_ok = self.read_final_transfer_response("RETR").is_ok();
        if too_large {
            Err("Download exceeds size limit".to_string())
        } else if read_ok && transfer_ok {
            Ok(buf)
        } else if !read_ok {
            Err("Download failed".to_string())
        } else {
            Err("RETR final response not OK".to_string())
        }
    }

    /// Upload a local buffer to a remote file.
    pub fn store(&mut self, remote_path: &str, data: &[u8]) -> Result<(), String> {
        self.require_authenticated()?;
        Self::validate_name(remote_path)?;
        let data_addr = self.get_data_address()?;
        self.send_command(&format!("STOR {}", remote_path))?;
        let preliminary = self.read_response()?;
        if !preliminary.starts_with('1') {
            return Err(format!("STOR failed: {preliminary}"));
        }
        let mut data_conn = self.open_data_stream(&data_addr, "STOR").inspect_err(|_| {
            let _ = self.read_final_transfer_response("STOR");
        })?;
        let write_ok = data_conn
            .write_all(data)
            .map_err(|e| format!("Upload failed: {e}"))
            .is_ok();
        if write_ok {
            let _ = data_conn
                .shutdown_write()
                .map_err(|e| format!("Shutdown failed: {e}"));
        }
        // Always drain the final control response so the session stays in
        // sync, even when the data transfer itself failed partway.
        let transfer_ok = self.read_final_transfer_response("STOR").is_ok();
        if write_ok && transfer_ok {
            Ok(())
        } else if !write_ok {
            Err("Upload failed".to_string())
        } else {
            Err("STOR final response not OK".to_string())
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

    /// Open a data connection (plain for FTP, TLS-wrapped for FTPS PROT P) and
    /// apply the standard 30 second read/write timeouts.
    fn open_data_stream(&self, data_addr: &str, label: &str) -> Result<FtpStream, String> {
        let target = data_addr
            .parse()
            .map_err(|e| format!("Bad addr {data_addr}: {e}"))?;
        let stream = TcpStream::connect_timeout(&target, Duration::from_secs(15))
            .map_err(|e| format!("Data connection failed: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
        match self.tls.as_ref() {
            Some(context) => tls::wrap_tls(stream, context, &format!("{label} data TLS handshake")),
            None => Ok(FtpStream::plain(stream)),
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
            .map_err(|e| format!("Read failed: {e}"))?;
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

    fn get_data_address(&mut self) -> Result<String, String> {
        self.send_command("PASV")?;
        let resp = self.read_response()?;
        if let Some(addr) = parse_pasv_response(&resp, self.control_addr.as_ref()) {
            return Ok(addr);
        }
        Err(format!("PASV parse failed: {resp}"))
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
    if value.chars().any(|ch| ch == '\0' || ch.is_control()) {
        return Err("Invalid CA certificate path: contains a forbidden character".to_string());
    }
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 4096 {
        return Err("Invalid CA certificate path: path too long".to_string());
    }
    if trimmed.ends_with('/') || trimmed.ends_with('\\') {
        return Err("Invalid CA certificate path: must name a file, not a directory".to_string());
    }
    Ok(trimmed.to_string())
}

/// Expand a leading `~` in a local CA certificate path.
pub(crate) fn expand_home_path(path: &str) -> Result<PathBuf, String> {
    if path == "~" {
        return home_directory_path().ok_or_else(|| {
            "Cannot expand '~' in CA certificate path: home directory is not available".to_string()
        });
    }
    #[cfg(windows)]
    let rest = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"));
    #[cfg(not(windows))]
    let rest = path.strip_prefix("~/");
    if let Some(rest) = rest {
        let home = home_directory_path().ok_or_else(|| {
            "Cannot expand '~' in CA certificate path: home directory is not available".to_string()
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

    /// Download a remote file into memory.
    pub fn retrieve(&mut self, remote_path: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::Ftp(session) => session.retrieve(remote_path),
            Self::Sftp(session) => session.retrieve(remote_path),
        }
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
            protocol: RemoteProtocol::Ftp,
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
    }

    #[test]
    fn ftps_profile_serde_defaults_roundtrip_and_debug_masks_secrets() {
        let legacy: RemoteConnection =
            serde_json::from_str(r#"{"name":"old","host":"example.com"}"#).unwrap();
        assert_eq!(legacy.protocol_kind().unwrap(), RemoteProtocol::Ftp);
        assert_eq!(legacy.port, 21);
        assert_eq!(legacy.ca_cert_path, "");
        assert!(!legacy.accept_invalid_certs);

        let malicious: RemoteConnection = serde_json::from_str(
            r#"{"name":"ftps","host":"example.com","port":21,"username":"u","password":"p","remote_dir":"/","protocol":"ftps","ca_cert_path":"/etc/ssl/private-ca.pem","accept_invalid_certs":true}"#,
        )
        .unwrap();
        assert_eq!(malicious.protocol_kind().unwrap(), RemoteProtocol::Ftps);
        assert_eq!(malicious.ca_cert_path, "/etc/ssl/private-ca.pem");
        assert!(malicious.accept_invalid_certs);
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
                ..malicious
            }
        );
        assert!(!debug.contains("ftps-secret-password"), "{debug}");
        assert!(!debug.contains("ftps-key-secret"), "{debug}");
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
            ..base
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
    fn mock_tls_server_config(cert_b64: &str, key_b64: &str) -> rustls::ServerConfig {
        let cert_der = STANDARD.decode(cert_b64).unwrap();
        let key_der = STANDARD.decode(key_b64).unwrap();
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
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
        if tls.conn.is_handshaking() {
            tls.conn
                .complete_io(&mut tls.sock)
                .map_err(|e| e.to_string())?;
        }
        Ok(tls)
    }

    /// Spawn a local mock FTP server that supports explicit TLS (AUTH TLS,
    /// PBSZ 0, PROT P) and protected data connections. Returns the address and
    /// a handle yielding the last STOR payload.
    fn spawn_mock_ftp_server(
        cert_b64: &'static str,
        key_b64: &'static str,
        reject_auth_tls: bool,
    ) -> (SocketAddr, std::thread::JoinHandle<Result<Vec<u8>, String>>) {
        spawn_mock_ftp_server_with_mode(cert_b64, key_b64, reject_auth_tls, false)
    }

    /// Like [`spawn_mock_ftp_server`], but when `implicit_tls` is true the
    /// server performs the TLS handshake immediately on accept, sends the
    /// banner over TLS, protects data connections without AUTH/TLS/PBSZ/PROT
    /// and rejects those explicit handshake commands.
    fn spawn_mock_ftp_server_with_mode(
        cert_b64: &'static str,
        key_b64: &'static str,
        reject_auth_tls: bool,
        implicit_tls: bool,
    ) -> (SocketAddr, std::thread::JoinHandle<Result<Vec<u8>, String>>) {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || -> Result<Vec<u8>, String> {
            let (tcp, _) = listener.accept().map_err(|e| e.to_string())?;
            tcp.set_read_timeout(Some(Duration::from_secs(5))).ok();
            tcp.set_write_timeout(Some(Duration::from_secs(5))).ok();
            let data_listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
            let config = std::sync::Arc::new(mock_tls_server_config(cert_b64, key_b64));
            let mut tls_config: Option<std::sync::Arc<rustls::ServerConfig>> = None;
            let mut protected = false;
            let mut stored = Vec::new();
            let mut ctl = if implicit_tls {
                let tls = accept_mock_tls(tcp, config.clone())?;
                tls_config = Some(config.clone());
                protected = true;
                Some(MockControl::Tls(Box::new(tls)))
            } else {
                Some(MockControl::Plain(tcp))
            };
            ctl.as_mut().unwrap().write_line("220 mock ready");
            while let Some(line) = ctl.as_mut().unwrap().read_line() {
                let upper = line.to_ascii_uppercase();
                let verb = upper.split_whitespace().next().unwrap_or("");
                if implicit_tls && matches!(verb, "AUTH" | "PBSZ" | "PROT" | "FEAT") {
                    return Err(format!("unexpected explicit TLS command: {line}"));
                }
                match verb {
                    "AUTH" if upper == "AUTH TLS" => {
                        if reject_auth_tls {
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
                        ctl = Some(MockControl::Tls(Box::new(tls)));
                    }
                    "PBSZ" => ctl.as_mut().unwrap().write_line("200 PBSZ ok"),
                    "PROT" => {
                        if upper == "PROT P" {
                            protected = true;
                            ctl.as_mut().unwrap().write_line("200 PROT P ok");
                        } else {
                            ctl.as_mut().unwrap().write_line("534 PROT rejected");
                        }
                    }
                    "USER" => ctl.as_mut().unwrap().write_line("331 Password required"),
                    "PASS" => ctl.as_mut().unwrap().write_line("230 Logged in"),
                    "TYPE" => ctl.as_mut().unwrap().write_line("200 Type set"),
                    "CWD" => ctl.as_mut().unwrap().write_line("250 CWD ok"),
                    "PWD" => ctl.as_mut().unwrap().write_line("257 \"/sub\""),
                    "MKD" => ctl.as_mut().unwrap().write_line("257 \"/newdir\" created"),
                    "RMD" | "DELE" => ctl.as_mut().unwrap().write_line("250 OK"),
                    "PASV" => {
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
                    "LIST" | "RETR" | "STOR" => {
                        ctl.as_mut()
                            .unwrap()
                            .write_line("150 Opening data connection");
                        let (data_tcp, _) = data_listener.accept().map_err(|e| e.to_string())?;
                        data_tcp.set_read_timeout(Some(Duration::from_secs(5))).ok();
                        data_tcp
                            .set_write_timeout(Some(Duration::from_secs(5)))
                            .ok();
                        let mut data = if protected {
                            let Some(config) = tls_config.clone() else {
                                return Err("TLS config missing".to_string());
                            };
                            MockControl::Tls(Box::new(accept_mock_tls(data_tcp, config)?))
                        } else {
                            MockControl::Plain(data_tcp)
                        };
                        match verb {
                            "LIST" => {
                                data.write_line("-rw-r--r-- 1 user group 5 Jan 1 00:00 hello.txt");
                                data.close_data();
                                ctl.as_mut().unwrap().write_line("226 Transfer complete");
                            }
                            "RETR" => {
                                data.write_all(b"hello").map_err(|e| e.to_string())?;
                                data.flush().map_err(|e| e.to_string())?;
                                data.close_data();
                                ctl.as_mut().unwrap().write_line("226 Transfer complete");
                            }
                            "STOR" => {
                                let mut payload = Vec::new();
                                data.read_to_end(&mut payload).map_err(|e| e.to_string())?;
                                stored = payload;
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
            Ok(stored)
        });
        (addr, handle)
    }

    fn write_cert_pem(dir: &std::path::Path, name: &str, b64: &str) -> PathBuf {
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
                "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
                body.join("\n")
            ),
        )
        .unwrap();
        path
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
        let stored = handle.join().unwrap().unwrap();
        assert_eq!(stored, b"uploaded");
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
        let stored = handle.join().unwrap().unwrap();
        assert_eq!(stored, b"uploaded");
        let _ = fs::remove_dir_all(&dir);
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
        assert_eq!(handle.join().unwrap().unwrap(), b"plain-upload");
    }
}
