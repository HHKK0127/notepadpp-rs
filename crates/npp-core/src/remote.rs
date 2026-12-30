//! Remote file access: FTP/SFTP connection management.
//!
//! Supports connecting to FTP servers and SFTP (SSH) servers, listing
//! directories, and uploading/downloading/deleting files. SFTP uses
//! password, private key (OpenSSH, PEM, or PKCS#8, optionally
//! passphrase-protected), or ssh-agent authentication and verifies the server
//! host key against `~/.ssh/known_hosts` before authenticating. Strict connect
//! rejects unknown host keys; interactive connect returns a challenge so the
//! caller can show the fingerprint and trust it (TOFU) only on explicit user
//! confirmation.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::config::Config;

mod sftp;
mod sftp_key;
pub use sftp::{HostKeyChallenge, HostKeyInfo, SftpConnectOutcome, SftpSession};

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
    /// SFTP over SSH (password, private key or ssh-agent authentication).
    Sftp,
}

impl RemoteProtocol {
    /// Parse a connection profile's protocol string. Empty values default to
    /// FTP for compatibility with older profiles.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "ftp" => Ok(Self::Ftp),
            "sftp" => Ok(Self::Sftp),
            other => Err(format!("Unsupported protocol: {other}")),
        }
    }

    /// Canonical lowercase protocol name stored in connection profiles.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ftp => "ftp",
            Self::Sftp => "sftp",
        }
    }

    /// Display label shown in the protocol picker.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ftp => "FTP",
            Self::Sftp => "SFTP",
        }
    }

    /// Default TCP port for the protocol.
    pub fn default_port(self) -> u16 {
        match self {
            Self::Ftp => 21,
            Self::Sftp => 22,
        }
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
    /// Protocol: "ftp" or "sftp".
    pub protocol: String,
    /// Optional local private key file path (OpenSSH, PEM, or PKCS#8) for
    /// SFTP public key authentication. Takes precedence over `use_ssh_agent`;
    /// when both are empty/false, password authentication is selected.
    pub key_path: String,
    /// Passphrase for an encrypted `key_path` key file (stored in plain text
    /// like `password`). Empty means no passphrase. Ignored for FTP (rejected
    /// on connect/save).
    #[serde(default)]
    pub key_passphrase: String,
    /// Use the local SSH agent for SFTP public key authentication when
    /// `key_path` is empty. Ignored for FTP (rejected on connect/save).
    #[serde(default)]
    pub use_ssh_agent: bool,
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

/// An active FTP connection.
pub struct FtpSession {
    /// Buffered control connection. A single reader is kept for the session so
    /// that bytes read ahead are not lost between responses.
    reader: BufReader<TcpStream>,
    /// Whether logged in.
    authenticated: bool,
    /// Current remote directory.
    pub pwd: String,
    /// The address we connected to (for PASV 0.0.0.0 fallback).
    control_addr: Option<SocketAddr>,
}

impl FtpSession {
    /// Connect and log in to the server.
    pub fn connect(conn: &RemoteConnection) -> Result<Self, String> {
        let addr = format!("{}:{}", conn.host, conn.port);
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
        let mut session = FtpSession {
            reader: BufReader::new(stream),
            authenticated: false,
            pwd: "/".to_string(),
            control_addr: Some(control_addr),
        };
        // Read the banner.
        let banner = session.read_response()?;
        if !banner.starts_with("220") {
            return Err(format!("Unexpected banner: {banner}"));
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
        let data = TcpStream::connect_timeout(
            &data_addr
                .parse()
                .map_err(|e| format!("Bad addr {data_addr}: {e}"))?,
            Duration::from_secs(15),
        )
        .map_err(|e| {
            // Data connection failed — read the final response to keep the
            // control session in sync before propagating the error.
            let _ = self.read_final_transfer_response("LIST");
            format!("Data connection failed: {e}")
        })?;
        let _ = data.set_read_timeout(Some(Duration::from_secs(30)));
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
        let data = TcpStream::connect_timeout(
            &data_addr
                .parse()
                .map_err(|e| format!("Bad addr {data_addr}: {e}"))?,
            Duration::from_secs(15),
        )
        .map_err(|e| {
            let _ = self.read_final_transfer_response("RETR");
            format!("Data connection failed: {e}")
        })?;
        let _ = data.set_read_timeout(Some(Duration::from_secs(30)));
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
        let mut data_conn = TcpStream::connect_timeout(
            &data_addr
                .parse()
                .map_err(|e| format!("Bad addr {data_addr}: {e}"))?,
            Duration::from_secs(15),
        )
        .map_err(|e| {
            let _ = self.read_final_transfer_response("STOR");
            format!("Data connection failed: {e}")
        })?;
        let _ = data_conn.set_write_timeout(Some(Duration::from_secs(30)));
        let write_ok = data_conn
            .write_all(data)
            .map_err(|e| format!("Upload failed: {e}"))
            .is_ok();
        if write_ok {
            let _ = data_conn
                .shutdown(std::net::Shutdown::Write)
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
    }

    // ---- internal helpers ----

    fn send_command(&mut self, cmd: &str) -> Result<(), String> {
        if cmd.contains('\r') || cmd.contains('\n') {
            return Err("Invalid FTP command: contains CR or LF character".to_string());
        }
        let line = format!("{}\r\n", cmd);
        self.reader
            .get_mut()
            .write_all(line.as_bytes())
            .map_err(|e| format!("Send failed: {e}"))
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
/// port (FTP 21 / SFTP 22); non-empty text must be `1..=65535`.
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

/// Port field text after switching the quick-connect protocol.
///
/// Empty fields and the previous protocol's default port follow the new
/// protocol default (FTP 21 / SFTP 22); a custom port is kept.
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
/// (port 21/22, remote directory `/`). Non-empty fields are validated and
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
    if protocol == RemoteProtocol::Ftp {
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
    Ok(protocol)
}

impl RemoteSession {
    /// Connect using the profile's protocol ("ftp" or "sftp").
    ///
    /// Key file paths are validated on every connection path; FTP profiles
    /// with a key path, key passphrase or ssh-agent authentication are rejected
    /// before any network I/O. SFTP host keys use strict verification: unknown
    /// keys are rejected and never learned automatically.
    pub fn connect(conn: &RemoteConnection) -> Result<Self, String> {
        match validate_remote_profile(conn)? {
            RemoteProtocol::Ftp => FtpSession::connect(conn).map(Self::Ftp),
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
            RemoteProtocol::Ftp => FtpSession::connect(conn)
                .map(|session| RemoteConnectOutcome::Connected(Self::Ftp(session))),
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
            Self::Ftp(_) => RemoteProtocol::Ftp,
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
            reader: BufReader::new(stream),
            authenticated: false,
            pwd: "/".to_string(),
            control_addr: None,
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
}
