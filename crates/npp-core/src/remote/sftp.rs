//! SFTP session over SSH (password authentication).
//!
//! The UI calls these methods synchronously, so the session owns a
//! single-threaded Tokio runtime and drives each asynchronous request with
//! `Runtime::block_on` under a fixed timeout. This matches the synchronous
//! FTP session but keeps per-operation network waits bounded.
//!
//! Host key verification uses `~/.ssh/known_hosts` via `russh` (including
//! hashed hostnames when the `hash-sha1` feature is enabled). Unknown host
//! keys are rejected instead of being silently trusted; the user must add
//! the host key to `known_hosts` before the first connection.

use std::borrow::Cow;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use russh::client::{Config as SshConfig, Handle, Handler};
use russh::keys::{Algorithm, HashAlg, PublicKey, PublicKeyOrCertificate, check_known_hosts_path};
use russh_sftp::client::RawSftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::runtime::Runtime;

use super::{
    MAX_DOWNLOAD_BYTES, MAX_LIST_LINES, RemoteConnection, RemoteFile, join_remote_path,
    validate_remote_name, validate_remote_path,
};

/// Network timeout for the TCP + SSH handshake.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Network timeout for SSH password authentication.
const AUTH_TIMEOUT: Duration = Duration::from_secs(30);
/// Upper bound for the complete SFTP connection setup.
const CONNECT_TOTAL_TIMEOUT: Duration = Duration::from_secs(60);
/// Timeout for SFTP channel setup and every SFTP request.
const OPERATION_TIMEOUT: Duration = Duration::from_secs(30);
/// Best-effort timeout while closing an SFTP session.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// Short grace period allowing queued close/disconnect packets to flush.
const CLOSE_GRACE_PERIOD: Duration = Duration::from_millis(200);
/// SFTP read/write chunk size.
const IO_CHUNK: u32 = 32 * 1024;

static NEXT_UPLOAD_TEMP: AtomicU64 = AtomicU64::new(0);

/// An active SFTP session over SSH.
pub struct SftpSession {
    // Keep `sftp` and `ssh` ahead of `runtime` so the channel and SSH handle
    // are dropped before the runtime that drives their background tasks.
    sftp: RawSftpSession,
    ssh: Handle<KnownHostsHandler>,
    runtime: Runtime,
    /// Current remote directory (absolute POSIX path).
    pub pwd: String,
}

impl SftpSession {
    /// Connect, verify the server host key, authenticate with a password, and
    /// start the SFTP subsystem.
    pub fn connect(conn: &RemoteConnection) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("Failed to start SFTP runtime: {e}"))?;
        let known_hosts = known_hosts_path()?;
        let handler = KnownHostsHandler {
            host: conn.host.clone(),
            port: conn.port,
            known_hosts_path: known_hosts,
        };
        let mut ssh_config = SshConfig::default();
        // Do not advertise legacy ssh-rsa (SHA-1) host key signatures.
        ssh_config.preferred.key = Cow::Owned(
            ssh_config
                .preferred
                .key
                .iter()
                .filter(|algorithm| !matches!(algorithm, Algorithm::Rsa { hash: None }))
                .cloned()
                .collect(),
        );
        let config = Arc::new(ssh_config);
        let host = conn.host.clone();
        let port = conn.port;
        let username = conn.username.clone();
        let password = conn.password.clone();
        let remote_dir = conn.remote_dir.clone();

        let (ssh, sftp, pwd) = runtime.block_on(async move {
            tokio::time::timeout(CONNECT_TOTAL_TIMEOUT, async move {
                let connect = russh::client::connect(config, (host.as_str(), port), handler);
                let mut ssh = tokio::time::timeout(CONNECT_TIMEOUT, connect)
                    .await
                    .map_err(|_| "Connection timed out".to_string())?
                    .map_err(|e| e.to_string())?;

                let auth = ssh.authenticate_password(username, password);
                let auth = tokio::time::timeout(AUTH_TIMEOUT, auth)
                    .await
                    .map_err(|_| "Authentication timed out".to_string())?
                    .map_err(|e| format!("Authentication failed: {e}"))?;
                if !auth.success() {
                    return Err("Login failed: password authentication rejected".to_string());
                }

                let channel = tokio::time::timeout(OPERATION_TIMEOUT, ssh.channel_open_session())
                    .await
                    .map_err(|_| "Failed to open SSH session channel: timed out".to_string())?
                    .map_err(|e| format!("Failed to open SSH session channel: {e}"))?;
                tokio::time::timeout(OPERATION_TIMEOUT, channel.request_subsystem(true, "sftp"))
                    .await
                    .map_err(|_| "Failed to start SFTP subsystem: timed out".to_string())?
                    .map_err(|e| format!("Failed to start SFTP subsystem: {e}"))?;
                let sftp = RawSftpSession::new(channel.into_stream());
                sftp.set_timeout(OPERATION_TIMEOUT.as_secs());
                tokio::time::timeout(OPERATION_TIMEOUT, sftp.init())
                    .await
                    .map_err(|_| "Failed to start SFTP subsystem: timed out".to_string())?
                    .map_err(|e| format!("Failed to start SFTP subsystem: {e}"))?;

                let mut pwd = match tokio::time::timeout(
                    OPERATION_TIMEOUT,
                    sftp_realpath(&sftp, "."),
                )
                .await
                {
                    Ok(Ok(path)) if path.starts_with('/') => path,
                    _ => "/".to_string(),
                };
                if !remote_dir.is_empty() && remote_dir != "/" {
                    let target = if remote_dir.starts_with('/') {
                        remote_dir
                    } else {
                        join_remote_path(&pwd, &remote_dir)
                    };
                    if validate_remote_path(&target).is_ok()
                        && let Ok(Ok(path)) =
                            tokio::time::timeout(OPERATION_TIMEOUT, sftp_realpath(&sftp, &target))
                                .await
                        && path.starts_with('/')
                    {
                        pwd = path;
                    }
                }
                Ok::<_, String>((ssh, sftp, pwd))
            })
            .await
            .map_err(|_| "SFTP connection setup timed out".to_string())?
        })?;

        Ok(Self {
            sftp,
            ssh,
            runtime,
            pwd,
        })
    }

    /// Change the current remote directory.
    pub fn cwd(&mut self, dir: &str) -> Result<(), String> {
        let target = self.resolve_path(dir)?;
        let pwd = self.run(async {
            sftp_realpath(&self.sftp, &target)
                .await
                .map_err(|e| format!("CWD failed: {e}"))
        })?;
        if !pwd.starts_with('/') {
            return Err("CWD failed: server returned a relative path".to_string());
        }
        self.pwd = pwd;
        Ok(())
    }

    /// List the current directory, stopping as soon as the entry limit is
    /// reached instead of buffering an unbounded server response.
    pub fn list(&mut self) -> Result<Vec<RemoteFile>, String> {
        let pwd = self.pwd.clone();
        self.run(async {
            let handle = self
                .sftp
                .opendir(pwd)
                .await
                .map_err(|e| format!("List failed: {e}"))?
                .handle;
            let mut files = Vec::new();
            loop {
                match self.sftp.readdir(handle.clone()).await {
                    Ok(name) => {
                        for entry in name.files {
                            if validate_remote_name(&entry.filename).is_err() {
                                continue;
                            }
                            if files.len() >= MAX_LIST_LINES {
                                let _ = self.sftp.close(handle.clone()).await;
                                return Err("SFTP directory listing too large".to_string());
                            }
                            files.push(remote_file_from_attrs(entry.filename, &entry.attrs));
                        }
                    }
                    Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => {
                        break;
                    }
                    Err(error) => {
                        let _ = self.sftp.close(handle.clone()).await;
                        return Err(format!("List failed: {error}"));
                    }
                }
            }
            self.sftp
                .close(handle)
                .await
                .map_err(|e| format!("List failed: {e}"))?;
            Ok(files)
        })
    }

    /// Download a remote file into a local buffer.
    pub fn retrieve(&mut self, remote_path: &str) -> Result<Vec<u8>, String> {
        let path = self.resolve_path(remote_path)?;
        self.run(async {
            let handle = self
                .sftp
                .open(path, OpenFlags::READ, FileAttributes::empty())
                .await
                .map_err(|e| format!("Open failed: {e}"))?
                .handle;
            if let Ok(attrs) = self.sftp.fstat(handle.clone()).await
                && attrs.attrs.len() > MAX_DOWNLOAD_BYTES
            {
                let _ = self.sftp.close(handle.clone()).await;
                return Err("Download exceeds size limit".to_string());
            }
            let mut buf = Vec::new();
            let mut offset = 0u64;
            loop {
                match self.sftp.read(handle.clone(), offset, IO_CHUNK).await {
                    Ok(data) => {
                        if data.data.is_empty() {
                            break;
                        }
                        if (buf.len() as u64).saturating_add(data.data.len() as u64)
                            > MAX_DOWNLOAD_BYTES
                        {
                            let _ = self.sftp.close(handle.clone()).await;
                            return Err("Download exceeds size limit".to_string());
                        }
                        offset = offset.saturating_add(data.data.len() as u64);
                        buf.extend_from_slice(&data.data);
                    }
                    Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => {
                        break;
                    }
                    Err(error) => {
                        let _ = self.sftp.close(handle.clone()).await;
                        return Err(format!("Download failed: {error}"));
                    }
                }
            }
            self.sftp
                .close(handle)
                .await
                .map_err(|e| format!("Close failed: {e}"))?;
            Ok(buf)
        })
    }

    /// Upload a local buffer through a sibling temporary file and replace the
    /// target only after the complete write succeeds.
    pub fn store(&mut self, remote_path: &str, data: &[u8]) -> Result<(), String> {
        let path = self.resolve_path(remote_path)?;
        self.run(async {
            let temp = temporary_sibling_path(&path)?;
            let handle = match self
                .sftp
                .open(
                    temp.clone(),
                    OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE,
                    FileAttributes::empty(),
                )
                .await
            {
                Ok(handle) => handle.handle,
                Err(error) => return Err(format!("Open failed: {error}")),
            };
            let mut offset = 0u64;
            for chunk in data.chunks(IO_CHUNK as usize) {
                match self
                    .sftp
                    .write(handle.clone(), offset, chunk.to_vec())
                    .await
                {
                    Ok(status) if status.status_code == StatusCode::Ok => {
                        offset = offset.saturating_add(chunk.len() as u64);
                    }
                    Ok(status) => {
                        let _ = self.sftp.close(handle.clone()).await;
                        let _ = self.sftp.remove(temp).await;
                        return Err(format!("Upload failed: {}", status.error_message));
                    }
                    Err(error) => {
                        let _ = self.sftp.close(handle.clone()).await;
                        let _ = self.sftp.remove(temp).await;
                        return Err(format!("Upload failed: {error}"));
                    }
                }
            }
            if let Err(error) = self.sftp.close(handle).await {
                let _ = self.sftp.remove(temp).await;
                return Err(format!("Upload failed: {error}"));
            }
            let renamed = match self.sftp.posix_rename(temp.clone(), path.clone()).await {
                Ok(status) if status.status_code == StatusCode::Ok => Ok(()),
                _ => match self.sftp.rename(temp.clone(), path).await {
                    Ok(status) if status.status_code == StatusCode::Ok => Ok(()),
                    Ok(status) => Err(format!(
                        "Upload failed: rename failed: {}",
                        status.error_message
                    )),
                    Err(error) => Err(format!("Upload failed: rename failed: {error}")),
                },
            };
            if renamed.is_err() {
                let _ = self.sftp.remove(temp).await;
            }
            renamed
        })
    }

    /// Delete a remote file.
    pub fn delete(&mut self, remote_path: &str) -> Result<(), String> {
        let path = self.resolve_path(remote_path)?;
        self.run(async {
            self.sftp
                .remove(path)
                .await
                .map(|_| ())
                .map_err(|e| format!("Delete failed: {e}"))
        })
    }

    /// Create a remote directory.
    pub fn mkdir(&mut self, dir: &str) -> Result<(), String> {
        let path = self.resolve_path(dir)?;
        self.run(async {
            self.sftp
                .mkdir(path, FileAttributes::empty())
                .await
                .map(|_| ())
                .map_err(|e| format!("MKD failed: {e}"))
        })
    }

    /// Remove a remote directory.
    pub fn rmdir(&mut self, dir: &str) -> Result<(), String> {
        let path = self.resolve_path(dir)?;
        self.run(async {
            self.sftp
                .rmdir(path)
                .await
                .map(|_| ())
                .map_err(|e| format!("RMD failed: {e}"))
        })
    }

    /// Best-effort close of the SFTP subsystem and SSH connection.
    pub fn quit(&mut self) {
        let _ = self.sftp.close_session();
        self.runtime.block_on(async {
            let _ = tokio::time::timeout(
                CLOSE_TIMEOUT,
                self.ssh
                    .disconnect(russh::Disconnect::ByApplication, "session closed", "en"),
            )
            .await;
            tokio::time::sleep(CLOSE_GRACE_PERIOD).await;
        });
    }

    /// Resolve a caller-supplied SFTP path against the session's current
    /// directory, rejecting traversal and control characters.
    fn resolve_path(&self, path: &str) -> Result<String, String> {
        validate_remote_path(path)?;
        let resolved = if path.starts_with('/') {
            path.to_string()
        } else {
            join_remote_path(&self.pwd, path)
        };
        validate_remote_path(&resolved)?;
        Ok(resolved)
    }

    /// Drive one asynchronous SFTP operation on the session's runtime with a
    /// bounded wait so a dead connection cannot hang the UI indefinitely.
    fn run<T, F>(&self, future: F) -> Result<T, String>
    where
        F: Future<Output = Result<T, String>>,
    {
        self.runtime.block_on(async {
            match tokio::time::timeout(OPERATION_TIMEOUT, future).await {
                Ok(result) => result,
                Err(_) => Err("SFTP operation timed out".to_string()),
            }
        })
    }
}

async fn sftp_realpath(sftp: &RawSftpSession, path: &str) -> Result<String, String> {
    let name = sftp
        .realpath(path)
        .await
        .map_err(|error| error.to_string())?;
    name.files
        .first()
        .map(|file| file.filename.clone())
        .filter(|path| !path.is_empty())
        .ok_or_else(|| "empty realpath response".to_string())
}

fn temporary_sibling_path(path: &str) -> Result<String, String> {
    let sequence = NEXT_UPLOAD_TEMP.fetch_add(1, Ordering::Relaxed);
    let candidate = format!("{path}.npp-tmp-{}-{sequence}", std::process::id());
    validate_remote_path(&candidate)?;
    Ok(candidate)
}

/// Convert SFTP file attributes into the UI's remote entry model.
fn remote_file_from_attrs(name: String, attrs: &FileAttributes) -> RemoteFile {
    RemoteFile {
        name,
        is_dir: attrs.is_dir(),
        size: attrs.len(),
        mod_time: attrs.mtime.map(format_unix_timestamp),
    }
}

/// Format a Unix timestamp (seconds since the epoch) as `YYYY-MM-DD HH:MM:SS UTC`.
fn format_unix_timestamp(seconds: u32) -> String {
    let seconds = u64::from(seconds);
    let days = seconds / 86_400;
    let time = seconds % 86_400;
    let hour = time / 3_600;
    let minute = (time % 3_600) / 60;
    let second = time % 60;
    let (year, month, day) = civil_from_days(days as i64);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Convert days since 1970-01-01 to `(year, month, day)` using Howard
/// Hinnant's `civil_from_days` algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

/// Resolve the user's OpenSSH `known_hosts` path without relying on
/// platform-specific home-directory crates.
fn known_hosts_path() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let preferred = ["USERPROFILE", "HOME"];
    #[cfg(not(windows))]
    let preferred = ["HOME", "USERPROFILE"];
    let home = preferred
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .ok_or_else(|| {
            "Cannot locate home directory for ~/.ssh/known_hosts; set HOME/USERPROFILE".to_string()
        })?;
    Ok(PathBuf::from(home).join(".ssh").join("known_hosts"))
}

/// Client handler that verifies the server host key against `known_hosts`.
struct KnownHostsHandler {
    host: String,
    port: u16,
    known_hosts_path: PathBuf,
}

impl Handler for KnownHostsHandler {
    type Error = SftpClientError;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = server_public_key.public_key();
        verify_known_host_key(&self.host, self.port, &key, &self.known_hosts_path)?;
        Ok(true)
    }
}

/// Error type for the russh client handler.
#[derive(Debug)]
struct SftpClientError(String);

impl std::fmt::Display for SftpClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SftpClientError {}

impl From<russh::Error> for SftpClientError {
    fn from(error: russh::Error) -> Self {
        Self(format!("SSH error: {error}"))
    }
}

/// Verify that `key` matches an entry for `host:port` in `known_hosts_path`.
///
/// Unknown hosts and changed keys are both rejected. The caller must record a
/// new host key in `known_hosts` (for example with `ssh-keyscan`) before the
/// first connection.
fn verify_known_host_key(
    host: &str,
    port: u16,
    key: &PublicKey,
    known_hosts_path: &Path,
) -> Result<(), SftpClientError> {
    match std::fs::metadata(known_hosts_path) {
        Ok(metadata) if metadata.is_file() => {
            if let Err(error) = std::fs::File::open(known_hosts_path) {
                return Err(SftpClientError(format!(
                    "Cannot read known_hosts file {}: {error}",
                    known_hosts_path.display()
                )));
            }
        }
        Ok(_) => {
            return Err(SftpClientError(format!(
                "known_hosts path {} is not a regular file",
                known_hosts_path.display()
            )));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(SftpClientError(format!(
                "Cannot access known_hosts file {}: {error}",
                known_hosts_path.display()
            )));
        }
    }
    let fingerprint = key.fingerprint(HashAlg::Sha256);
    match check_known_hosts_path(host, port, key, known_hosts_path) {
        Ok(true) => Ok(()),
        Ok(false) => Err(SftpClientError(format!(
            "Host key verification failed: unknown server key {fingerprint} for {host}:{port}. \
             Add it to {} (for example with ssh-keyscan) before connecting.",
            known_hosts_path.display()
        ))),
        Err(russh::keys::Error::KeyChanged { line }) => Err(SftpClientError(format!(
            "Host key verification failed: server key {fingerprint} for {host}:{port} differs from {} line {line}",
            known_hosts_path.display()
        ))),
        Err(error) => Err(SftpClientError(format!(
            "Host key verification failed for {host}:{port} ({fingerprint}): {error}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED25519_KEY_A: &str =
        "AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
    const ED25519_KEY_B: &str =
        "AAAAC3NzaC1lZDI1NTE5AAAAIA6rWI3G2sz07DnfFlrouTcysQlj2P+jpNSOEWD9OJ3X";

    fn temp_known_hosts(tag: &str, contents: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("npp-sftp-known-hosts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("known_hosts");
        std::fs::write(&path, contents).unwrap();
        path
    }

    fn parse_key(encoded: &str) -> PublicKey {
        russh::keys::parse_public_key_base64(encoded).unwrap()
    }

    #[test]
    fn verifies_a_matching_known_host_key_on_a_nonstandard_port() {
        let path = temp_known_hosts(
            "match",
            &format!("[example.test]:2222 ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        let key = parse_key(ED25519_KEY_A);
        assert!(verify_known_host_key("example.test", 2222, &key, &path).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rejects_unknown_host_keys() {
        let path = temp_known_hosts("unknown", "");
        let key = parse_key(ED25519_KEY_A);
        let error = verify_known_host_key("example.test", 22, &key, &path).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("unknown server key"), "{message}");
        assert!(message.contains("SHA256:"), "{message}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rejects_a_changed_host_key() {
        let path = temp_known_hosts(
            "changed",
            &format!("example.test ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        let key = parse_key(ED25519_KEY_B);
        let error = verify_known_host_key("example.test", 22, &key, &path).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("differs from"), "{message}");
        assert!(message.contains("SHA256:"), "{message}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn converts_sftp_attributes_to_remote_files() {
        let mut dir_attrs = FileAttributes::default();
        dir_attrs.set_dir(true);
        dir_attrs.size = Some(4096);
        dir_attrs.mtime = Some(0);
        let dir = remote_file_from_attrs("folder".to_string(), &dir_attrs);
        assert_eq!(dir.name, "folder");
        assert!(dir.is_dir);
        assert_eq!(dir.size, 4096);
        assert_eq!(dir.mod_time.as_deref(), Some("1970-01-01 00:00:00 UTC"));

        let mut file_attrs = FileAttributes::default();
        file_attrs.set_regular(true);
        file_attrs.size = Some(123);
        file_attrs.mtime = Some(1_700_000_000);
        let file = remote_file_from_attrs("notes.txt".to_string(), &file_attrs);
        assert_eq!(file.name, "notes.txt");
        assert!(!file.is_dir);
        assert_eq!(file.size, 123);
        assert_eq!(file.mod_time.as_deref(), Some("2023-11-14 22:13:20 UTC"));
    }

    #[test]
    fn handles_missing_mtime_and_permissions() {
        let attrs = FileAttributes::default();
        let file = remote_file_from_attrs("no-time".to_string(), &attrs);
        assert!(!file.is_dir);
        assert_eq!(file.size, 0);
        assert_eq!(file.mod_time, None);
    }

    #[test]
    fn rejects_invalid_sftp_names_and_paths() {
        assert!(validate_remote_name("").is_err());
        assert!(validate_remote_name("../escape").is_err());
        assert!(validate_remote_name("dir/file").is_err());
        assert!(validate_remote_name("file.txt").is_ok());
        assert!(validate_remote_path("").is_err());
        assert!(validate_remote_path("/safe/path.txt").is_ok());
        assert!(validate_remote_path("/bad\0path").is_err());
        assert!(validate_remote_path("/a/../b").is_err());
        let long = format!("/{}", "a".repeat(4096));
        assert!(validate_remote_path(&long).is_err());
    }
}
