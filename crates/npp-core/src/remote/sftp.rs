//! SFTP session over SSH (password, private key, SSH certificate or ssh-agent
//! authentication).
//!
//! The UI calls these methods synchronously, so the session owns a
//! single-threaded Tokio runtime and drives each asynchronous request with
//! `Runtime::block_on` under a fixed timeout. This matches the synchronous
//! FTP session but keeps per-operation network waits bounded.
//!
//! When `RemoteConnection::key_path` is set, an OpenSSH, PEM, or PKCS#8
//! private key is loaded and public key authentication is attempted instead
//! of password authentication. A passphrase-protected key is decrypted with
//! `RemoteConnection::key_passphrase` (encrypted OpenSSH keys via the
//! `ssh-key` encryption feature; encrypted PEM/PKCS#8 keys via `pkcs8` and
//! the legacy PEM decoder in `sftp_key`); a missing or wrong passphrase is
//! rejected with a clear error that never includes the passphrase. A
//! non-empty `key_path` takes precedence over `RemoteConnection::use_ssh_agent`;
//! with an empty `key_path`, `use_ssh_agent` selects agent authentication
//! (`SSH_AUTH_SOCK` on Unix; the OpenSSH agent named pipe on Windows, with
//! PuTTY Pageant as a fallback, each shortcut timed separately so a busy or
//! hung OpenSSH pipe still reaches Pageant). Otherwise password authentication
//! is used.
//! If the private key has a
//! sibling `<key>-cert.pub` OpenSSH user certificate (or `key_path` itself
//! names a `-cert.pub` certificate), certificate authentication is used with
//! that key. ssh-agent certificate identities are also tried alongside plain
//! identities.
//!
//! Host key verification uses `~/.ssh/known_hosts` with OpenSSH-compatible
//! entry parsing and pattern matching (tabs, repeated spaces, wildcards,
//! negation, bracketed ports and hashed hostnames). A matching entry for a
//! host takes precedence over other different keys for the same host and
//! algorithm (OpenSSH multiple-key behavior); a same-algorithm mismatch with
//! no matching entry is a changed key. Changed host keys and unreadable or
//! malformed `known_hosts` files are always rejected.
//! Keys matching a `@revoked` entry (including the signing CA key of a host
//! certificate) are rejected before any known-key or `@cert-authority`
//! match, without offering TOFU. A server host certificate is accepted only
//! when signed by a CA key listed in a matching `@cert-authority` entry,
//! within its validity window, for a matching host principal, without unknown
//! critical options; host certificates are never learned through TOFU.
//! `connect` keeps strict verification (unknown host keys are rejected and
//! must be added manually), while `connect_interactive` returns an unknown
//! host key as a [`HostKeyChallenge`] so the UI can show its SHA256
//! fingerprint and key type and only append it to `known_hosts` after
//! explicit user approval.

use std::borrow::Cow;
use std::fs::OpenOptions;
use std::future::Future;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use russh::client::{Config as SshConfig, Handle, Handler};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::keys::ssh_key::certificate::CertType;
use russh::keys::ssh_key::known_hosts::{Entry, HostPatterns, Marker};
use russh::keys::{
    Algorithm, Certificate, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey,
    PublicKeyOrCertificate, load_secret_key,
};
use russh_sftp::client::RawSftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use sha1::Sha1;
use tokio::runtime::Runtime;

use super::sftp_key::{OpenSshKeyError, load_openssh_private_key, load_pem_key};
use super::{
    DownloadOptions, MAX_LIST_LINES, RemoteConnection, RemoteFile, join_remote_path,
    normalize_key_path, validate_remote_name, validate_remote_path,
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

/// Platform ssh-agent client used for one SFTP connection.
#[cfg(unix)]
type SftpAgentClient = AgentClient<tokio::net::UnixStream>;
/// On Windows the OpenSSH agent pipe and Pageant transports share a boxed
/// dynamic stream.
#[cfg(windows)]
type SftpAgentClient = super::pageant::PageantAgentClient;

/// A connected agent plus the identities prefetched before any network I/O.
struct ConnectedAgent {
    client: SftpAgentClient,
    identities: Vec<AgentIdentity>,
}

/// Authentication method selected for one SFTP connection.
enum SftpAuth {
    Password(String),
    PrivateKey {
        key: Arc<PrivateKey>,
        certificate: Option<Box<Certificate>>,
    },
    Agent,
}

/// Authentication method chosen before connecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SftpAuthMethod {
    Password,
    PrivateKey,
    Agent,
}

/// Select an SFTP authentication method from the profile fields.
///
/// A non-empty key file path wins over `use_ssh_agent` for backward
/// compatibility. With no key file, `use_ssh_agent` selects agent
/// authentication; otherwise password authentication is used.
fn select_sftp_auth_method(key_path: &str, use_ssh_agent: bool) -> SftpAuthMethod {
    if !key_path.is_empty() {
        SftpAuthMethod::PrivateKey
    } else if use_ssh_agent {
        SftpAuthMethod::Agent
    } else {
        SftpAuthMethod::Password
    }
}

/// RSA hash policy for agent identities.
///
/// Legacy `ssh-rsa` (SHA-1) signatures are never used. When the server only
/// advertises legacy `ssh-rsa`, RSA identities are skipped; non-RSA agent
/// identities may still be tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentRsaHash {
    /// The server advertises a rsa-sha2 hash (or the extension is unsupported,
    /// in which case rsa-sha2-256 is assumed).
    Sha2(HashAlg),
    /// The server only supports legacy ssh-rsa (SHA-1) signatures.
    LegacyOnly,
}

/// Map `Handle::best_supported_rsa_hash` to an agent RSA policy without ever
/// choosing legacy SHA-1.
fn choose_agent_rsa_hash(server_rsa_hash: Option<Option<HashAlg>>) -> AgentRsaHash {
    match server_rsa_hash {
        Some(Some(hash)) => AgentRsaHash::Sha2(hash),
        Some(None) => AgentRsaHash::LegacyOnly,
        None => AgentRsaHash::Sha2(HashAlg::Sha256),
    }
}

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

/// Result of an SFTP connection attempt that may need explicit host-key
/// approval for an unknown server key (TOFU).
pub enum SftpConnectOutcome {
    /// The host key verified and the SFTP session is ready.
    Connected(SftpSession),
    /// The server key is not in `known_hosts`. No known_hosts entry was
    /// written; inspect [`HostKeyChallenge::info`] and call
    /// [`HostKeyChallenge::trust`] only after explicit user approval.
    UnknownHostKey(HostKeyChallenge),
}

impl SftpSession {
    /// Connect with strict host-key verification: unknown server host keys
    /// are rejected (never learned automatically).
    pub fn connect(conn: &RemoteConnection) -> Result<Self, String> {
        match Self::connect_interactive(conn)? {
            SftpConnectOutcome::Connected(session) => Ok(session),
            SftpConnectOutcome::UnknownHostKey(challenge) => {
                Err(unknown_host_key_message(challenge.info()))
            }
        }
    }

    /// Connect and report an unknown server host key as a challenge instead of
    /// failing, so the caller can show its fingerprint and obtain explicit
    /// approval before trusting it. Changed keys and unreadable known_hosts
    /// files are still rejected as errors. The caller must not call
    /// [`HostKeyChallenge::trust`] without user confirmation.
    pub fn connect_interactive(conn: &RemoteConnection) -> Result<SftpConnectOutcome, String> {
        let key_path = normalize_key_path(&conn.key_path)?;
        let passphrase = (!conn.key_passphrase.is_empty()).then_some(conn.key_passphrase.as_str());
        let auth = match select_sftp_auth_method(&key_path, conn.use_ssh_agent) {
            SftpAuthMethod::Password => SftpAuth::Password(conn.password.clone()),
            SftpAuthMethod::PrivateKey => {
                let loaded = load_client_key_with_certificate(&key_path, passphrase)?;
                SftpAuth::PrivateKey {
                    key: Arc::new(loaded.key),
                    certificate: loaded.certificate.map(Box::new),
                }
            }
            SftpAuthMethod::Agent => SftpAuth::Agent,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("Failed to start SFTP runtime: {e}"))?;
        let known_hosts = known_hosts_path()?;
        let challenge_slot: Arc<Mutex<Option<HostKeyChallenge>>> = Arc::new(Mutex::new(None));
        let handler = KnownHostsHandler {
            host: conn.host.clone(),
            port: conn.port,
            known_hosts_path: known_hosts,
            allow_unknown_challenge: true,
            challenge: Arc::clone(&challenge_slot),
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
        let remote_dir = conn.remote_dir.clone();

        let result = runtime.block_on(async move {
            tokio::time::timeout(CONNECT_TOTAL_TIMEOUT, async move {
                // Connect to the local agent before any network I/O so a
                // missing SSH_AUTH_SOCK or agent fails fast.
                let mut agent = match &auth {
                    SftpAuth::Agent => Some(connect_agent_client().await?),
                    _ => None,
                };
                let connect = russh::client::connect(config, (host.as_str(), port), handler);
                let mut ssh = tokio::time::timeout(CONNECT_TIMEOUT, connect)
                    .await
                    .map_err(|_| "Connection timed out".to_string())?
                    .map_err(|e| e.to_string())?;

                tokio::time::timeout(AUTH_TIMEOUT, async {
                    match auth {
                        SftpAuth::Password(password) => {
                            let result = ssh
                                .authenticate_password(username, password)
                                .await
                                .map_err(|e| format!("Authentication failed: {e}"))?;
                            if !result.success() {
                                return Err(
                                    "Login failed: password authentication rejected".to_string()
                                );
                            }
                        }
                        SftpAuth::Agent => {
                            let connected = agent.take().ok_or_else(|| {
                                "SSH agent authentication failed: agent connection is unavailable"
                                    .to_string()
                            })?;
                            let mut client = connected.client;
                            authenticate_agent_publickey(
                                &mut ssh,
                                &username,
                                &mut client,
                                connected.identities,
                            )
                            .await?;
                        }
                        SftpAuth::PrivateKey { key, certificate } => {
                            // Legacy ssh-rsa (SHA-1) signatures are rejected;
                            // only RSA keys need the server-sig-algs lookup.
                            let hash_alg = if key.algorithm().is_rsa() {
                                match ssh.best_supported_rsa_hash().await {
                                    Ok(Some(Some(alg))) => Some(alg),
                                    Ok(Some(None)) => {
                                        return Err(
                                            "Login failed: server only supports legacy ssh-rsa \
                                             (SHA-1) signatures; rsa-sha2 is required"
                                                .to_string(),
                                        );
                                    }
                                    Ok(None) => Some(HashAlg::Sha256),
                                    Err(e) => {
                                        return Err(format!("Authentication failed: {e}"));
                                    }
                                }
                            } else {
                                None
                            };
                            let key = PrivateKeyWithHashAlg::new(key, hash_alg);
                            let used_certificate = certificate.is_some();
                            let result = match certificate {
                                Some(certificate) => {
                                    ssh.authenticate_openssh_cert(username, key, *certificate)
                                        .await
                                }
                                None => ssh.authenticate_publickey(username, key).await,
                            }
                            .map_err(|e| format!("Authentication failed: {e}"))?;
                            if !result.success() {
                                return Err(if used_certificate {
                                    format!(
                                        "Login failed: SSH certificate authentication rejected (key file: {key_path})"
                                    )
                                } else {
                                    format!(
                                        "Login failed: public key authentication rejected (key file: {key_path})"
                                    )
                                });
                            }
                        }
                    }
                    Ok::<(), String>(())
                })
                .await
                .map_err(|_| "Authentication timed out".to_string())??;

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
        });
        match result {
            Ok((ssh, sftp, pwd)) => Ok(SftpConnectOutcome::Connected(Self {
                sftp,
                ssh,
                runtime,
                pwd,
            })),
            Err(error) => {
                let challenge = challenge_slot
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                match challenge {
                    Some(challenge) => Ok(SftpConnectOutcome::UnknownHostKey(challenge)),
                    None => Err(error),
                }
            }
        }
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

    /// Download a remote file into a local buffer (64 MiB in-memory cap).
    /// Use [`Self::download_to_writer`] for larger files.
    pub fn retrieve(&mut self, remote_path: &str) -> Result<Vec<u8>, String> {
        let mut buffer = Vec::new();
        self.download_to_writer(remote_path, &mut buffer, DownloadOptions::in_memory())?;
        Ok(buffer)
    }

    /// Stream a remote file into `writer` in chunks without buffering the
    /// whole file in memory. The SFTP handle is closed on every exit path.
    pub fn download_to_writer<W: Write>(
        &mut self,
        remote_path: &str,
        writer: &mut W,
        options: DownloadOptions,
    ) -> Result<u64, String> {
        let path = self.resolve_path(remote_path)?;
        let chunk_size = options.validated_chunk_size()?;
        let read_chunk = chunk_size.min(IO_CHUNK as usize) as u32;
        self.run(async {
            let handle = self
                .sftp
                .open(path, OpenFlags::READ, FileAttributes::empty())
                .await
                .map_err(|e| format!("Open failed: {e}"))?
                .handle;
            if let Some(max_bytes) = options.max_bytes
                && let Ok(attrs) = self.sftp.fstat(handle.clone()).await
                && attrs.attrs.len() > max_bytes
            {
                let _ = self.sftp.close(handle.clone()).await;
                return Err("Download exceeds size limit".to_string());
            }
            let mut total = 0u64;
            let mut offset = 0u64;
            loop {
                match self.sftp.read(handle.clone(), offset, read_chunk).await {
                    Ok(data) => {
                        if data.data.is_empty() {
                            break;
                        }
                        let chunk_len = data.data.len() as u64;
                        if let Some(max_bytes) = options.max_bytes
                            && total.saturating_add(chunk_len) > max_bytes
                        {
                            let _ = self.sftp.close(handle.clone()).await;
                            return Err("Download exceeds size limit".to_string());
                        }
                        if let Err(error) = writer.write_all(&data.data) {
                            let _ = self.sftp.close(handle.clone()).await;
                            return Err(format!("Download write failed: {error}"));
                        }
                        offset = offset.saturating_add(chunk_len);
                        total = total.saturating_add(chunk_len);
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
            Ok(total)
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

/// Connect to the platform SSH agent and prefetch its identities before any
/// network I/O.
///
/// On Unix the whole local agent setup is bounded by [`CONNECT_TIMEOUT`]. On
/// Windows each OpenSSH pipe / Pageant step has its own short timeout so a
/// busy or wedged OpenSSH pipe still falls back to Pageant.
#[cfg(unix)]
async fn connect_agent_client() -> Result<ConnectedAgent, String> {
    let connect = async {
        let path = agent_socket_path_from_env()?;
        let mut client = connect_agent_socket(&path).await?;
        let identities = request_agent_identities(&mut client).await?;
        Ok(ConnectedAgent { client, identities })
    };
    tokio::time::timeout(CONNECT_TIMEOUT, connect)
        .await
        .map_err(|_| "SSH agent connection timed out".to_string())?
}

#[cfg(unix)]
fn agent_socket_path_from_env() -> Result<PathBuf, String> {
    let value = std::env::var_os("SSH_AUTH_SOCK");
    ssh_agent_socket_path(value.as_deref())
}

/// Resolve the Unix ssh-agent socket from an `SSH_AUTH_SOCK` value.
#[cfg(unix)]
fn ssh_agent_socket_path(value: Option<&std::ffi::OsStr>) -> Result<PathBuf, String> {
    match value {
        Some(path) if !path.is_empty() => Ok(PathBuf::from(path)),
        Some(_) => Err(
            "SSH agent authentication failed: SSH_AUTH_SOCK is empty (start ssh-agent and export SSH_AUTH_SOCK)"
                .to_string(),
        ),
        None => Err(
            "SSH agent authentication failed: SSH_AUTH_SOCK is not set (start ssh-agent and export SSH_AUTH_SOCK)"
                .to_string(),
        ),
    }
}

#[cfg(unix)]
async fn connect_agent_socket(path: &Path) -> Result<SftpAgentClient, String> {
    AgentClient::connect_uds(path)
        .await
        .map_err(|error| match error {
            russh::keys::Error::IO(io) if io.kind() == std::io::ErrorKind::NotFound => format!(
                "SSH agent authentication failed: socket not found at {} (is ssh-agent running?)",
                path.display()
            ),
            other => format!(
                "SSH agent authentication failed: cannot connect to {}: {other}",
                path.display()
            ),
        })
}

/// Per-step timeout for local Windows SSH agent setup. `russh`'s
/// `connect_named_pipe` retries a busy OpenSSH agent pipe every 50 ms without
/// a deadline, and identity requests can hang on a stalled agent, so each step
/// is bounded separately to keep the Pageant fallback reachable.
#[cfg(windows)]
const WINDOWS_AGENT_STEP_TIMEOUT: Duration = Duration::from_secs(5);

/// Run one local Windows agent step with a bounded timeout.
///
/// The pending future is dropped (cancelled) on timeout, which is safe for
/// both `AgentClient::connect_named_pipe` (its busy retry loop only sleeps
/// between open attempts) and identity requests. A timeout is returned as a
/// normal failure detail via `timeout_detail` so the Windows resolver can
/// proceed to the Pageant fallback instead of aborting the whole connection
/// with a generic timeout. Error details never include credentials or key
/// material.
#[cfg(any(windows, test))]
async fn run_bounded_agent_step<T, E, F>(
    step_timeout: Duration,
    timeout_detail: String,
    future: F,
    format_error: impl FnOnce(E) -> String,
) -> Result<T, String>
where
    F: Future<Output = Result<T, E>>,
{
    match tokio::time::timeout(step_timeout, future).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(format_error(error)),
        Err(_) => Err(timeout_detail),
    }
}

/// Try the primary Windows agent source and fall back to the secondary source
/// when it fails for any reason (connect error, timeout, empty identity list,
/// or identity request failure).
#[cfg(any(windows, test))]
async fn connect_agent_with_fallback<T, P, S, C>(
    primary: P,
    secondary: S,
    combine: C,
) -> Result<T, String>
where
    P: Future<Output = Result<T, String>>,
    S: Future<Output = Result<T, String>>,
    C: FnOnce(&str, &str) -> String,
{
    match primary.await {
        Ok(connected) => Ok(connected),
        Err(primary_error) => match secondary.await {
            Ok(connected) => Ok(connected),
            Err(secondary_error) => Err(combine(&primary_error, &secondary_error)),
        },
    }
}

/// The Windows OpenSSH agent listens on a well-known named pipe.
#[cfg(windows)]
const WINDOWS_SSH_AGENT_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";

/// On Windows, try the OpenSSH agent pipe first, then fall back to PuTTY
/// Pageant when the pipe is unavailable, busy/timed out, or has no usable
/// identities. Each OpenSSH pipe and Pageant step is bounded by
/// [`WINDOWS_AGENT_STEP_TIMEOUT`].
#[cfg(windows)]
async fn connect_agent_client() -> Result<ConnectedAgent, String> {
    connect_agent_with_fallback(
        connect_windows_openssh_agent(),
        connect_windows_pageant_agent(),
        windows_agent_unavailable_error,
    )
    .await
}

/// Connect to the Windows OpenSSH agent pipe and fetch identities.
///
/// A pipe connection that exceeds [`WINDOWS_AGENT_STEP_TIMEOUT`] (typically
/// `ERROR_PIPE_BUSY` retries) or an identity request that hangs becomes an
/// OpenSSH failure detail, so the caller falls back to Pageant.
#[cfg(windows)]
async fn connect_windows_openssh_agent() -> Result<ConnectedAgent, String> {
    let mut client = run_bounded_agent_step(
        WINDOWS_AGENT_STEP_TIMEOUT,
        format!(
            "cannot connect to the Windows OpenSSH ssh-agent at {WINDOWS_SSH_AGENT_PIPE}: timed out after {}s waiting for the named pipe (the pipe may be busy or the agent may not be responding; start the ssh-agent service and add a key with ssh-add)",
            WINDOWS_AGENT_STEP_TIMEOUT.as_secs()
        ),
        AgentClient::connect_named_pipe(WINDOWS_SSH_AGENT_PIPE),
        |error| {
            format!(
                "cannot connect to the Windows OpenSSH ssh-agent at {WINDOWS_SSH_AGENT_PIPE}: {error} (start the ssh-agent service and add a key with ssh-add)"
            )
        },
    )
    .await?
    .dynamic();
    let identities = run_bounded_agent_step(
        WINDOWS_AGENT_STEP_TIMEOUT,
        format!(
            "cannot list identities: timed out after {}s waiting for the Windows OpenSSH ssh-agent at {WINDOWS_SSH_AGENT_PIPE}",
            WINDOWS_AGENT_STEP_TIMEOUT.as_secs()
        ),
        agent_identities_with_detail(
            &mut client,
            "agent has no identities (start the ssh-agent service and add a key with ssh-add)",
        ),
        |error| error,
    )
    .await?;
    Ok(ConnectedAgent { client, identities })
}

/// Connect to PuTTY Pageant and fetch identities, bounding each step by
/// [`WINDOWS_AGENT_STEP_TIMEOUT`] and returning detail-only failures suitable
/// for combining with the OpenSSH agent failure.
#[cfg(windows)]
async fn connect_windows_pageant_agent() -> Result<ConnectedAgent, String> {
    let mut client = run_bounded_agent_step(
        WINDOWS_AGENT_STEP_TIMEOUT,
        format!(
            "timed out after {}s waiting for Pageant to accept a connection",
            WINDOWS_AGENT_STEP_TIMEOUT.as_secs()
        ),
        super::pageant::connect_pageant_agent(),
        |error| error,
    )
    .await
    .map_err(|pageant_error| {
        format!("cannot connect to Pageant: {pageant_error} (start Pageant and load a key)")
    })?;
    let identities = run_bounded_agent_step(
        WINDOWS_AGENT_STEP_TIMEOUT,
        format!(
            "cannot list identities: timed out after {}s waiting for Pageant",
            WINDOWS_AGENT_STEP_TIMEOUT.as_secs()
        ),
        agent_identities_with_detail(
            &mut client,
            "Pageant has no identities (load a key in Pageant)",
        ),
        |error| error,
    )
    .await?;
    Ok(ConnectedAgent { client, identities })
}

/// Request identities for a Windows agent source, returning a detail-only
/// error suitable for combining OpenSSH agent and Pageant failures.
#[cfg(windows)]
async fn agent_identities_with_detail(
    agent: &mut SftpAgentClient,
    empty_detail: &str,
) -> Result<Vec<AgentIdentity>, String> {
    let identities = agent
        .request_identities()
        .await
        .map_err(|error| format!("cannot list identities: {error}"))?;
    if identities.is_empty() {
        return Err(empty_detail.to_string());
    }
    Ok(identities)
}

#[cfg(any(windows, test))]
fn windows_agent_unavailable_error(openssh_detail: &str, pageant_detail: &str) -> String {
    format!(
        "SSH agent authentication failed: no usable Windows SSH agent found (OpenSSH agent: {openssh_detail}; Pageant: {pageant_detail})"
    )
}

/// Request identities from the agent and reject an empty agent clearly.
#[cfg(unix)]
async fn request_agent_identities(
    agent: &mut SftpAgentClient,
) -> Result<Vec<AgentIdentity>, String> {
    let identities = agent.request_identities().await.map_err(|error| {
        format!("SSH agent authentication failed: cannot list identities: {error}")
    })?;
    if identities.is_empty() {
        return Err(
            "SSH agent authentication failed: agent has no identities (add a key with ssh-add)"
                .to_string(),
        );
    }
    Ok(identities)
}

/// Whether an agent identity is backed by an RSA key (plain or certificate).
fn agent_identity_uses_rsa(identity: &AgentIdentity) -> bool {
    match identity {
        AgentIdentity::PublicKey { key, .. } => key.algorithm().is_rsa(),
        AgentIdentity::Certificate { certificate, .. } => certificate.algorithm().is_rsa(),
    }
}

/// Try every agent identity (plain key or OpenSSH certificate) until the
/// server accepts one. RSA identities always use rsa-sha2; legacy ssh-rsa
/// (SHA-1) is skipped and never selected.
async fn authenticate_agent_publickey(
    ssh: &mut Handle<KnownHostsHandler>,
    username: &str,
    agent: &mut SftpAgentClient,
    identities: Vec<AgentIdentity>,
) -> Result<(), String> {
    let has_rsa = identities.iter().any(agent_identity_uses_rsa);
    let rsa_hash = if has_rsa {
        let server_rsa_hash = ssh
            .best_supported_rsa_hash()
            .await
            .map_err(|error| format!("Authentication failed: {error}"))?;
        Some(choose_agent_rsa_hash(server_rsa_hash))
    } else {
        None
    };

    let mut any_tried = false;
    let mut legacy_rsa_skipped = false;
    let mut signing_error: Option<String> = None;
    for identity in identities {
        let hash_alg = if agent_identity_uses_rsa(&identity) {
            match rsa_hash {
                Some(AgentRsaHash::Sha2(hash)) => {
                    any_tried = true;
                    Some(hash)
                }
                Some(AgentRsaHash::LegacyOnly) => {
                    legacy_rsa_skipped = true;
                    continue;
                }
                None => {
                    return Err(
                        "Authentication failed: RSA hash policy is unavailable for ssh-agent"
                            .to_string(),
                    );
                }
            }
        } else {
            any_tried = true;
            None
        };
        let result = match &identity {
            AgentIdentity::PublicKey { key, .. } => {
                ssh.authenticate_publickey_with(
                    username.to_string(),
                    key.clone(),
                    hash_alg,
                    &mut *agent,
                )
                .await
            }
            AgentIdentity::Certificate { certificate, .. } => {
                ssh.authenticate_certificate_with(
                    username.to_string(),
                    certificate.clone(),
                    hash_alg,
                    &mut *agent,
                )
                .await
            }
        };
        match result {
            Ok(result) if result.success() => return Ok(()),
            Ok(_) => {}
            Err(russh::AgentAuthError::Key(error)) => {
                signing_error = Some(format!("SSH agent signing failed: {error}"));
            }
            Err(russh::AgentAuthError::Send(error)) => {
                signing_error = Some(format!("SSH agent authentication failed: {error}"));
            }
        }
    }

    if let Some(error) = signing_error {
        return Err(error);
    }
    if legacy_rsa_skipped && !any_tried {
        return Err(
            "Login failed: the server only supports legacy ssh-rsa (SHA-1) signatures; rsa-sha2 is required for ssh-agent RSA keys"
                .to_string(),
        );
    }
    if legacy_rsa_skipped {
        return Err(
            "Login failed: ssh-agent public key authentication rejected (RSA identities skipped because the server only supports legacy ssh-rsa SHA-1 signatures)"
                .to_string(),
        );
    }
    Err("Login failed: ssh-agent public key authentication rejected".to_string())
}

/// Local private key plus an optional OpenSSH user certificate.
struct LoadedClientKey {
    key: PrivateKey,
    certificate: Option<Certificate>,
}

/// Load a local private key and an optional matching OpenSSH user certificate.
///
/// A `-cert.pub` path is treated as the certificate and paired with the private
/// key named by the path without that suffix. Otherwise the private key is
/// loaded and `<key>-cert.pub` is used when that sibling file exists.
fn load_client_key_with_certificate(
    key_path: &str,
    passphrase: Option<&str>,
) -> Result<LoadedClientKey, String> {
    let normalized = normalize_key_path(key_path)?;
    if normalized.is_empty() {
        return Err("Key file path is empty".to_string());
    }
    let path = expand_key_path(&normalized)?;
    if is_certificate_path(&path) {
        let private_path = private_key_path_from_certificate(&path)?;
        let key = load_client_key_file(&private_path, passphrase)?;
        let certificate = load_client_certificate(&path, &key)?;
        return Ok(LoadedClientKey {
            key,
            certificate: Some(certificate),
        });
    }
    let key = load_client_key_file(&path, passphrase)?;
    let certificate_path = sibling_certificate_path(&path)?;
    let certificate = match std::fs::metadata(&certificate_path) {
        Ok(metadata) if metadata.is_file() => {
            Some(load_client_certificate(&certificate_path, &key)?)
        }
        Ok(_) => {
            return Err(format!(
                "Certificate file is not a regular file: {}",
                certificate_path.display()
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(format!(
                "Cannot access certificate file {}: {error}",
                certificate_path.display()
            ));
        }
    };
    Ok(LoadedClientKey { key, certificate })
}

/// True when the key path names an OpenSSH certificate (`-cert.pub`).
fn is_certificate_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with("-cert.pub"))
}

/// Derive the private key path paired with a `-cert.pub` certificate path.
fn private_key_path_from_certificate(certificate_path: &Path) -> Result<PathBuf, String> {
    let file_name = certificate_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            format!(
                "Invalid certificate file path: {}",
                certificate_path.display()
            )
        })?;
    let stem = file_name.strip_suffix("-cert.pub").ok_or_else(|| {
        format!(
            "Certificate file name must end with -cert.pub: {}",
            certificate_path.display()
        )
    })?;
    if stem.is_empty() {
        return Err(format!(
            "Invalid certificate file path: {}",
            certificate_path.display()
        ));
    }
    Ok(certificate_path.with_file_name(stem))
}

/// Path of the OpenSSH certificate sibling for a private key path
/// (`id_ed25519` -> `id_ed25519-cert.pub`).
fn sibling_certificate_path(private_key_path: &Path) -> Result<PathBuf, String> {
    let file_name = private_key_path
        .file_name()
        .ok_or_else(|| format!("Invalid key file path: {}", private_key_path.display()))?;
    let mut certificate_name = file_name.to_os_string();
    certificate_name.push("-cert.pub");
    Ok(private_key_path.with_file_name(certificate_name))
}

/// Load and validate an OpenSSH user certificate matching `key`.
fn load_client_certificate(
    certificate_path: &Path,
    key: &PrivateKey,
) -> Result<Certificate, String> {
    let metadata = std::fs::metadata(certificate_path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => {
            format!("Certificate file not found: {}", certificate_path.display())
        }
        _ => format!(
            "Cannot access certificate file {}: {error}",
            certificate_path.display()
        ),
    })?;
    if !metadata.is_file() {
        return Err(format!(
            "Certificate file is not a regular file: {}",
            certificate_path.display()
        ));
    }
    let contents = std::fs::read_to_string(certificate_path).map_err(|error| {
        format!(
            "Cannot read certificate file {}: {error}",
            certificate_path.display()
        )
    })?;
    let certificate = Certificate::from_openssh(&contents).map_err(|error| {
        format!(
            "Failed to parse certificate file {}: {error}",
            certificate_path.display()
        )
    })?;
    if certificate.cert_type() != CertType::User {
        return Err(format!(
            "Certificate file is not a user certificate: {}",
            certificate_path.display()
        ));
    }
    if certificate.public_key() != key.public_key().key_data() {
        return Err(format!(
            "Certificate file public key does not match private key: {}",
            certificate_path.display()
        ));
    }
    Ok(certificate)
}

/// Load and validate a local private key file for SFTP public key
/// authentication, decrypting a passphrase-protected OpenSSH, PEM, or PKCS#8
/// key when `passphrase` is provided. Error messages never include key
/// contents, passwords or passphrases.
#[cfg(test)]
fn load_client_key(key_path: &str, passphrase: Option<&str>) -> Result<PrivateKey, String> {
    let normalized = normalize_key_path(key_path)?;
    if normalized.is_empty() {
        return Err("Key file path is empty".to_string());
    }
    let path = expand_key_path(&normalized)?;
    load_client_key_file(&path, passphrase)
}

fn load_client_key_file(path: &Path, passphrase: Option<&str>) -> Result<PrivateKey, String> {
    let metadata = std::fs::metadata(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => format!("Key file not found: {}", path.display()),
        _ => format!("Cannot access key file {}: {error}", path.display()),
    })?;
    if !metadata.is_file() {
        return Err(format!(
            "Key file is not a regular file: {}",
            path.display()
        ));
    }
    match load_secret_key(path, None) {
        Ok(key) => Ok(key),
        Err(russh::keys::Error::KeyIsEncrypted) => {
            let contents = read_key_file(path)?;
            if is_openssh_private_key(&contents) {
                let Some(passphrase) = passphrase.filter(|value| !value.is_empty()) else {
                    return Err(format!(
                        "Key file is passphrase-protected (enter the key passphrase): {}",
                        path.display()
                    ));
                };
                decrypt_openssh_key(path, passphrase)
            } else {
                load_pem_key(path, &contents, passphrase)?.ok_or_else(|| {
                    format!(
                        "Key file is passphrase-protected but is not a supported encrypted \
                         OpenSSH or PEM private key: {}",
                        path.display()
                    )
                })
            }
        }
        Err(load_error) => {
            let contents = read_key_file(path)?;
            load_pem_key(path, &contents, passphrase)?
                .ok_or_else(|| format!("Failed to load key file {}: {load_error}", path.display()))
        }
    }
}

fn read_key_file(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map_err(|error| format!("Cannot read key file {}: {error}", path.display()))
}

fn is_openssh_private_key(contents: &str) -> bool {
    contents
        .lines()
        .any(|line| line.trim() == "-----BEGIN OPENSSH PRIVATE KEY-----")
}

/// Decrypt a passphrase-protected OpenSSH private key. Error messages never
/// include the passphrase.
fn decrypt_openssh_key(path: &Path, passphrase: &str) -> Result<PrivateKey, String> {
    let contents = read_key_file(path)?;
    load_openssh_private_key(&contents, Some(passphrase)).map_err(|error| match error {
        OpenSshKeyError::Invalid => format!(
            "Key file is passphrase-protected but is not a supported encrypted OpenSSH private key: {}",
            path.display()
        ),
        OpenSshKeyError::PassphraseRequired => format!(
            "Key file is passphrase-protected (enter the key passphrase): {}",
            path.display()
        ),
        OpenSshKeyError::DecryptFailed => format!(
            "Failed to decrypt key file {}: wrong passphrase or invalid key data",
            path.display()
        ),
    })
}

/// Expand a leading `~` in a key file path using the current home directory.
fn expand_key_path(path: &str) -> Result<PathBuf, String> {
    expand_tilde_path(path, home_directory().as_deref())
}

fn expand_tilde_path(path: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    if path == "~" {
        let home = home.ok_or_else(|| {
            "Cannot expand '~' in key file path: home directory is not available".to_string()
        })?;
        return Ok(home.to_path_buf());
    }
    #[cfg(windows)]
    let rest = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"));
    #[cfg(not(windows))]
    let rest = path.strip_prefix("~/");
    if let Some(rest) = rest {
        let home = home.ok_or_else(|| {
            "Cannot expand '~' in key file path: home directory is not available".to_string()
        })?;
        return Ok(home.join(rest));
    }
    Ok(PathBuf::from(path))
}

/// Locate the user's home directory without platform-specific crates.
fn home_directory() -> Option<PathBuf> {
    #[cfg(windows)]
    let preferred = ["USERPROFILE", "HOME"];
    #[cfg(not(windows))]
    let preferred = ["HOME", "USERPROFILE"];
    preferred
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
}

/// Resolve the user's OpenSSH `known_hosts` path without relying on
/// platform-specific home-directory crates.
fn known_hosts_path() -> Result<PathBuf, String> {
    let home = home_directory().ok_or_else(|| {
        "Cannot locate home directory for ~/.ssh/known_hosts; set HOME/USERPROFILE".to_string()
    })?;
    Ok(home.join(".ssh").join("known_hosts"))
}

/// Details of an SFTP server host key presented for TOFU approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyInfo {
    /// Server host as configured in the connection profile.
    pub host: String,
    /// Server port as configured in the connection profile.
    pub port: u16,
    /// SSH public key algorithm (for example `ssh-ed25519`).
    pub key_type: String,
    /// OpenSSH-style SHA256 fingerprint (`SHA256:...`, no trailing `=`).
    pub fingerprint_sha256: String,
    /// Path of the `known_hosts` file that was checked.
    pub known_hosts_path: PathBuf,
}

/// An unknown server host key awaiting explicit user approval (TOFU).
///
/// Created by [`SftpSession::connect_interactive`] only when the host is
/// absent from `known_hosts`. Changed keys never produce a challenge.
pub struct HostKeyChallenge {
    info: HostKeyInfo,
    public_key: PublicKey,
}

impl std::fmt::Debug for HostKeyChallenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostKeyChallenge")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl HostKeyChallenge {
    /// Display information for the confirmation dialog.
    pub fn info(&self) -> &HostKeyInfo {
        &self.info
    }

    /// Append this exact host key to `known_hosts` after the user explicitly
    /// approved the displayed fingerprint.
    ///
    /// The write is idempotent when the key is already recorded, rejects a
    /// changed key for the host, validates the host name, creates a missing
    /// parent directory with owner-only permissions (on Unix), locks the file
    /// while appending and avoids corrupting an existing entry lacking a
    /// trailing newline. On any failure nothing is appended and the error is
    /// returned so the caller must not continue connecting.
    pub fn trust(&self) -> Result<(), String> {
        append_known_host_entry(
            &self.info.host,
            self.info.port,
            &self.public_key,
            &self.info.known_hosts_path,
        )
        .map_err(|error| error.to_string())
    }
}

/// Build display details for a server host key.
fn host_key_info(host: &str, port: u16, key: &PublicKey, known_hosts_path: &Path) -> HostKeyInfo {
    HostKeyInfo {
        host: host.to_string(),
        port,
        key_type: key.algorithm().to_string(),
        fingerprint_sha256: key.fingerprint(HashAlg::Sha256).to_string(),
        known_hosts_path: known_hosts_path.to_path_buf(),
    }
}

fn host_key_label(info: &HostKeyInfo) -> String {
    format!("{} {}", info.key_type, info.fingerprint_sha256)
}

fn unknown_host_key_message(info: &HostKeyInfo) -> String {
    format!(
        "Host key verification failed: unknown server key {} for {}:{}. \
         Add it to {} (for example with ssh-keyscan) before connecting.",
        host_key_label(info),
        info.host,
        info.port,
        info.known_hosts_path.display()
    )
}

fn changed_host_key_message(info: &HostKeyInfo, line: usize) -> String {
    format!(
        "Host key verification failed: server key {} for {}:{} differs from {} line {line}",
        host_key_label(info),
        info.host,
        info.port,
        info.known_hosts_path.display()
    )
}

fn revoked_host_key_message(info: &HostKeyInfo) -> String {
    format!(
        "Host key verification failed: server key {} for {}:{} is marked @revoked in {}",
        host_key_label(info),
        info.host,
        info.port,
        info.known_hosts_path.display()
    )
}

fn revoked_ca_key_message(info: &HostKeyInfo) -> String {
    format!(
        "Host key verification failed: CA key {} for host certificate {}:{} is marked @revoked in {}",
        host_key_label(info),
        info.host,
        info.port,
        info.known_hosts_path.display()
    )
}

/// Client handler that verifies the server host key against `known_hosts`.
struct KnownHostsHandler {
    host: String,
    port: u16,
    known_hosts_path: PathBuf,
    allow_unknown_challenge: bool,
    challenge: Arc<Mutex<Option<HostKeyChallenge>>>,
}

impl Handler for KnownHostsHandler {
    type Error = SftpClientError;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key,
            PublicKeyOrCertificate::Certificate(certificate) => {
                validate_host_certificate(
                    &self.host,
                    self.port,
                    certificate,
                    &self.known_hosts_path,
                )?;
                return Ok(true);
            }
        };
        let info = host_key_info(&self.host, self.port, key, &self.known_hosts_path);
        match classify_known_host_key(&self.host, self.port, key, &self.known_hosts_path)? {
            KnownHostKeyStatus::Match => Ok(true),
            KnownHostKeyStatus::Unknown if self.allow_unknown_challenge => {
                let mut slot = self
                    .challenge
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *slot = Some(HostKeyChallenge {
                    info,
                    public_key: key.clone(),
                });
                Ok(false)
            }
            KnownHostKeyStatus::Unknown => Err(SftpClientError(unknown_host_key_message(&info))),
            KnownHostKeyStatus::Changed { line } => {
                Err(SftpClientError(changed_host_key_message(&info, line)))
            }
        }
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

/// Outcome of checking a server host key against `known_hosts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KnownHostKeyStatus {
    Match,
    Unknown,
    Changed { line: usize },
}

/// Validate a server host certificate against matching `@cert-authority`
/// entries in `known_hosts_path` using the current system clock.
fn validate_host_certificate(
    host: &str,
    port: u16,
    certificate: &Certificate,
    known_hosts_path: &Path,
) -> Result<(), SftpClientError> {
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    validate_host_certificate_at(host, port, certificate, known_hosts_path, now_unix)
}

/// Validate a host certificate at an explicit Unix timestamp.
///
/// Requires a host certificate signed by a CA key from a matching
/// `@cert-authority` entry, a valid signature, a timestamp in
/// `[valid_after, valid_before)`, a matching host principal (empty principals
/// are valid for all hosts) and no critical options.
fn validate_host_certificate_at(
    host: &str,
    port: u16,
    certificate: &Certificate,
    known_hosts_path: &Path,
    now_unix: u64,
) -> Result<(), SftpClientError> {
    let public_key = PublicKey::new(certificate.public_key().clone(), "");
    let info = host_key_info(host, port, &public_key, known_hosts_path);
    if certificate.cert_type() != CertType::Host {
        return Err(SftpClientError(format!(
            "Host key verification failed: server presented a non-host certificate for {host}:{port} ({})",
            host_key_label(&info)
        )));
    }
    if !certificate.critical_options().is_empty() {
        return Err(SftpClientError(format!(
            "Host key verification failed: host certificate for {host}:{port} has unsupported critical options"
        )));
    }
    let entries = read_known_hosts_entries(host, port, &public_key, known_hosts_path)?;
    if is_revoked_key(&entries, host, port, &public_key) {
        return Err(SftpClientError(revoked_host_key_message(&info)));
    }
    let ca_public_key = PublicKey::new(certificate.signature_key().clone(), "");
    let ca_info = host_key_info(host, port, &ca_public_key, known_hosts_path);
    if is_revoked_key(&entries, host, port, &ca_public_key) {
        return Err(SftpClientError(revoked_ca_key_message(&ca_info)));
    }

    let mut ca_keys = Vec::new();
    for item in &entries {
        let entry = &item.entry;
        if entry.marker() == Some(&Marker::CertAuthority)
            && known_hosts_patterns_match(entry.host_patterns(), host, port)
        {
            ca_keys.push(entry.public_key().clone());
        }
    }
    if ca_keys.is_empty() {
        return Err(SftpClientError(format!(
            "Host key verification failed: server presented a host certificate for {host}:{port} ({}), but {} has no matching @cert-authority entry",
            host_key_label(&info),
            known_hosts_path.display()
        )));
    }
    if !ca_keys
        .iter()
        .any(|ca_key| ca_key.key_data() == certificate.signature_key())
    {
        return Err(SftpClientError(format!(
            "Host key verification failed: host certificate for {host}:{port} was signed by an untrusted CA key {}",
            host_key_label(&ca_info)
        )));
    }
    certificate.verify_signature().map_err(|_| {
        SftpClientError(format!(
            "Host key verification failed: host certificate for {host}:{port} has an invalid CA signature"
        ))
    })?;
    if !(certificate.valid_after() <= now_unix && now_unix < certificate.valid_before()) {
        return Err(SftpClientError(format!(
            "Host key verification failed: host certificate for {host}:{port} is expired or not yet valid"
        )));
    }
    let principals = certificate.valid_principals();
    let host_lower = host.trim().to_ascii_lowercase();
    if !principals.is_empty()
        && !principals.iter().any(|principal| {
            wildcard_match(&principal.trim().to_ascii_lowercase(), host_lower.as_str())
        })
    {
        return Err(SftpClientError(format!(
            "Host key verification failed: host certificate for {host}:{port} is not valid for this host (principal mismatch)"
        )));
    }
    Ok(())
}

/// Match a `known_hosts` host pattern list against `host:port`.
///
/// Non-default ports use OpenSSH's `[host]:port` lookup name, matching the
/// plain-key verification performed by `russh`. Host names, patterns and
/// hashed-host inputs are matched ASCII case-insensitively like OpenSSH
/// (`match_hostname` and `match_maybe_hashed` lowercase the host).
fn known_hosts_patterns_match(patterns: &HostPatterns, host: &str, port: u16) -> bool {
    let host = host.to_ascii_lowercase();
    let host_port = if port == 22 {
        host
    } else {
        format!("[{host}]:{port}")
    };
    match patterns {
        HostPatterns::Patterns(patterns) => {
            let mut matched = false;
            for pattern in patterns {
                let (negated, pattern) = match pattern.strip_prefix('!') {
                    Some(rest) => (true, rest),
                    None => (false, pattern.as_str()),
                };
                let pattern = pattern.to_ascii_lowercase();
                if wildcard_match(&pattern, &host_port) {
                    if negated {
                        return false;
                    }
                    matched = true;
                }
            }
            matched
        }
        HostPatterns::HashedName { salt, hash } => {
            Hmac::<Sha1>::new_from_slice(salt).is_ok_and(|mut mac| {
                mac.update(host_port.as_bytes());
                mac.finalize().into_bytes().as_slice() == hash.as_slice()
            })
        }
    }
}

/// Match a `known_hosts` glob pattern containing `*` and `?` wildcards.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut pattern_index, mut text_index) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while text_index < text.len() {
        if pattern_index < pattern.len()
            && (pattern[pattern_index] == '?' || pattern[pattern_index] == text[text_index])
        {
            pattern_index += 1;
            text_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            star = Some((pattern_index, text_index));
            pattern_index += 1;
        } else if let Some((star_index, star_text_index)) = star {
            pattern_index = star_index + 1;
            text_index = star_text_index + 1;
            star = Some((star_index, text_index));
        } else {
            return false;
        }
    }
    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
}

/// Reject unreadable and non-regular `known_hosts` paths; a missing file is
/// allowed (no entries).
fn ensure_known_hosts_path_accessible(known_hosts_path: &Path) -> Result<(), SftpClientError> {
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
    Ok(())
}

/// A parsed `known_hosts` entry together with its 1-based source line number.
struct KnownHostsEntry {
    line: usize,
    entry: Entry,
}

/// Read and parse every entry of `known_hosts_path`, treating a missing file
/// as empty. Unreadable files, unknown markers and malformed lines are errors
/// that include the presented key details.
fn read_known_hosts_entries(
    host: &str,
    port: u16,
    key: &PublicKey,
    known_hosts_path: &Path,
) -> Result<Vec<KnownHostsEntry>, SftpClientError> {
    ensure_known_hosts_path_accessible(known_hosts_path)?;
    let contents = match std::fs::read_to_string(known_hosts_path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(SftpClientError(format!(
                "Cannot read known_hosts file {}: {error}",
                known_hosts_path.display()
            )));
        }
    };
    let info = host_key_info(host, port, key, known_hosts_path);
    let mut entries = Vec::new();
    for (index, raw_line) in contents.lines().enumerate() {
        // Match the OpenSSH/ssh-key line rules: strip comments, ignore blank
        // lines, then parse the whitespace-separated entry (tabs and runs of
        // spaces are accepted).
        let line = raw_line
            .split_once('#')
            .map_or(raw_line, |(before, _)| before)
            .trim_end();
        if line.is_empty() {
            continue;
        }
        let entry = line.parse::<Entry>().map_err(|error| {
            SftpClientError(format!(
                "Host key verification failed for {host}:{port} ({}): {}: {error}",
                host_key_label(&info),
                known_hosts_path.display()
            ))
        })?;
        entries.push(KnownHostsEntry {
            line: index + 1,
            entry,
        });
    }
    Ok(entries)
}

/// Whether `key` matches a `@revoked` entry for `host:port`.
///
/// Host patterns use the same matching rules as `@cert-authority` entries
/// (plain, wildcard, negation, bracketed port and hashed hostnames).
fn is_revoked_key(entries: &[KnownHostsEntry], host: &str, port: u16, key: &PublicKey) -> bool {
    entries.iter().any(|item| {
        let entry = &item.entry;
        entry.marker() == Some(&Marker::Revoked)
            && known_hosts_patterns_match(entry.host_patterns(), host, port)
            && entry.public_key().key_data() == key.key_data()
    })
}

/// Classify `key` against the entries for `host:port` in `known_hosts_path`.
///
/// Plain entries are matched with the same OpenSSH pattern rules as
/// `@cert-authority`/`@revoked` (wildcards, negation, bracketed ports, hashed
/// hostnames). A `@revoked` match always rejects before any known-key match is
/// considered. Otherwise a matching key entry wins over other different
/// same-algorithm keys for the host; when no entry matches, a same-algorithm
/// different key is reported as `Changed`. Unreadable files, non-file paths,
/// unknown markers and malformed known_hosts entries remain errors.
fn classify_known_host_key(
    host: &str,
    port: u16,
    key: &PublicKey,
    known_hosts_path: &Path,
) -> Result<KnownHostKeyStatus, SftpClientError> {
    let entries = read_known_hosts_entries(host, port, key, known_hosts_path)?;
    if is_revoked_key(&entries, host, port, key) {
        let info = host_key_info(host, port, key, known_hosts_path);
        return Err(SftpClientError(revoked_host_key_message(&info)));
    }
    let mut matched = false;
    let mut changed_line = None;
    for item in &entries {
        let entry = &item.entry;
        // Only plain entries establish a host key; marker entries are handled
        // separately (`@revoked` above and `@cert-authority` for certificates).
        if entry.marker().is_some() {
            continue;
        }
        if !known_hosts_patterns_match(entry.host_patterns(), host, port) {
            continue;
        }
        let recorded = entry.public_key();
        if recorded.key_data() == key.key_data() {
            matched = true;
        } else if recorded.algorithm() == key.algorithm() {
            changed_line.get_or_insert(item.line);
        }
    }
    // OpenSSH accepts the host when any matching plain entry records the
    // presented key; other keys for the same host/algorithm (for example a
    // wildcard entry with an old key plus a specific entry with the current
    // key, or key rotation) do not turn a match into a change. `Changed` is
    // reported only when no entry matches and a same-algorithm entry for the
    // host records a different key. `@revoked` always rejects above.
    if matched {
        Ok(KnownHostKeyStatus::Match)
    } else if let Some(line) = changed_line {
        Ok(KnownHostKeyStatus::Changed { line })
    } else {
        Ok(KnownHostKeyStatus::Unknown)
    }
}

/// Verify that `key` matches an entry for `host:port` in `known_hosts_path`.
///
/// Unknown hosts and changed keys are both rejected in strict mode. Use
/// [`HostKeyChallenge::trust`] only after explicit user approval.
#[cfg(test)]
fn verify_known_host_key(
    host: &str,
    port: u16,
    key: &PublicKey,
    known_hosts_path: &Path,
) -> Result<(), SftpClientError> {
    let info = host_key_info(host, port, key, known_hosts_path);
    match classify_known_host_key(host, port, key, known_hosts_path)? {
        KnownHostKeyStatus::Match => Ok(()),
        KnownHostKeyStatus::Unknown => Err(SftpClientError(unknown_host_key_message(&info))),
        KnownHostKeyStatus::Changed { line } => {
            Err(SftpClientError(changed_host_key_message(&info, line)))
        }
    }
}

/// Format and validate the host field written to `known_hosts`.
///
/// Non-default ports use the OpenSSH `[host]:port` form, matching the lookup
/// performed by `russh`. Unsafe characters are rejected so a profile cannot
/// inject extra fields or lines into the file.
fn format_known_hosts_pattern(host: &str, port: u16) -> Result<String, SftpClientError> {
    if host.is_empty()
        || host
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, ',' | '#' | '|' | '@'))
    {
        return Err(SftpClientError(format!(
            "Invalid host name for known_hosts: {host:?}"
        )));
    }
    if port == 22 {
        Ok(host.to_string())
    } else {
        Ok(format!("[{host}]:{port}"))
    }
}

/// Create the `known_hosts` parent directory when missing, with owner-only
/// permissions on Unix, and reject a non-directory parent.
fn ensure_known_hosts_parent(known_hosts_path: &Path) -> Result<(), SftpClientError> {
    let Some(parent) = known_hosts_path.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    match std::fs::metadata(parent) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(SftpClientError(format!(
            "Cannot create known_hosts directory {}: path is not a directory",
            parent.display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)
                    .map_err(|error| {
                        SftpClientError(format!(
                            "Cannot create known_hosts directory {}: {error}",
                            parent.display()
                        ))
                    })
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir_all(parent).map_err(|error| {
                    SftpClientError(format!(
                        "Cannot create known_hosts directory {}: {error}",
                        parent.display()
                    ))
                })
            }
        }
        Err(error) => Err(SftpClientError(format!(
            "Cannot access known_hosts directory {}: {error}",
            parent.display()
        ))),
    }
}

/// Scan `known_hosts` entries for the target host while holding the file lock.
/// Returns `Ok(true)` when the same key is already recorded, `Err` for a
/// different key of the same algorithm when no entry matches, and `Ok(false)`
/// when no plain entry conflicts. Matching entries take precedence over other
/// same-algorithm entries, mirroring [`classify_known_host_key`]. Entries are
/// matched with the same OpenSSH pattern rules as
/// [`classify_known_host_key`] so wildcard, negated, bracketed-port and hashed
/// entries stay consistent with the pre-lock classification.
fn scan_known_hosts_entries_locked(
    contents: &str,
    host: &str,
    port: u16,
    key: &PublicKey,
    info: &HostKeyInfo,
) -> Result<bool, SftpClientError> {
    let mut matched = false;
    let mut changed_line = None;
    for (index, raw_line) in contents.lines().enumerate() {
        let line = raw_line
            .split_once('#')
            .map_or(raw_line, |(before, _)| before)
            .trim_end();
        if line.is_empty() {
            continue;
        }
        let entry = line.parse::<Entry>().map_err(|error| {
            SftpClientError(format!(
                "Host key verification failed for {}:{} ({}): {error}",
                info.host,
                info.port,
                host_key_label(info)
            ))
        })?;
        if entry.marker().is_some()
            || !known_hosts_patterns_match(entry.host_patterns(), host, port)
        {
            continue;
        }
        let recorded = entry.public_key();
        if recorded.key_data() == key.key_data() {
            matched = true;
        } else if recorded.algorithm() == key.algorithm() {
            changed_line.get_or_insert(index + 1);
        }
    }
    if matched {
        Ok(true)
    } else if let Some(line) = changed_line {
        Err(SftpClientError(changed_host_key_message(info, line)))
    } else {
        Ok(false)
    }
}

/// Append a host key entry to `known_hosts_path` under an advisory lock.
///
/// The pre-lock classification handles hashed entries and malformed files;
/// the locked scan catches concurrent plain-entry writes. Existing content is
/// preserved byte-for-byte apart from a missing trailing newline.
fn append_known_host_entry(
    host: &str,
    port: u16,
    key: &PublicKey,
    known_hosts_path: &Path,
) -> Result<(), SftpClientError> {
    let info = host_key_info(host, port, key, known_hosts_path);
    let host_pattern = format_known_hosts_pattern(host, port)?;
    let openssh = key.to_openssh().map_err(|error| {
        SftpClientError(format!(
            "Cannot encode server host key {} for {host}:{port}: {error}",
            host_key_label(&info)
        ))
    })?;
    if openssh.contains(['\n', '\r']) {
        return Err(SftpClientError(
            "Cannot encode server host key: unexpected line break".to_string(),
        ));
    }
    match classify_known_host_key(host, port, key, known_hosts_path)? {
        KnownHostKeyStatus::Match => return Ok(()),
        KnownHostKeyStatus::Changed { line } => {
            return Err(SftpClientError(changed_host_key_message(&info, line)));
        }
        KnownHostKeyStatus::Unknown => {}
    }
    ensure_known_hosts_parent(known_hosts_path)?;
    let mut options = OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(known_hosts_path).map_err(|error| {
        SftpClientError(format!(
            "Cannot open known_hosts file {} for writing: {error}",
            known_hosts_path.display()
        ))
    })?;
    file.lock().map_err(|error| {
        SftpClientError(format!(
            "Cannot lock known_hosts file {}: {error}",
            known_hosts_path.display()
        ))
    })?;
    file.seek(SeekFrom::Start(0)).map_err(|error| {
        SftpClientError(format!(
            "Cannot read known_hosts file {}: {error}",
            known_hosts_path.display()
        ))
    })?;
    let mut contents = Vec::new();
    file.read_to_end(&mut contents).map_err(|error| {
        SftpClientError(format!(
            "Cannot read known_hosts file {}: {error}",
            known_hosts_path.display()
        ))
    })?;
    let text = String::from_utf8_lossy(&contents);
    if scan_known_hosts_entries_locked(&text, host, port, key, &info)? {
        return Ok(());
    }
    let needs_newline = contents.last().is_some_and(|byte| *byte != b'\n');
    if needs_newline {
        file.write_all(b"\n").map_err(|error| {
            SftpClientError(format!(
                "Cannot write known_hosts file {}: {error}",
                known_hosts_path.display()
            ))
        })?;
    }
    writeln!(file, "{host_pattern} {openssh}").map_err(|error| {
        SftpClientError(format!(
            "Cannot write known_hosts file {}: {error}",
            known_hosts_path.display()
        ))
    })?;
    file.flush().map_err(|error| {
        SftpClientError(format!(
            "Cannot write known_hosts file {}: {error}",
            known_hosts_path.display()
        ))
    })?;
    Ok(())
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
        assert!(message.contains("ssh-ed25519"), "{message}");
        assert!(message.contains(&path.display().to_string()), "{message}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn make_challenge(host: &str, port: u16, encoded_key: &str, path: &Path) -> HostKeyChallenge {
        let key = parse_key(encoded_key);
        HostKeyChallenge {
            info: host_key_info(host, port, &key, path),
            public_key: key,
        }
    }

    #[test]
    fn formats_unknown_host_key_details_with_key_type_and_fingerprint() {
        let path = temp_known_hosts("details", "");
        let key = parse_key(ED25519_KEY_A);
        let info = host_key_info("example.test", 2222, &key, &path);
        assert_eq!(info.host, "example.test");
        assert_eq!(info.port, 2222);
        assert_eq!(info.key_type, "ssh-ed25519");
        assert!(info.fingerprint_sha256.starts_with("SHA256:"));
        assert_eq!(
            info.fingerprint_sha256,
            key.fingerprint(HashAlg::Sha256).to_string()
        );
        assert_eq!(info.known_hosts_path, path);

        let message = verify_known_host_key("example.test", 2222, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(message.contains("unknown server key"), "{message}");
        assert!(message.contains("ssh-ed25519"), "{message}");
        assert!(message.contains(&info.fingerprint_sha256), "{message}");
        assert!(message.contains(&path.display().to_string()), "{message}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn trust_appends_unknown_host_key_and_verifies_again() {
        let path = temp_known_hosts("trust", "");
        let key = parse_key(ED25519_KEY_A);
        assert!(verify_known_host_key("example.test", 2222, &key, &path).is_err());
        let challenge = make_challenge("example.test", 2222, ED25519_KEY_A, &path);
        challenge.trust().expect("approve unknown host key");

        let expected = format!("[example.test]:2222 ssh-ed25519 {ED25519_KEY_A}\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        assert!(verify_known_host_key("example.test", 2222, &key, &path).is_ok());
        assert_eq!(
            classify_known_host_key("example.test", 2222, &key, &path).unwrap(),
            KnownHostKeyStatus::Match
        );

        // Trusting again is idempotent and never duplicates the entry.
        challenge.trust().expect("duplicate trust");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn trust_preserves_existing_entries_and_handles_missing_trailing_newline() {
        let path = temp_known_hosts(
            "append",
            &format!("[other.test]:2222 ssh-ed25519 {ED25519_KEY_A}"),
        );
        let challenge = make_challenge("example.test", 22, ED25519_KEY_B, &path);
        challenge.trust().expect("approve host key");

        let expected = format!(
            "[other.test]:2222 ssh-ed25519 {ED25519_KEY_A}\n\
             example.test ssh-ed25519 {ED25519_KEY_B}\n"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        assert!(
            verify_known_host_key("other.test", 2222, &parse_key(ED25519_KEY_A), &path).is_ok()
        );
        assert!(
            verify_known_host_key("example.test", 22, &parse_key(ED25519_KEY_B), &path).is_ok()
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn tofu_rejection_does_not_modify_known_hosts() {
        let path = temp_known_hosts("reject", "");
        let key = parse_key(ED25519_KEY_A);
        let challenge = make_challenge("example.test", 22, ED25519_KEY_A, &path);
        let info = challenge.info().clone();
        // Rejecting means dropping the challenge without calling trust().
        drop(challenge);

        assert_eq!(info.host, "example.test");
        assert_eq!(info.port, 22);
        assert!(info.fingerprint_sha256.starts_with("SHA256:"));
        assert!(std::fs::read_to_string(&path).unwrap().is_empty());
        assert!(verify_known_host_key("example.test", 22, &key, &path).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn trust_rejects_changed_host_key_without_appending() {
        let original = format!("example.test ssh-ed25519 {ED25519_KEY_A}\n");
        let path = temp_known_hosts("changed-trust", &original);
        let changed = parse_key(ED25519_KEY_B);
        assert_eq!(
            classify_known_host_key("example.test", 22, &changed, &path).unwrap(),
            KnownHostKeyStatus::Changed { line: 1 }
        );
        let challenge = make_challenge("example.test", 22, ED25519_KEY_B, &path);
        let error = challenge.trust().unwrap_err();
        assert!(error.contains("differs from"), "{error}");
        assert!(error.contains("SHA256:"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn trust_failure_returns_error_and_does_not_write() {
        let dir =
            std::env::temp_dir().join(format!("npp-sftp-known-hosts-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("known_hosts");
        std::fs::create_dir_all(&path).unwrap();
        let challenge = make_challenge("example.test", 22, ED25519_KEY_A, &path);
        let error = challenge.trust().unwrap_err();
        assert!(error.contains("not a regular file"), "{error}");
        assert!(path.is_dir());

        // A parent path that is a regular file also fails cleanly.
        let blocked_parent = dir.join("blocked");
        std::fs::write(&blocked_parent, "not a directory").unwrap();
        let nested = blocked_parent.join("known_hosts");
        let challenge = make_challenge("example.test", 22, ED25519_KEY_A, &nested);
        assert!(challenge.trust().is_err());
        assert_eq!(
            std::fs::read_to_string(&blocked_parent).unwrap(),
            "not a directory"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn trust_creates_missing_ssh_directory_with_private_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::temp_dir().join(format!(
            "npp-sftp-known-hosts-newdir-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join(".ssh").join("known_hosts");
        let challenge = make_challenge("example.test", 22, ED25519_KEY_A, &path);
        challenge.trust().expect("create known_hosts");

        let expected = format!("example.test ssh-ed25519 {ED25519_KEY_A}\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        let file_mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let dir_mode = std::fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
        assert_eq!(dir_mode, 0o700);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hashed_known_hosts_entries_remain_verified_and_preserved() {
        const HASHED_LINE: &str = "|1|O33ESRMWPVkMYIwJ1Uw+n877jTo=|nuuC5vEqXlEZ/8BXQR7m619W6Ak= ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILIG2T/B0l0gaqj3puu510tu9N1OkQ4znY3LYuEm5zCF\n";
        const HASHED_KEY: &str =
            "AAAAC3NzaC1lZDI1NTE5AAAAILIG2T/B0l0gaqj3puu510tu9N1OkQ4znY3LYuEm5zCF";
        let path = temp_known_hosts("hashed", HASHED_LINE);
        let hashed = parse_key(HASHED_KEY);
        assert!(verify_known_host_key("example.com", 22, &hashed, &path).is_ok());
        assert!(verify_known_host_key("EXAMPLE.COM", 22, &hashed, &path).is_ok());

        let challenge = make_challenge("other.test", 22, ED25519_KEY_A, &path);
        challenge.trust().expect("append plain entry");
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.starts_with(HASHED_LINE), "{content}");
        assert!(
            content.ends_with(&format!("other.test ssh-ed25519 {ED25519_KEY_A}\n")),
            "{content}"
        );
        assert!(verify_known_host_key("example.com", 22, &hashed, &path).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn malformed_known_hosts_is_rejected_without_writing() {
        let original = "example.test ssh-ed25519 !!!not-base64!!!\n";
        let path = temp_known_hosts("malformed", original);
        let key = parse_key(ED25519_KEY_A);
        assert!(verify_known_host_key("example.test", 22, &key, &path).is_err());
        let challenge = make_challenge("example.test", 22, ED25519_KEY_A, &path);
        assert!(challenge.trust().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn revoked_host_key_takes_precedence_and_never_offers_tofu() {
        let original = format!(
            "@revoked example.test ssh-ed25519 {ED25519_KEY_A}\n\
             example.test ssh-ed25519 {ED25519_KEY_A}\n"
        );
        let path = temp_known_hosts("revoked-plain", &original);
        let key = parse_key(ED25519_KEY_A);
        let info = host_key_info("example.test", 22, &key, &path);
        let error = verify_known_host_key("example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        assert!(error.contains("ssh-ed25519"), "{error}");
        assert!(error.contains(&info.fingerprint_sha256), "{error}");
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert!(!error.contains("unknown server key"), "{error}");

        // Even the interactive handler must reject without storing a challenge.
        let slot = Arc::new(Mutex::new(None));
        let mut handler = KnownHostsHandler {
            host: "example.test".to_string(),
            port: 22,
            known_hosts_path: path.clone(),
            allow_unknown_challenge: true,
            challenge: Arc::clone(&slot),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime.block_on(handler.check_server_key(
            &PublicKeyOrCertificate::PublicKey {
                key: key.clone(),
                hash_alg: None,
            },
        ));
        assert!(result.is_err());
        assert!(slot.lock().unwrap().is_none());

        // Trusting a revoked key is also rejected without modifying the file.
        let challenge = make_challenge("example.test", 22, ED25519_KEY_A, &path);
        assert!(challenge.trust().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn matches_revoked_entries_with_hashed_hostnames_wildcards_negation_and_ports() {
        const HASHED_PATTERNS: &str =
            "|1|O33ESRMWPVkMYIwJ1Uw+n877jTo=|nuuC5vEqXlEZ/8BXQR7m619W6Ak=";
        const HASHED_KEY: &str =
            "AAAAC3NzaC1lZDI1NTE5AAAAILIG2T/B0l0gaqj3puu510tu9N1OkQ4znY3LYuEm5zCF";

        let hashed_key = parse_key(HASHED_KEY);
        let path = temp_known_hosts(
            "revoked-hashed",
            &format!("@revoked {HASHED_PATTERNS} ssh-ed25519 {HASHED_KEY}\n"),
        );
        let error = verify_known_host_key("example.com", 22, &hashed_key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        assert!(
            error.contains(&hashed_key.fingerprint(HashAlg::Sha256).to_string()),
            "{error}"
        );
        let other_error = verify_known_host_key("other.com", 22, &hashed_key, &path)
            .unwrap_err()
            .to_string();
        assert!(other_error.contains("unknown server key"), "{other_error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let key = parse_key(ED25519_KEY_A);
        let path = temp_known_hosts(
            "revoked-wildcard",
            &format!("@revoked *.example.test,!good.example.test ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        let error = verify_known_host_key("bad.example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        let error = verify_known_host_key("good.example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown server key"), "{error}");
        assert!(!error.contains("is marked @revoked"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let path = temp_known_hosts(
            "revoked-port",
            &format!("@revoked [example.test]:2222 ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        let error = verify_known_host_key("example.test", 2222, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        let error = verify_known_host_key("example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown server key"), "{error}");
        assert!(!error.contains("is marked @revoked"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // A plain host entry matches port 22 only, matching existing lookup.
        let path = temp_known_hosts(
            "revoked-plain-port",
            &format!("@revoked example.test ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        let error = verify_known_host_key("example.test", 2222, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown server key"), "{error}");
        let error = verify_known_host_key("example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn matches_plain_known_hosts_entries_with_tabs_spaces_wildcards_negation_and_ports() {
        let key = parse_key(ED25519_KEY_A);

        let path = temp_known_hosts(
            "plain-tab",
            &format!("example.test\tssh-ed25519\t{ED25519_KEY_A}\n"),
        );
        assert!(verify_known_host_key("example.test", 22, &key, &path).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let path = temp_known_hosts(
            "plain-spaces",
            &format!("  example.test    ssh-ed25519    {ED25519_KEY_A}   comment\n"),
        );
        assert!(verify_known_host_key("example.test", 22, &key, &path).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let path = temp_known_hosts(
            "plain-wildcard",
            &format!("*.example.test,!bad.example.test ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        assert!(verify_known_host_key("good.example.test", 22, &key, &path).is_ok());
        let error = verify_known_host_key("bad.example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown server key"), "{error}");
        let error = verify_known_host_key("example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown server key"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let path = temp_known_hosts(
            "plain-port-wildcard",
            &format!("[*.example.test]:2222 ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        assert!(verify_known_host_key("good.example.test", 2222, &key, &path).is_ok());
        let error = verify_known_host_key("good.example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown server key"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // Marker entries are not plain host keys.
        let path = temp_known_hosts(
            "plain-marker",
            &certificate_authority_line("example.test", &test_private_key(TEST_ED25519_KEY)),
        );
        let error = verify_known_host_key("example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown server key"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // Line numbers stay accurate across comments, blank lines and tabs.
        let path = temp_known_hosts(
            "plain-changed-line",
            &format!("# comment\n\n  example.test\tssh-ed25519\t{ED25519_KEY_B}\n"),
        );
        assert_eq!(
            classify_known_host_key("example.test", 22, &key, &path).unwrap(),
            KnownHostKeyStatus::Changed { line: 3 }
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // Approval is idempotent when a matching wildcard entry already exists.
        let wildcard = format!("*.example.test ssh-ed25519 {ED25519_KEY_A}\n");
        let path = temp_known_hosts("plain-wildcard-trust", &wildcard);
        make_challenge("good.example.test", 22, ED25519_KEY_A, &path)
            .trust()
            .expect("wildcard entry already records the key");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), wildcard);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn matching_known_host_entry_takes_precedence_over_other_keys_for_same_host() {
        const KEY_C: &str = "AAAAC3NzaC1lZDI1NTE5AAAAILIG2T/B0l0gaqj3puu510tu9N1OkQ4znY3LYuEm5zCF";
        let key_a = parse_key(ED25519_KEY_A);
        let key_b = parse_key(ED25519_KEY_B);
        let key_c = parse_key(KEY_C);

        // Overlapping patterns: wildcard records old key B, specific host
        // records current key A. The matching entry must win over the
        // same-algorithm mismatch.
        let contents = format!(
            "*.example.test ssh-ed25519 {ED25519_KEY_B}\n\
             good.example.test ssh-ed25519 {ED25519_KEY_A}\n"
        );
        let path = temp_known_hosts("overlap-match-priority", &contents);
        assert_eq!(
            classify_known_host_key("good.example.test", 22, &key_a, &path).unwrap(),
            KnownHostKeyStatus::Match
        );
        assert!(verify_known_host_key("good.example.test", 22, &key_a, &path).is_ok());
        // Any matching entry for the host is accepted, as in OpenSSH.
        assert_eq!(
            classify_known_host_key("good.example.test", 22, &key_b, &path).unwrap(),
            KnownHostKeyStatus::Match
        );
        // No entry records C: same-algorithm mismatch is still a change.
        assert_eq!(
            classify_known_host_key("good.example.test", 22, &key_c, &path).unwrap(),
            KnownHostKeyStatus::Changed { line: 1 }
        );
        let error = verify_known_host_key("good.example.test", 22, &key_c, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("differs from"), "{error}");
        // The locked scan used when appending agrees with the classification.
        let info = host_key_info("good.example.test", 22, &key_a, &path);
        assert!(
            scan_known_hosts_entries_locked(&contents, "good.example.test", 22, &key_a, &info)
                .unwrap()
        );
        let error = scan_known_hosts_entries_locked(
            &contents,
            "good.example.test",
            22,
            &key_c,
            &host_key_info("good.example.test", 22, &key_c, &path),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("differs from"), "{error}");
        // Trusting the already-recorded key is idempotent and does not append.
        make_challenge("good.example.test", 22, ED25519_KEY_A, &path)
            .trust()
            .expect("specific entry already records the key");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // Reversed line order keeps the same match-first semantics.
        let reversed = format!(
            "good.example.test ssh-ed25519 {ED25519_KEY_A}\n\
             *.example.test ssh-ed25519 {ED25519_KEY_B}\n"
        );
        let path = temp_known_hosts("overlap-match-first", &reversed);
        assert_eq!(
            classify_known_host_key("good.example.test", 22, &key_a, &path).unwrap(),
            KnownHostKeyStatus::Match
        );
        assert_eq!(
            classify_known_host_key("other.example.test", 22, &key_b, &path).unwrap(),
            KnownHostKeyStatus::Match
        );
        assert_eq!(
            classify_known_host_key("other.example.test", 22, &key_a, &path).unwrap(),
            KnownHostKeyStatus::Changed { line: 2 }
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // @revoked still takes precedence over a matching plain entry.
        let revoked = format!(
            "good.example.test ssh-ed25519 {ED25519_KEY_A}\n\
             @revoked good.example.test ssh-ed25519 {ED25519_KEY_A}\n"
        );
        let path = temp_known_hosts("overlap-revoked", &revoked);
        let error = verify_known_host_key("good.example.test", 22, &key_a, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rejects_unknown_known_hosts_markers_without_writing() {
        let original = format!("@unsupported example.test ssh-ed25519 {ED25519_KEY_A}\n");
        let path = temp_known_hosts("unknown-marker", &original);
        let key = parse_key(ED25519_KEY_A);
        let error = verify_known_host_key("example.test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Host key verification failed"), "{error}");
        assert!(error.contains("SHA256:"), "{error}");
        assert!(error.contains(&path.display().to_string()), "{error}");
        let challenge = make_challenge("example.test", 22, ED25519_KEY_A, &path);
        assert!(challenge.trust().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rejects_host_certificates_when_certificate_or_ca_key_is_revoked() {
        let ca_key = test_private_key(TEST_ED25519_KEY);
        let host_key = test_private_key(TEST_ECDSA_KEY);
        let certificate = build_test_certificate(
            &ca_key,
            &host_key,
            CertType::Host,
            &["example.test"],
            100,
            200,
            None,
        );

        let mut contents = certificate_authority_line("example.test", &ca_key);
        contents.push_str("@revoked example.test ");
        contents.push_str(&ca_key.public_key().to_openssh().unwrap());
        contents.push('\n');
        let path = temp_known_hosts("cert-revoked-ca", &contents);
        let error = validate_host_certificate_at("example.test", 22, &certificate, &path, 150)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        assert!(error.contains("CA key"), "{error}");
        assert!(error.contains("ssh-ed25519"), "{error}");
        assert!(
            error.contains(&ca_key.public_key().fingerprint(HashAlg::Sha256).to_string()),
            "{error}"
        );
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let mut contents = certificate_authority_line("example.test", &ca_key);
        contents.push_str("@revoked example.test ");
        contents.push_str(&host_key.public_key().to_openssh().unwrap());
        contents.push('\n');
        let path = temp_known_hosts("cert-revoked-key", &contents);
        let error = validate_host_certificate_at("example.test", 22, &certificate, &path, 150)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        assert!(error.contains("ecdsa-sha2-nistp256"), "{error}");
        assert!(
            error.contains(
                &host_key
                    .public_key()
                    .fingerprint(HashAlg::Sha256)
                    .to_string()
            ),
            "{error}"
        );
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn trust_rejects_unsafe_host_names_and_port_format_matches_openssh() {
        assert_eq!(
            format_known_hosts_pattern("example.test", 22).unwrap(),
            "example.test"
        );
        assert_eq!(
            format_known_hosts_pattern("example.test", 2222).unwrap(),
            "[example.test]:2222"
        );
        let path = temp_known_hosts("unsafe", "");
        for bad in [
            "",
            "bad host",
            "bad\nhost",
            "bad\thost",
            "a,b",
            "host#x",
            "|1|abc",
            "@cert-authority",
        ] {
            let challenge = make_challenge(bad, 22, ED25519_KEY_A, &path);
            assert!(challenge.trust().is_err(), "{bad:?}");
        }
        assert!(std::fs::read_to_string(&path).unwrap().is_empty());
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

    // Test-only keys generated for the key loader tests. Never use them on a
    // real system.
    const TEST_ED25519_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACDLm47kQ/o2Yr9GLCBwx3L2XQIy7i7vTRNFwXVSojpEKwAAAJgwrVfBMK1X
wQAAAAtzc2gtZWQyNTUxOQAAACDLm47kQ/o2Yr9GLCBwx3L2XQIy7i7vTRNFwXVSojpEKw
AAAEBbtHLwWVZ/lD0+ZzBFBB+/xrby2N882WkpqVwdnij6NMubjuRD+jZiv0YsIHDHcvZd
AjLuLu9NE0XBdVKiOkQrAAAAFW5vdGVwYWRwcC1ycyB0ZXN0IGtleQ==
-----END OPENSSH PRIVATE KEY-----
"#;

    const TEST_ECDSA_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAaAAAABNlY2RzYS
1zaGEyLW5pc3RwMjU2AAAACG5pc3RwMjU2AAAAQQTvYKkokXwNWsPo5ZbPRHjkO3LXY/kK
lhnDGi1t0RAZTVhaplkGfAAvG5fpjS9bP219DXtp8OwePNENgnL+xCIzAAAAsHfB5zB3we
cwAAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBO9gqSiRfA1aw+jl
ls9EeOQ7ctdj+QqWGcMaLW3REBlNWFqmWQZ8AC8bl+mNL1s/bX0Ne2nw7B480Q2Ccv7EIj
MAAAAgaLw+gQoG844j3ATMgI5Q8U2031bwW8Dnk2zc7jOD4EcAAAAVbm90ZXBhZHBwLXJz
IHRlc3Qga2V5AQID
-----END OPENSSH PRIVATE KEY-----
"#;

    const TEST_RSA_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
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

    // Test-only key encrypted with the passphrase "testpass".
    const TEST_ENCRYPTED_KEY: &str = r#"-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABC8nb/c94
0HRWRvSLbQU529AAAAGAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIK1KosTy7SO3qrb5
ujAajP+gPvISzoFAnw1xn39oXGKcAAAAoIIyEHA1Vbqy5CHvCnMFnb1qf9evvQq1FqyY2H
dmuD0rN5l4cMjTxCoGczWP0IjZe7YsSY8J6Q2QRlrWqBDeo0iZXPwFJDWjX0C6hCawgZ/d
XLfAtXE/z5i670zge4Ql/E3PmT7mBwtOmqhDUVucV79Y9pylZZgqVtPBgkx2l8RpKR1/Ao
UvYP6Ob5bwT7BKe9/l3MqMtqIHyIHDfTsXCPc=
-----END OPENSSH PRIVATE KEY-----
"#;

    // Locally generated test-only PEM/PKCS#8 keys (never use them on a real
    // system). Encrypted fixtures use the passphrase "testpass" unless noted.
    const TEST_RSA_PEM_ENCRYPTED_AES256: &str = r#"-----BEGIN RSA PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-256-CBC,635C09FD738442D28BF990D029529E62

OaOQGeZYfu6VupA7KrE+xWf4onTMmEcRMxVlJmam1/xJsXeFcrQq1s3ji0VTSxLJ
FDiDZlnnzc8vXGHXYejKGbpT84uyt+3xK5Hs5LyzfgLeUZzrEbtYwguANf2CwYHR
CX9XBr0trJrGNd6aOYkizbUYGxQJGRGLYen4j/qWglyUZawN6kC7rUXXxVAmqXtE
ekfBDDdxTY54sycSN1AxLoNahFomRQDVJVZGLcqdMs/Fst4fBYfv/WOMKy7GVhVT
nA4fi2BGq1LFb74m+2naBIyWvOegrTt28zamopNpAEx2nS3HUkoBT5b2qqh3SyW8
rhGVLs7exVBqzuMQYeeWgSNrxjyg3CoiPgHi8zU2hvVM4RZHjaCO3GBJZ7rUFsiW
m1nfuktRA2U8s8UF0eSd/Qym7YTPPFmzoL/hwFvv3xBMZi42laNuA6oNYmHy4CYd
02+MWaO8jgL9Algg93SPHI+nGzRllsdX9dqC71FgUW3s52b5t5d13pHMh60kktK4
zw2NLnm4VKImeoiJXYe5UfulGnpkjYtbM2Viv3e/QNXiuL/7b2i9HjO3/3O4+uqf
TU66P+MQdqM5+AIeG6M8pkT2KqroM0iDi5MkDrsi42kxFkZZOrEapssNd5R9RRg2
37nDyaLgOKLwqvCojIJA2fYHRTDJUn23WRXVABNP1R6ZFTzIGYRaGZ6WMYcGx08d
e8GGewOA5tnB2otkF2FKAcDj3Im0GWrOJDn47McL2zCUEJskYDTAlw2XuDe+9dqK
7A29fp4KURoodcmwGTblm5jdbymecXCvdLRNgEidfMoaiCEAtZbbJw6eM0xoZUrW
EMAEaB56mTu56BONC2JawunueoLS0ta//0Qc2x6/fJhzMKCMpFrWd17Cwg7Uvbjq
4/aS7fvLFW8qWzdyr594B72OEWtmJy3tXGPfQry24vaM2Bdcxn9jW2291Dsa5bxR
lM6guTxDc8IATUKaN9CvsEQNKWZAI6iEE7f/suw9jM89xFr3nNjxI0SoemaMUIid
LcnNZ+FXpKiXsm8znUdN84fDHjuE6jk+kzDrCxb/9+10M65tF5BIFdCFidTgajR/
m4kAs1Y4dRE3Pk6hLRVGli0jg79XG2R/0VPfhNU8mMYKYfbGffxVoF9wSiF7UCXW
kIPkhKMCMBriiPz5iwgxZOqbP1bG21gkKqP+ajiURh97/jgeEaIlENTYTpl45Uc8
w2/lmydK4FpG4yLDa3lo7MhDOY/HFj8Tc4NjeQ+ycF2EVup3RV5XM+k+qZn5XPTl
+Gmif2EjY8ThuRxk2Rnhq4E7dMxBT+XIZDJn4PmCk4Vp/wcXNhD8rhYI7XXkCHNP
Ud7LHU3BW2WNvM6qsmMOdAZMwuaA4enWyFVP6b4OAQf+eDmktUdGFxSVpvXVqDcx
Iz30XIJ+5h7UjUvEIVjbmxlbO1grbRRi7CYZljUiHjdYkVviZlDywAdTld87IFuX
6p6qE/tcQs5M5x5FR4gPD3HeVbLlAswJkoz5XjZKioyo6Pc9eT4IX59NCjHJfiQn
A0EI/LQlC+tB8eV/j37In09FZYAyCdypcAHBQ4nKaKM2e0wAGPqrrnQmjD6RNYjt
-----END RSA PRIVATE KEY-----
"#;

    const TEST_EC_PEM_ENCRYPTED_AES128: &str = r#"-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-128-CBC,752FA78F05463811BAF2F9F39670850E

MTgjdy0sZWzvYdsgx3IbgmzctH2xjyiMdNyKmq/eiwvgbcFqKrDZNSr4dzXDOg0v
COCbyGQm0tHqyH2ysH+KfIMl1aEYj563D5zRyWYbD6+wjkci3rgzEo6rpP2FwfPS
eDoxiSLjzA75tRnroav74jcLEYjV2K/HW0kX4ovd2gY=
-----END EC PRIVATE KEY-----
"#;

    const TEST_EC384_PEM_ENCRYPTED_DES3: &str = r#"-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: DES-EDE3-CBC,8A4FCB95B6C715CF

Qx8A/+7kSh6NbI3aWmPeHRvAsyY9x/M7kQ4204/v6mxoiiYNfsPQu3sQNUx1Djna
t+xjsAtcWo9O9o8hgRJptMPnh3A9EuUvlUJUjkUCCWQLh3nGGkOpviPCAlLxRvld
h2h7je2c1l3BToKHrnWaOFSAQgciU9pXJh9yY/LDqdpMu7CjkwNCkhQVKM2v0A4b
gYL3CN51BdAy7Q1p0FwtNa6phCGzy3un
-----END EC PRIVATE KEY-----
"#;

    const TEST_EC_PEM_ENCRYPTED_DES: &str = r#"-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: DES-CBC,6D3585B9258A4F85

iicwUKkoCSBboYC4fPP2l0VDxg28CMUSio95qEW/uyXnia7V+8ibB7DMnhpZGcsv
vzpyy+oWXX6JSUHgHBqXw1N2jV18q6GcbcSnnyLbk0Hi7AYe8SVGRYa8WahGuZz8
3XMFgW3+RjhGwo1Nd5umIHhYDyYHfW8Mjt3P/6nrB8w=
-----END EC PRIVATE KEY-----
"#;

    const TEST_EC_PEM_ENCRYPTED_RC2: &str = r#"-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: RC2-CBC,1CC74FE4F460E395

x+5PHIu/XslGamLBJz12gnxJnbKqRYyuY5XeTeCN2lxsWpWqUZE6mo9OJryNUVtb
VBJ393td+MyAskhoOgE9xA8e5s2X9860n7mw8qn9vS2uBsHdR6FFfF147Pmk0xRm
FhhlaDytkvvURr7i/Izq3OiXU2Op3wzN7hkcnxvHuPs=
-----END EC PRIVATE KEY-----
"#;

    const TEST_EC_PEM_ENCRYPTED_RC2_40: &str = r#"-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: RC2-40-CBC,B7FB3F3F33C6358B

RIGqn8idmPA+p8blFntUaHJrU0a4MUuhWPRy9zydt9wVHDy65qoBu9cviX2GMCcC
Xv96yYRxZ4RmK5IHG+UAEpFFRLlzT6S2gAv6fv3izxPVFK+TYZ9JzwqWyOR5zF3x
Nh625RlAA41xEDqSy6lrm3Tq6dnpb9V7FirZ93/rtyo=
-----END EC PRIVATE KEY-----
"#;

    const TEST_EC_PEM_ENCRYPTED_RC2_64: &str = r#"-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: RC2-64-CBC,A9593AB5F4CAE83A

Tg0o0R3EP1VgoTrr4c7MIYdN5pDpn0SX3b7lhaKCX+BDnSIOt2PLquzOefOf+Tcu
nkIJacy2iR3pMOIMoRc5dAG6a7Y8zCrWMzXWvHJTffB1d6WK61lNhpOsGyMlIcjP
9ONWNpraENbdvR7aoMkWsj6WRx1k5o853HvCIUWeZDA=
-----END EC PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MIGbMFcGCSqGSIb3DQEFDTBKMCkGCSqGSIb3DQEFDDAcBAhGBnH3uT43wAICCAAw
DAYIKoZIhvcNAgkFADAdBglghkgBZQMEASoEECYMNyNKRwze3RpNxnhP/aEEQH0A
FZUar+DE66QS4wtdgeoC86DFbkQMmNYKLuGbrDpEyJyx7m03DPqo3pTCXXHSSH9g
Y+sVGmnRsHs8jrU4I1s=
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_SHA1: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MIGNMEkGCSqGSIb3DQEFDTA8MBsGCSqGSIb3DQEFDDAOBAhQ519BFamuXwICCAAw
HQYJYIZIAWUDBAECBBDF7snzrExvBU+QutSRKCZDBEAri2HAW2JOpt3/rwmooBl4
v8aQXXjxUsD6TbHskTrnt/sNZDkJHrXgtI4FdacOXU2/0q/QNO6eG8LUnlrcnOte
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_SCRYPT: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MIGTME8GCSqGSIb3DQEFDTBCMCEGCSsGAQQB2kcECzAUBAgS1uVptth4twICQAAC
AQgCAQEwHQYJYIZIAWUDBAEqBBAc6y+C030BkyTJDA7p2FR4BED4zcUQAxpZUJHs
iEHfCjC0h+ODIRBjm1lNMEKDc+Ocwe2yeXH1vestoES8boMEx3Kx7Hp8wyMl+F9+
l70pSmJZ
-----END ENCRYPTED PRIVATE KEY-----
"#;

    // MD2-based PBES1 fixtures were generated with an RFC 1319 MD2
    // implementation for PBKDF1 and OpenSSL's raw DES-CBC/RC2-64-CBC for the
    // payload, since OpenSSL 3 no longer provides MD2.
    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD2_DES: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFcwGwYJKoZIhvcNAQUBMA4ECG1kMmRlczAxAgIIAAQ42LTaGLX7y3u1j5XQKOqw
SAVPzlrNMX7DJ6964ym0VXCObez7+QQLdZUoDSTNkJ0Y09grXXpvE9E=
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD2_RC2: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFcwGwYJKoZIhvcNAQUEMA4ECG1kMnJjMjAxAgIIAAQ4VIYPZ/mMTj2Z7QnjubU3
Hd3yvHEw7fxj6O4EieRbWZf5LRZBKMk/3S9ei3EhsgpXWPWOEjr8YJ0=
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD5_DES: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFcwGwYJKoZIhvcNAQUDMA4ECDRlQKK8EsldAgIIAAQ4u2wc8f7p0qSYCt3bjlWH
qvrtDnQ7IcOkHqKks7JsFkGQkcXjPGcMS0S+VF9iDrTbHtwpqgyPZNU=
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_DES: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFcwGwYJKoZIhvcNAQUKMA4ECBZRJlRvyvpnAgIIAAQ4FU60nQsy3XMTNFyqoYJ4
SnikQjYb+xMqpqCYswOJieAX5MqwRD6Ar1eHdPIidX8AfvGm+b8N9bY=
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD5_RC2: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFcwGwYJKoZIhvcNAQUGMA4ECMVUPWTQq/j7AgIIAAQ43C9RoeBrwgLkXGzRwzpr
YH5Q4Y//SKAKB12nqrH1fSqWNazcBb9UxGiC4xsWyIDY2Udlmvu6IMY=
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC2: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFcwGwYJKoZIhvcNAQULMA4ECNCh7nL5fHF7AgIIAAQ4QxgJg4bXruaKjLN/Mhf5
0FYECDbs45LlR3MLY11Bx6JZjI/xquHcj4vgjNAQUM062ObRUFr/aFw=
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_3DES: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFgwHAYKKoZIhvcNAQwBAzAOBAi0uj9H9s6BbAICCAAEOLUx321kv3sZpvs3HspX
FXzDZwo8zFx0RCKI8ReFjabsmovD3bUhiRtwEDTLLryBYZUoBga+j3bW
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_2DES: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFgwHAYKKoZIhvcNAQwBBDAOBAgoqyHswidVlgICCAAEOAmlQ4/qR4Qhb+w9RMaL
pZAzkCVmTtMPFQEEkl1q/M3JcOf8uJVXhTpC3rJofAXYINLAXXKF7b4h
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC2_128: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFgwHAYKKoZIhvcNAQwBBTAOBAhJ6i1Y/nFybwICCAAEOIZbtPU6XEuqyue66YTI
kA0PxAqQhH/q9GCvd9E6oJ0ypGYkzrLhTEB1TQwim3RpTKknUFzhIVlE
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC2_40: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFgwHAYKKoZIhvcNAQwBBjAOBAjAaDnVwGWVJgICCAAEOAX6PEq/z5MTml/RiCPc
qCfqONZkStByt7G9wzE0WPRKSKfYCCHby87pafRzHJYYHZBtpX2+b4Nr
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC4_128: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFAwHAYKKoZIhvcNAQwBATAOBAh4Egz873Ll6QICCAAEMBNyqy14oLCj5PgaXJi8
xIaJCyc4nV8USf39enSAPX0foAYVlMs4knMwa26/KLjh6Q==
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC4_40: &str = r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MFAwHAYKKoZIhvcNAQwBAjAOBAiLYIXx8mNTNQICCAAEMLTR/Wz48noykZW+tSBt
qSLa67TAluaudTwEX4xB21xlHlYL2Vr3UNTZygD+g/ykJA==
-----END ENCRYPTED PRIVATE KEY-----
"#;

    const TEST_ED25519_PKCS8_PLAIN: &str = r#"-----BEGIN PRIVATE KEY-----
MC4CAQAwBQYDK2VwBCIEIND23LMexciQ2zaE0Khz4ezB2f0ppC8cy2ZDUoa/b1no
-----END PRIVATE KEY-----
"#;

    const TEST_RSA_PKCS8_PLAIN: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQDBX2HUg7c/rp/d
FXzY5OktXPHRSdsASArZjJhjZsHj7JdGugkUIiddjMnCT/Vbj8n4xNCwVObZ5lsa
GoO/4dQ4zunyt2hxtQrs64tUpSmZ970VvitV5BiiRlTcK0y4kwuI8RFgupcESOIb
oEnDe/lF17+XCVzCAuX0Y2PArordAEeebjPr+FNKsr+ACCueMMz8AZdYFNV/hWOR
NdUPwNaoCpr+UeDMJlWy9EbPSHClJ8O8wy/AwZsXrnOhe5kPewEPMOh7ivQ/memf
Szg+uuNOlXfIjhudMpjdNtR+/8FhSmFXxUsAaM77xeOXyaQsdo64tZoHYZ+yE9kx
SOIJju2PAgMBAAECggEAAleFeuPl4VhCW/r8vWNRIAYEpBxVxSdnAW+ukGGegbdy
gfffahMbaldTdQF8slFHyM+Yl9Iam5/3d+KQHul9JWHIIb+vFm8MkblgJ7QtkICy
FXEHDrq89TyOnleXgPkmH7a/sNROeOeDD+kwi4Gh9ekUSzl6gJtolCQFNMB7mQwr
tTMkfOKYgEpal8ZEVy9iPukEIJRgMaXStlHKXImJ8PNIoKZmyct4G1OgZxBe/chV
4DU0gDZUYFuXGGZ62/tx1cO5nm1T8Ui8tsGrQmjKGs7tL2uhuHES9UaXxJLgO3M1
/pujwvyaxbEED3r02K6E+cw0ioky6A+W3f6Whn8OiQKBgQDz7tHQdtADvPJ8ORHr
dLckMkbgH9XzoXJ44lkJwr+bELZgajVZUo43QnhSFpw1Y9bq122CnVqIdSVDvTNe
sjxoTeaA6yu8BfBADs81nKgrciwwedh5fTiwHRsHoGbD14gAQeN4q0KvxFSqMGCt
qBqp66jbooMqThVJWtQXorhgOQKBgQDK8EOQovak3rkbmHsRWDxVo54P4yiacxT2
LxqAjzCe79uz6EC0sj735a86+UD4FcOnFOpdTdbN59xJ2/f19zlNLlJw7txwgS0p
nWQ75BTPaDjmTfZSVkswd54PY1dJfOiFdj77IBoavArVUi5yEd5HM9EwuJ6lfopw
O+jViM6sBwKBgBlVFekGTbf1qWEJNDk1l8dkiUPBSqDQhWjUaNbAqNFbvPTqUrwB
/M70UjaELpjE047z7GWCHeLJ96K/RVRyQh+651NAGPyfyUF9yDsTF8vbQYePP9Hu
FTME8sep+sIf4fnU3eCsOHK0eu5ps8CVEp/O32xfxitgjIlfq2MA/RDRAoGBAKXZ
Gu5+L+FnX5Hs2E7BdHVshMVpGIq4mB3lOtxrqQmK7lsl6JODxDAllkI052KXrtDC
KBJehbi6zu3RheCOzVaFD7zZiG+tMfJ7fSnw6QzjmPSmLDL38PTIHPVoczJMkV5Y
13m1r3+/w364bdqtPaGk+EW/629Gbe7xFwRDjNtLAoGBALnTozXddp5QhLhirizW
uqdoh17hsZ3ortdwe4KBZDm84kUWH8mAg41eHRUInkqALAh6sJE9RTLeZhnScQ6I
fc/pnKIB11rU8lGd+BgMhZI1cKXFt7eK+vL2wT2zwbYbXcQ7w4tCyDqSVGaokm70
f5BKZrRSCCnV9aTHSNvYFJki
-----END PRIVATE KEY-----
"#;

    const TEST_EC_PKCS8_PLAIN: &str = r#"-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg/YSJyEkNxX1Juuqg
mGXsFfStA4EK0zzZ28Y/Z6LLfzihRANCAAQnBg2TqXsc322kIh+trfBneYIprfyG
KDI6K54qI+3X05qKm36P2YME6yQK3zCI7/HrNq6+7ZiJPoWBJfEpKLNZ
-----END PRIVATE KEY-----
"#;

    fn temp_key_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("npp-sftp-key-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_temp_key(dir: &Path, name: &str, contents: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn loads_unencrypted_openssh_private_keys() {
        let dir = temp_key_dir("unencrypted");
        let ed25519 = write_temp_key(&dir, "id_ed25519", TEST_ED25519_KEY);
        let ecdsa = write_temp_key(&dir, "id_ecdsa", TEST_ECDSA_KEY);
        let rsa = write_temp_key(&dir, "id_rsa", TEST_RSA_KEY);

        let key = load_client_key(ed25519.to_str().unwrap(), None).unwrap();
        assert_eq!(key.algorithm(), Algorithm::Ed25519);

        let key = load_client_key(ecdsa.to_str().unwrap(), None).unwrap();
        assert!(matches!(
            key.algorithm(),
            Algorithm::Ecdsa {
                curve: russh::keys::EcdsaCurve::NistP256
            }
        ));

        let key = load_client_key(rsa.to_str().unwrap(), None).unwrap();
        assert!(key.algorithm().is_rsa());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requires_passphrase_for_encrypted_private_keys_with_a_clear_error() {
        let dir = temp_key_dir("encrypted");
        let encrypted = write_temp_key(&dir, "id_encrypted", TEST_ENCRYPTED_KEY);
        let error = load_client_key(encrypted.to_str().unwrap(), None).unwrap_err();
        assert!(error.contains("passphrase-protected"), "{error}");
        assert!(error.contains("passphrase"), "{error}");
        // An explicitly empty passphrase behaves like no passphrase.
        let error = load_client_key(encrypted.to_str().unwrap(), Some("")).unwrap_err();
        assert!(error.contains("passphrase-protected"), "{error}");
        assert!(!error.contains("testpass"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decrypts_passphrase_protected_openssh_key() {
        let dir = temp_key_dir("decrypt");
        let encrypted = write_temp_key(&dir, "id_encrypted", TEST_ENCRYPTED_KEY);
        let key = load_client_key(encrypted.to_str().unwrap(), Some("testpass")).unwrap();
        assert_eq!(key.algorithm(), Algorithm::Ed25519);
        // A passphrase on an unencrypted key is ignored, not an error.
        let plain = write_temp_key(&dir, "id_ed25519", TEST_ED25519_KEY);
        let key = load_client_key(plain.to_str().unwrap(), Some("ignored")).unwrap();
        assert_eq!(key.algorithm(), Algorithm::Ed25519);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_wrong_passphrase_without_leaking_it() {
        let dir = temp_key_dir("wrong-passphrase");
        let encrypted = write_temp_key(&dir, "id_encrypted", TEST_ENCRYPTED_KEY);
        let error =
            load_client_key(encrypted.to_str().unwrap(), Some("wrong-secret-phrase")).unwrap_err();
        assert!(error.contains("Failed to decrypt key file"), "{error}");
        assert!(error.contains("wrong passphrase"), "{error}");
        assert!(!error.contains("wrong-secret-phrase"), "{error}");
        assert!(!error.contains("testpass"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decrypts_legacy_encrypted_pem_private_keys() {
        let dir = temp_key_dir("legacy-pem");
        let rsa = write_temp_key(&dir, "rsa_aes256.pem", TEST_RSA_PEM_ENCRYPTED_AES256);
        let ec256 = write_temp_key(&dir, "ec_aes128.pem", TEST_EC_PEM_ENCRYPTED_AES128);
        let ec384 = write_temp_key(&dir, "ec_des3.pem", TEST_EC384_PEM_ENCRYPTED_DES3);

        let key = load_client_key(rsa.to_str().unwrap(), Some("testpass")).unwrap();
        assert!(key.algorithm().is_rsa());

        let key = load_client_key(ec256.to_str().unwrap(), Some("testpass")).unwrap();
        assert!(matches!(
            key.algorithm(),
            Algorithm::Ecdsa {
                curve: russh::keys::EcdsaCurve::NistP256
            }
        ));

        let key = load_client_key(ec384.to_str().unwrap(), Some("testpass")).unwrap();
        assert!(matches!(
            key.algorithm(),
            Algorithm::Ecdsa {
                curve: russh::keys::EcdsaCurve::NistP384
            }
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decrypts_legacy_des_and_rc2_pem_private_keys() {
        let dir = temp_key_dir("legacy-pem-des-rc2");
        let fixtures = [
            ("ec_des.pem", TEST_EC_PEM_ENCRYPTED_DES),
            ("ec_rc2.pem", TEST_EC_PEM_ENCRYPTED_RC2),
            ("ec_rc2_40.pem", TEST_EC_PEM_ENCRYPTED_RC2_40),
            ("ec_rc2_64.pem", TEST_EC_PEM_ENCRYPTED_RC2_64),
        ];
        for (name, fixture) in fixtures {
            let path = write_temp_key(&dir, name, fixture);
            let key = load_client_key(path.to_str().unwrap(), Some("testpass")).unwrap();
            assert!(
                matches!(
                    key.algorithm(),
                    Algorithm::Ecdsa {
                        curve: russh::keys::EcdsaCurve::NistP256
                    }
                ),
                "{name}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decrypts_encrypted_pkcs8_pem_private_keys() {
        let dir = temp_key_dir("pkcs8-encrypted");
        let fixtures = [
            ("pbkdf2_sha256.pem", TEST_ED25519_PKCS8_ENCRYPTED),
            ("pbkdf2_sha1.pem", TEST_ED25519_PKCS8_ENCRYPTED_SHA1),
            ("scrypt.pem", TEST_ED25519_PKCS8_ENCRYPTED_SCRYPT),
        ];
        for (name, fixture) in fixtures {
            let path = write_temp_key(&dir, name, fixture);
            let key = load_client_key(path.to_str().unwrap(), Some("testpass")).unwrap();
            assert_eq!(key.algorithm(), Algorithm::Ed25519);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decrypts_pbes1_and_pkcs12_encrypted_pkcs8_private_keys() {
        let dir = temp_key_dir("pkcs8-pbes1");
        let pbes1 = [
            ("md2_des.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD2_DES),
            ("md2_rc2.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD2_RC2),
            ("md5_des.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD5_DES),
            ("sha1_des.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_DES),
            ("md5_rc2.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD5_RC2),
            ("sha1_rc2.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC2),
        ];
        for (name, fixture) in pbes1 {
            let path = write_temp_key(&dir, name, fixture);
            let key = load_client_key(path.to_str().unwrap(), Some("testpass")).unwrap();
            assert_eq!(key.algorithm(), Algorithm::Ed25519, "{name}");
        }
        let pkcs12 = [
            ("sha1_3des.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_3DES),
            ("sha1_2des.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_2DES),
            (
                "sha1_rc2_128.pem",
                TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC2_128,
            ),
            (
                "sha1_rc2_40.pem",
                TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC2_40,
            ),
            (
                "sha1_rc4_128.pem",
                TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC4_128,
            ),
            (
                "sha1_rc4_40.pem",
                TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC4_40,
            ),
        ];
        for (name, fixture) in pkcs12 {
            let path = write_temp_key(&dir, name, fixture);
            let key = load_client_key(path.to_str().unwrap(), Some("testpass")).unwrap();
            assert_eq!(key.algorithm(), Algorithm::Ed25519, "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_unencrypted_pkcs8_pem_private_keys() {
        let dir = temp_key_dir("pkcs8-plain");
        let ed = write_temp_key(&dir, "ed.pem", TEST_ED25519_PKCS8_PLAIN);
        let rsa = write_temp_key(&dir, "rsa.pem", TEST_RSA_PKCS8_PLAIN);
        let ec = write_temp_key(&dir, "ec.pem", TEST_EC_PKCS8_PLAIN);

        let key = load_client_key(ed.to_str().unwrap(), None).unwrap();
        assert_eq!(key.algorithm(), Algorithm::Ed25519);
        let key = load_client_key(rsa.to_str().unwrap(), None).unwrap();
        assert!(key.algorithm().is_rsa());
        let key = load_client_key(ec.to_str().unwrap(), None).unwrap();
        assert!(matches!(
            key.algorithm(),
            Algorithm::Ecdsa {
                curve: russh::keys::EcdsaCurve::NistP256
            }
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decodes_pem_and_pkcs8_keys_directly() {
        let path = Path::new("key.pem");
        let key = load_pem_key(path, TEST_ED25519_PKCS8_PLAIN, None)
            .unwrap()
            .unwrap();
        assert_eq!(key.algorithm(), Algorithm::Ed25519);
        let key = load_pem_key(path, TEST_RSA_PKCS8_PLAIN, None)
            .unwrap()
            .unwrap();
        assert!(key.algorithm().is_rsa());
        let key = load_pem_key(path, TEST_EC_PKCS8_PLAIN, None)
            .unwrap()
            .unwrap();
        assert!(matches!(
            key.algorithm(),
            Algorithm::Ecdsa {
                curve: russh::keys::EcdsaCurve::NistP256
            }
        ));
        let key = load_pem_key(path, TEST_RSA_PEM_ENCRYPTED_AES256, Some("testpass"))
            .unwrap()
            .unwrap();
        assert!(key.algorithm().is_rsa());
        assert!(load_pem_key(path, "not a PEM key", None).unwrap().is_none());
    }

    #[test]
    fn requires_passphrase_for_encrypted_pem_keys_without_leaking_it() {
        let dir = temp_key_dir("pem-missing-passphrase");
        let legacy = write_temp_key(&dir, "rsa.pem", TEST_RSA_PEM_ENCRYPTED_AES256);
        let legacy_des = write_temp_key(&dir, "des.pem", TEST_EC_PEM_ENCRYPTED_DES);
        let legacy_rc2 = write_temp_key(&dir, "rc2.pem", TEST_EC_PEM_ENCRYPTED_RC2);
        let pkcs8 = write_temp_key(&dir, "ed.pem", TEST_ED25519_PKCS8_ENCRYPTED);
        let pbes1 = write_temp_key(&dir, "pbes1.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD5_DES);
        let pbes1_md2 = write_temp_key(
            &dir,
            "pbes1_md2.pem",
            TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD2_DES,
        );
        let pkcs12 = write_temp_key(
            &dir,
            "pkcs12.pem",
            TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_3DES,
        );
        let pkcs12_rc4 = write_temp_key(
            &dir,
            "pkcs12_rc4.pem",
            TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC4_128,
        );
        for path in [
            &legacy,
            &legacy_des,
            &legacy_rc2,
            &pkcs8,
            &pbes1,
            &pbes1_md2,
            &pkcs12,
            &pkcs12_rc4,
        ] {
            for passphrase in [None, Some("")] {
                let error = load_client_key(path.to_str().unwrap(), passphrase).unwrap_err();
                assert!(error.contains("passphrase-protected"), "{error}");
                assert!(error.contains("passphrase"), "{error}");
                assert!(!error.contains("testpass"), "{error}");
                assert!(!error.contains("super-secret"), "{error}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_wrong_passphrase_for_encrypted_pem_without_leaking_it() {
        let dir = temp_key_dir("pem-wrong-passphrase");
        let legacy = write_temp_key(&dir, "rsa.pem", TEST_RSA_PEM_ENCRYPTED_AES256);
        let legacy_des = write_temp_key(&dir, "des.pem", TEST_EC_PEM_ENCRYPTED_DES);
        let legacy_rc2 = write_temp_key(&dir, "rc2.pem", TEST_EC_PEM_ENCRYPTED_RC2);
        let pkcs8 = write_temp_key(&dir, "ed.pem", TEST_ED25519_PKCS8_ENCRYPTED);
        let pbes1 = write_temp_key(&dir, "pbes1.pem", TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD5_DES);
        let pbes1_md2 = write_temp_key(
            &dir,
            "pbes1_md2.pem",
            TEST_ED25519_PKCS8_ENCRYPTED_PBE_MD2_DES,
        );
        let pkcs12 = write_temp_key(
            &dir,
            "pkcs12.pem",
            TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_3DES,
        );
        let pkcs12_rc4 = write_temp_key(
            &dir,
            "pkcs12_rc4.pem",
            TEST_ED25519_PKCS8_ENCRYPTED_PBE_SHA1_RC4_128,
        );
        for path in [
            &legacy,
            &legacy_des,
            &legacy_rc2,
            &pkcs8,
            &pbes1,
            &pbes1_md2,
            &pkcs12,
            &pkcs12_rc4,
        ] {
            let error =
                load_client_key(path.to_str().unwrap(), Some("wrong-secret-phrase")).unwrap_err();
            assert!(error.contains("Failed to decrypt key file"), "{error}");
            assert!(error.contains("wrong passphrase"), "{error}");
            assert!(!error.contains("wrong-secret-phrase"), "{error}");
            assert!(!error.contains("testpass"), "{error}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_and_unsupported_pem_private_keys() {
        let dir = temp_key_dir("pem-invalid");
        let cases = [
            (
                "missing_dek_info.pem",
                r#"-----BEGIN RSA PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED

AAAA
-----END RSA PRIVATE KEY-----
"#,
                "missing the DEK-Info header",
            ),
            (
                "unsupported_cipher.pem",
                r#"-----BEGIN RSA PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: CAMELLIA-128-CBC,0011223344556677

AAAA
-----END RSA PRIVATE KEY-----
"#,
                "unsupported encrypted PEM cipher",
            ),
            (
                "bad_iv.pem",
                r#"-----BEGIN RSA PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-128-CBC,0011

AAAA
-----END RSA PRIVATE KEY-----
"#,
                "invalid PEM DEK-Info IV",
            ),
            (
                "bad_proc_type.pem",
                r#"-----BEGIN RSA PRIVATE KEY-----
Proc-Type: 4,MIC-ONLY
DEK-Info: AES-128-CBC,00112233445566778899aabbccddeeff

AAAA
-----END RSA PRIVATE KEY-----
"#,
                "Proc-Type",
            ),
            (
                "bad_base64.pem",
                r#"-----BEGIN RSA PRIVATE KEY-----
!!!!
-----END RSA PRIVATE KEY-----
"#,
                "not valid base64",
            ),
            (
                "missing_end.pem",
                r#"-----BEGIN PRIVATE KEY-----
AAAA
"#,
                "missing its end marker",
            ),
            (
                "unsupported_label.pem",
                r#"-----BEGIN CERTIFICATE-----
AAAA
-----END CERTIFICATE-----
"#,
                "unsupported PEM private key label",
            ),
            (
                "invalid_encrypted_pkcs8.pem",
                r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
AAAA
-----END ENCRYPTED PRIVATE KEY-----
"#,
                "invalid encrypted PKCS#8 private key",
            ),
            (
                "unsupported_pbes1_oid.pem",
                r#"-----BEGIN ENCRYPTED PRIVATE KEY-----
MBEwCwYJKoZIhvcNAQUCBAIAAA==
-----END ENCRYPTED PRIVATE KEY-----
"#,
                "unsupported encrypted PKCS#8 algorithm (1.2.840.113549.1.5.2)",
            ),
            (
                "invalid_pkcs8.pem",
                r#"-----BEGIN PRIVATE KEY-----
AAAA
-----END PRIVATE KEY-----
"#,
                "invalid private key data",
            ),
        ];
        for (name, contents, expected) in cases {
            let path = write_temp_key(&dir, name, contents);
            let error = load_client_key(path.to_str().unwrap(), Some("super-secret-passphrase"))
                .unwrap_err();
            assert!(error.contains(expected), "{name}: {error}");
            assert!(
                !error.contains("super-secret-passphrase"),
                "{name}: {error}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn connect_rejects_wrong_pem_passphrase_before_network_without_leaking_secrets() {
        let dir = temp_key_dir("connect-pem-encrypted");
        let encrypted = write_temp_key(&dir, "rsa.pem", TEST_RSA_PEM_ENCRYPTED_AES256);
        let conn = RemoteConnection {
            name: "encrypted-pem-key".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1,
            username: "alice".to_string(),
            password: "super-secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "sftp".to_string(),
            key_path: encrypted.to_str().unwrap().to_string(),
            key_passphrase: "wrong-secret-phrase".to_string(),
            use_ssh_agent: false,
            ..RemoteConnection::default()
        };
        let error = match SftpSession::connect(&conn) {
            Ok(_) => panic!("connect must fail before opening a network connection"),
            Err(error) => error,
        };
        assert!(error.contains("Failed to decrypt key file"), "{error}");
        assert!(!error.contains("wrong-secret-phrase"), "{error}");
        assert!(!error.contains("super-secret-password"), "{error}");
        assert!(!error.contains("testpass"), "{error}");

        let no_passphrase = RemoteConnection {
            key_passphrase: String::new(),
            ..conn
        };
        let error = match SftpSession::connect(&no_passphrase) {
            Ok(_) => panic!("connect must fail before opening a network connection"),
            Err(error) => error,
        };
        assert!(error.contains("passphrase-protected"), "{error}");
        assert!(!error.contains("super-secret-password"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_missing_directory_and_invalid_key_files() {
        let dir = temp_key_dir("invalid");
        let missing = dir.join("missing_key");
        let error = load_client_key(missing.to_str().unwrap(), None).unwrap_err();
        assert!(error.contains("Key file not found"), "{error}");

        let error = load_client_key(dir.to_str().unwrap(), None).unwrap_err();
        assert!(error.contains("not a regular file"), "{error}");

        let invalid = write_temp_key(&dir, "not_a_key", "not a private key\n");
        let error = load_client_key(invalid.to_str().unwrap(), None).unwrap_err();
        assert!(error.contains("Failed to load key file"), "{error}");

        for bad in ["", "  ", "/tmp/key\0", "/tmp/key\nname", "/tmp/keys/"] {
            let error = load_client_key(bad, None).unwrap_err();
            assert!(!error.is_empty());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expands_tilde_in_key_paths() {
        let home = Path::new("home-root");
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            expand_tilde_path(&format!("~{sep}.ssh{sep}id_ed25519"), Some(home)).unwrap(),
            home.join(".ssh").join("id_ed25519")
        );
        assert_eq!(expand_tilde_path("~", Some(home)).unwrap(), home);
        assert!(expand_tilde_path("~/.ssh/id_ed25519", None).is_err());
        assert_eq!(
            expand_tilde_path("/abs/id_ed25519", None).unwrap(),
            PathBuf::from("/abs/id_ed25519")
        );
        assert_eq!(
            expand_tilde_path("relative/id_ed25519", None).unwrap(),
            PathBuf::from("relative/id_ed25519")
        );
    }

    #[test]
    fn connect_rejects_invalid_key_before_network_without_leaking_password() {
        let dir = temp_key_dir("connect");
        let missing = dir.join("missing_key");
        let conn = RemoteConnection {
            name: "bad-key".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1,
            username: "alice".to_string(),
            password: "super-secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "sftp".to_string(),
            key_path: missing.to_str().unwrap().to_string(),
            key_passphrase: String::new(),
            use_ssh_agent: true,
            ..RemoteConnection::default()
        };
        let error = match SftpSession::connect(&conn) {
            Ok(_) => panic!("connect must fail before opening a network connection"),
            Err(error) => error,
        };
        assert!(error.contains("Key file not found"), "{error}");
        assert!(!error.contains("super-secret-password"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn connect_rejects_wrong_key_passphrase_before_network_without_leaking_secrets() {
        let dir = temp_key_dir("connect-encrypted");
        let encrypted = write_temp_key(&dir, "id_encrypted", TEST_ENCRYPTED_KEY);
        let conn = RemoteConnection {
            name: "encrypted-key".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1,
            username: "alice".to_string(),
            password: "super-secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "sftp".to_string(),
            key_path: encrypted.to_str().unwrap().to_string(),
            key_passphrase: "wrong-secret-phrase".to_string(),
            use_ssh_agent: false,
            ..RemoteConnection::default()
        };
        let error = match SftpSession::connect(&conn) {
            Ok(_) => panic!("connect must fail before opening a network connection"),
            Err(error) => error,
        };
        assert!(error.contains("Failed to decrypt key file"), "{error}");
        assert!(!error.contains("wrong-secret-phrase"), "{error}");
        assert!(!error.contains("super-secret-password"), "{error}");
        assert!(!error.contains("testpass"), "{error}");

        // A missing passphrase is rejected clearly before any network I/O.
        let no_passphrase = RemoteConnection {
            key_passphrase: String::new(),
            ..conn
        };
        let error = match SftpSession::connect(&no_passphrase) {
            Ok(_) => panic!("connect must fail before opening a network connection"),
            Err(error) => error,
        };
        assert!(error.contains("passphrase-protected"), "{error}");
        assert!(!error.contains("super-secret-password"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn selects_sftp_authentication_method_with_key_file_precedence() {
        assert_eq!(select_sftp_auth_method("", false), SftpAuthMethod::Password);
        assert_eq!(select_sftp_auth_method("", true), SftpAuthMethod::Agent);
        assert_eq!(
            select_sftp_auth_method("/home/u/.ssh/id_ed25519", true),
            SftpAuthMethod::PrivateKey
        );
        assert_eq!(
            select_sftp_auth_method("/home/u/.ssh/id_ed25519", false),
            SftpAuthMethod::PrivateKey
        );
    }

    #[test]
    fn agent_rsa_hash_policy_never_selects_legacy_sha1() {
        assert_eq!(
            choose_agent_rsa_hash(Some(Some(HashAlg::Sha512))),
            AgentRsaHash::Sha2(HashAlg::Sha512)
        );
        assert_eq!(
            choose_agent_rsa_hash(Some(Some(HashAlg::Sha256))),
            AgentRsaHash::Sha2(HashAlg::Sha256)
        );
        assert_eq!(choose_agent_rsa_hash(Some(None)), AgentRsaHash::LegacyOnly);
        assert_eq!(
            choose_agent_rsa_hash(None),
            AgentRsaHash::Sha2(HashAlg::Sha256)
        );
    }

    #[test]
    fn bounded_windows_agent_step_times_out_and_maps_errors() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let ok = run_bounded_agent_step(
                Duration::from_secs(1),
                "timed out".to_string(),
                async { Ok::<u8, String>(7) },
                |error| error,
            )
            .await;
            assert_eq!(ok.unwrap(), 7);

            let error = run_bounded_agent_step(
                Duration::from_secs(1),
                "timed out".to_string(),
                async { Err::<u8, String>("pipe is busy".to_string()) },
                |error| format!("connect failed: {error}"),
            )
            .await
            .unwrap_err();
            assert_eq!(error, "connect failed: pipe is busy");

            // A pending future (for example russh's ERROR_PIPE_BUSY retry
            // loop) is cancelled on timeout and reported as a plain detail so
            // the Windows resolver can try Pageant next.
            let pending = std::future::pending::<Result<u8, String>>();
            let error = run_bounded_agent_step(
                Duration::from_millis(10),
                "cannot connect: timed out waiting for the named pipe".to_string(),
                pending,
                |error| format!("unexpected error: {error}"),
            )
            .await
            .unwrap_err();
            assert_eq!(
                error,
                "cannot connect: timed out waiting for the named pipe"
            );
        });
    }

    #[test]
    fn windows_agent_failure_including_timeout_falls_back_to_pageant() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            // OpenSSH pipe step times out: its timeout detail is treated as a
            // primary failure and the Pageant result is returned.
            let connected = connect_agent_with_fallback(
                async {
                    run_bounded_agent_step(
                        Duration::from_millis(10),
                        "cannot connect to the Windows OpenSSH ssh-agent: timed out waiting for the named pipe"
                            .to_string(),
                        std::future::pending::<Result<&str, String>>(),
                        |error| error,
                    )
                    .await
                },
                async { Ok::<&str, String>("pageant-connected") },
                windows_agent_unavailable_error,
            )
            .await
            .unwrap();
            assert_eq!(connected, "pageant-connected");

            // A primary success skips the fallback even if it would fail.
            let connected = connect_agent_with_fallback(
                async { Ok::<&str, String>("openssh-connected") },
                async { Err::<&str, String>("pageant must not be tried".to_string()) },
                windows_agent_unavailable_error,
            )
            .await
            .unwrap();
            assert_eq!(connected, "openssh-connected");

            // When both sources fail, the combined error keeps both details.
            let error = connect_agent_with_fallback(
                async {
                    Err::<&str, String>(
                        "cannot connect ... timed out after 5s waiting for the named pipe"
                            .to_string(),
                    )
                },
                async {
                    Err::<&str, String>(
                        "cannot connect to Pageant: timed out after 5s waiting for Pageant to accept a connection (start Pageant and load a key)"
                            .to_string(),
                    )
                },
                windows_agent_unavailable_error,
            )
            .await
            .unwrap_err();
            assert!(
                error
                    .contains("SSH agent authentication failed: no usable Windows SSH agent found"),
                "{error}"
            );
            assert!(
                error.contains("timed out after 5s waiting for the named pipe"),
                "{error}"
            );
            assert!(
                error.contains("Pageant: cannot connect to Pageant"),
                "{error}"
            );
        });
    }

    #[cfg(unix)]
    struct EnvGuard {
        key: &'static str,
        previous: Option<std::ffi::OsString>,
    }

    #[cfg(unix)]
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            unsafe {
                match self.previous.take() {
                    Some(value) => std::env::set_var(self.key, value),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn agent_socket_path_requires_ssh_auth_sock() {
        let missing = ssh_agent_socket_path(None).unwrap_err();
        assert!(missing.contains("SSH_AUTH_SOCK is not set"), "{missing}");
        let empty = ssh_agent_socket_path(Some(std::ffi::OsStr::new(""))).unwrap_err();
        assert!(empty.contains("SSH_AUTH_SOCK is empty"), "{empty}");
        assert_eq!(
            ssh_agent_socket_path(Some(std::ffi::OsStr::new("/tmp/agent.sock"))).unwrap(),
            PathBuf::from("/tmp/agent.sock")
        );
    }

    #[cfg(unix)]
    #[test]
    fn connect_with_missing_agent_fails_before_network_without_leaking_password() {
        let dir = temp_key_dir("agent-connect");
        let missing = dir.join("missing.sock");
        let _guard = EnvGuard {
            key: "SSH_AUTH_SOCK",
            previous: std::env::var_os("SSH_AUTH_SOCK"),
        };
        let conn = RemoteConnection {
            name: "agent".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1,
            username: "alice".to_string(),
            password: "super-secret-password".to_string(),
            remote_dir: "/".to_string(),
            protocol: "sftp".to_string(),
            key_path: String::new(),
            key_passphrase: String::new(),
            use_ssh_agent: true,
            ..RemoteConnection::default()
        };

        unsafe {
            std::env::remove_var("SSH_AUTH_SOCK");
        }
        let error = match SftpSession::connect(&conn) {
            Ok(_) => panic!("connect without SSH_AUTH_SOCK must fail before networking"),
            Err(error) => error,
        };
        assert!(error.contains("SSH_AUTH_SOCK is not set"), "{error}");
        assert!(!error.contains("super-secret-password"), "{error}");

        unsafe {
            std::env::set_var("SSH_AUTH_SOCK", &missing);
        }
        let error = match SftpSession::connect(&conn) {
            Ok(_) => panic!("connect with a missing agent socket must fail before networking"),
            Err(error) => error,
        };
        assert!(error.contains("socket not found"), "{error}");
        assert!(!error.contains("super-secret-password"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn agent_with_no_identities_is_rejected_clearly() {
        use std::io::{Read as _, Write as _};
        use std::os::unix::net::UnixListener;

        let dir = temp_key_dir("agent-empty");
        let socket = dir.join("agent.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut len = [0u8; 4];
            stream.read_exact(&mut len).unwrap();
            let len = u32::from_be_bytes(len) as usize;
            let mut request = vec![0u8; len];
            stream.read_exact(&mut request).unwrap();
            // SSH_AGENT_IDENTITIES_ANSWER (12) with zero identities.
            stream.write_all(&[0, 0, 0, 5, 12, 0, 0, 0, 0]).unwrap();
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = runtime.block_on(async {
            let mut agent = connect_agent_socket(&socket).await.unwrap();
            match request_agent_identities(&mut agent).await {
                Ok(identities) => panic!("expected no-identities error, got {identities:?}"),
                Err(error) => error,
            }
        });
        server.join().unwrap();
        assert!(error.contains("no identities"), "{error}");
        assert!(error.contains("ssh-add"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn test_private_key(contents: &str) -> PrivateKey {
        PrivateKey::from_openssh(contents).unwrap()
    }

    fn build_test_certificate(
        signer: &PrivateKey,
        subject: &PrivateKey,
        cert_type: CertType,
        principals: &[&str],
        valid_after: u64,
        valid_before: u64,
        critical: Option<(&str, &str)>,
    ) -> Certificate {
        let mut builder = russh::keys::ssh_key::certificate::Builder::new(
            vec![9u8; 16],
            subject.public_key().key_data().clone(),
            valid_after,
            valid_before,
        )
        .unwrap();
        builder.cert_type(cert_type).unwrap();
        if principals.is_empty() {
            builder.all_principals_valid().unwrap();
        } else {
            for principal in principals {
                builder.valid_principal(*principal).unwrap();
            }
        }
        if let Some((name, data)) = critical {
            builder.critical_option(name, data).unwrap();
        }
        builder.sign(signer).unwrap()
    }

    fn certificate_authority_line(hosts: &str, ca_key: &PrivateKey) -> String {
        format!(
            "@cert-authority {hosts} {}\n",
            ca_key.public_key().to_openssh().unwrap()
        )
    }

    #[test]
    fn validates_host_certificates_against_cert_authority_entries() {
        let ca_key = test_private_key(TEST_ED25519_KEY);
        let host_key = test_private_key(TEST_ECDSA_KEY);
        let certificate = build_test_certificate(
            &ca_key,
            &host_key,
            CertType::Host,
            &["example.test"],
            100,
            200,
            None,
        );
        let path = temp_known_hosts(
            "cert-authority-ok",
            &certificate_authority_line("example.test", &ca_key),
        );
        validate_host_certificate_at("example.test", 22, &certificate, &path, 150).unwrap();
        validate_host_certificate_at("example.test", 22, &certificate, &path, 100).unwrap();
        assert!(
            validate_host_certificate_at("example.test", 22, &certificate, &path, 200).is_err()
        );
        assert!(validate_host_certificate_at("other.test", 22, &certificate, &path, 150).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // Non-default ports match bracketed host patterns.
        let path = temp_known_hosts(
            "cert-authority-port",
            &certificate_authority_line("[example.test]:2222", &ca_key),
        );
        validate_host_certificate_at("example.test", 2222, &certificate, &path, 150).unwrap();
        assert!(
            validate_host_certificate_at("example.test", 22, &certificate, &path, 150).is_err()
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // Wildcards and negations match hostnames.
        let path = temp_known_hosts(
            "cert-authority-wildcard",
            &certificate_authority_line("*.example.test,!bad.example.test", &ca_key),
        );
        validate_host_certificate_at("example.test", 22, &certificate, &path, 150)
            .expect_err("dot in hostname does not match *.example.test");
        let wildcard_certificate = build_test_certificate(
            &ca_key,
            &host_key,
            CertType::Host,
            &["good.example.test"],
            100,
            200,
            None,
        );
        validate_host_certificate_at("good.example.test", 22, &wildcard_certificate, &path, 150)
            .unwrap();
        assert!(
            validate_host_certificate_at("bad.example.test", 22, &wildcard_certificate, &path, 150)
                .is_err()
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // Empty principals are valid for any host.
        let any_host =
            build_test_certificate(&ca_key, &host_key, CertType::Host, &[], 100, 200, None);
        let path = temp_known_hosts(
            "cert-authority-any-host",
            &certificate_authority_line("example.test", &ca_key),
        );
        validate_host_certificate_at("example.test", 22, &any_host, &path, 150).unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn validates_host_certificate_principals_with_wildcards_and_ascii_case() {
        let ca_key = test_private_key(TEST_ED25519_KEY);
        let host_key = test_private_key(TEST_ECDSA_KEY);
        let path = temp_known_hosts(
            "cert-principal-wildcard",
            &certificate_authority_line("*", &ca_key),
        );
        let wildcard = build_test_certificate(
            &ca_key,
            &host_key,
            CertType::Host,
            &["*.Example.Test"],
            100,
            200,
            None,
        );
        validate_host_certificate_at("good.example.test", 22, &wildcard, &path, 150).unwrap();
        validate_host_certificate_at("GOOD.EXAMPLE.TEST", 22, &wildcard, &path, 150).unwrap();
        for rejected in ["example.test", "other.test"] {
            let error = validate_host_certificate_at(rejected, 22, &wildcard, &path, 150)
                .unwrap_err()
                .to_string();
            assert!(error.contains("principal mismatch"), "{error}");
        }

        let exact = build_test_certificate(
            &ca_key,
            &host_key,
            CertType::Host,
            &["ExAmPlE.TeSt"],
            100,
            200,
            None,
        );
        validate_host_certificate_at("example.test", 22, &exact, &path, 150).unwrap();
        validate_host_certificate_at("EXAMPLE.TEST", 22, &exact, &path, 150).unwrap();
        let error = validate_host_certificate_at("other.test", 22, &exact, &path, 150)
            .unwrap_err()
            .to_string();
        assert!(error.contains("principal mismatch"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rejects_untrusted_or_invalid_host_certificates() {
        let ca_key = test_private_key(TEST_ED25519_KEY);
        let other_ca = test_private_key(TEST_ECDSA_KEY);
        let host_key = test_private_key(TEST_RSA_KEY);
        let certificate = build_test_certificate(
            &ca_key,
            &host_key,
            CertType::Host,
            &["example.test"],
            100,
            200,
            None,
        );

        let path = temp_known_hosts("cert-untrusted-ca", "");
        let error = validate_host_certificate_at("example.test", 22, &certificate, &path, 150)
            .unwrap_err()
            .to_string();
        assert!(error.contains("no matching @cert-authority"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // A plain known_hosts entry for the inner key must not trust a host certificate.
        let path = temp_known_hosts(
            "cert-plain-key",
            &format!(
                "example.test {}\n",
                host_key.public_key().to_openssh().unwrap()
            ),
        );
        let error = validate_host_certificate_at("example.test", 22, &certificate, &path, 150)
            .unwrap_err()
            .to_string();
        assert!(error.contains("no matching @cert-authority"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let path = temp_known_hosts(
            "cert-other-ca",
            &certificate_authority_line("example.test", &other_ca),
        );
        let error = validate_host_certificate_at("example.test", 22, &certificate, &path, 150)
            .unwrap_err()
            .to_string();
        assert!(error.contains("untrusted CA"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let path = temp_known_hosts(
            "cert-details",
            &certificate_authority_line("example.test,other.test", &ca_key),
        );
        let expired = validate_host_certificate_at("example.test", 22, &certificate, &path, 200)
            .unwrap_err()
            .to_string();
        assert!(expired.contains("expired or not yet valid"), "{expired}");
        let wrong_principal =
            validate_host_certificate_at("other.test", 22, &certificate, &path, 150)
                .unwrap_err()
                .to_string();
        assert!(
            wrong_principal.contains("principal mismatch"),
            "{wrong_principal}"
        );

        let with_critical = build_test_certificate(
            &ca_key,
            &host_key,
            CertType::Host,
            &["example.test"],
            100,
            200,
            Some(("unsupported@example.test", "value")),
        );
        let error = validate_host_certificate_at("example.test", 22, &with_critical, &path, 150)
            .unwrap_err()
            .to_string();
        assert!(error.contains("critical options"), "{error}");

        let user_certificate = build_test_certificate(
            &ca_key,
            &host_key,
            CertType::User,
            &["example.test"],
            100,
            200,
            None,
        );
        let error = validate_host_certificate_at("example.test", 22, &user_certificate, &path, 150)
            .unwrap_err()
            .to_string();
        assert!(error.contains("non-host certificate"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn matches_cert_authority_host_patterns_including_hashed_names() {
        let patterns: HostPatterns = "*.example.test,!bad.example.test".parse().unwrap();
        assert!(known_hosts_patterns_match(
            &patterns,
            "good.example.test",
            22
        ));
        assert!(!known_hosts_patterns_match(
            &patterns,
            "bad.example.test",
            22
        ));
        assert!(!known_hosts_patterns_match(
            &patterns,
            "good.example.test",
            2222
        ));

        let port_patterns: HostPatterns = "[*.example.test]:2222".parse().unwrap();
        assert!(known_hosts_patterns_match(
            &port_patterns,
            "good.example.test",
            2222
        ));
        assert!(!known_hosts_patterns_match(
            &port_patterns,
            "good.example.test",
            22
        ));

        // Hash of "example.com" from the hashed known_hosts fixture.
        let hashed: HostPatterns = "|1|O33ESRMWPVkMYIwJ1Uw+n877jTo=|nuuC5vEqXlEZ/8BXQR7m619W6Ak="
            .parse()
            .unwrap();
        assert!(known_hosts_patterns_match(&hashed, "example.com", 22));
        assert!(!known_hosts_patterns_match(&hashed, "other.com", 22));
        assert!(!known_hosts_patterns_match(&hashed, "example.com", 2222));

        assert!(wildcard_match("a?c", "abc"));
        assert!(wildcard_match("a*c", "ac"));
        assert!(wildcard_match("*", "anything"));
        assert!(!wildcard_match("a*c", "abcd"));
        assert!(!wildcard_match("abc", "ab"));
    }

    #[test]
    fn matches_known_hosts_case_insensitively_including_hashed_and_revoked() {
        let patterns: HostPatterns = "*.EXAMPLE.TEST,!BAD.example.test".parse().unwrap();
        assert!(known_hosts_patterns_match(
            &patterns,
            "Good.Example.Test",
            22
        ));
        assert!(!known_hosts_patterns_match(
            &patterns,
            "Bad.Example.Test",
            22
        ));

        let port_patterns: HostPatterns = "[*.EXAMPLE.TEST]:2222".parse().unwrap();
        assert!(known_hosts_patterns_match(
            &port_patterns,
            "Good.Example.Test",
            2222
        ));
        assert!(!known_hosts_patterns_match(
            &port_patterns,
            "Good.Example.Test",
            22
        ));

        let hashed: HostPatterns = "|1|O33ESRMWPVkMYIwJ1Uw+n877jTo=|nuuC5vEqXlEZ/8BXQR7m619W6Ak="
            .parse()
            .unwrap();
        assert!(known_hosts_patterns_match(&hashed, "EXAMPLE.COM", 22));
        assert!(!known_hosts_patterns_match(&hashed, "EXAMPLE.COM", 2222));

        let key = parse_key(ED25519_KEY_A);
        let path = temp_known_hosts(
            "case-plain",
            &format!("EXAMPLE.TEST ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        assert!(verify_known_host_key("example.test", 22, &key, &path).is_ok());
        assert!(verify_known_host_key("Example.Test", 22, &key, &path).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        let path = temp_known_hosts(
            "case-revoked",
            &format!("@revoked *.EXAMPLE.TEST ssh-ed25519 {ED25519_KEY_A}\n"),
        );
        let error = verify_known_host_key("Bad.Example.Test", 22, &key, &path)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is marked @revoked"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn loads_sibling_and_explicit_user_certificates() {
        let dir = temp_key_dir("cert-key");
        let ca_key = test_private_key(TEST_RSA_KEY);
        let private_key_path = write_temp_key(&dir, "id_ed25519", TEST_ED25519_KEY);
        let key = test_private_key(TEST_ED25519_KEY);
        let certificate =
            build_test_certificate(&ca_key, &key, CertType::User, &["alice"], 0, u64::MAX, None);
        let cert_path = dir.join("id_ed25519-cert.pub");
        std::fs::write(
            &cert_path,
            format!("{}\n", certificate.to_openssh().unwrap()),
        )
        .unwrap();

        let loaded =
            load_client_key_with_certificate(private_key_path.to_str().unwrap(), None).unwrap();
        assert_eq!(loaded.key.algorithm(), Algorithm::Ed25519);
        assert_eq!(loaded.certificate.as_ref(), Some(&certificate));

        let loaded_explicit =
            load_client_key_with_certificate(cert_path.to_str().unwrap(), None).unwrap();
        assert_eq!(loaded_explicit.key.public_key(), key.public_key());
        assert_eq!(loaded_explicit.certificate.as_ref(), Some(&certificate));

        std::fs::remove_file(&cert_path).unwrap();
        let loaded_plain =
            load_client_key_with_certificate(private_key_path.to_str().unwrap(), None).unwrap();
        assert!(loaded_plain.certificate.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_mismatched_and_non_user_certificate_files() {
        let dir = temp_key_dir("cert-key-errors");
        let ca_key = test_private_key(TEST_RSA_KEY);
        let other_key = test_private_key(TEST_ECDSA_KEY);
        let private_key_path = write_temp_key(&dir, "id_ed25519", TEST_ED25519_KEY);
        let cert_path = dir.join("id_ed25519-cert.pub");

        let mismatched = build_test_certificate(
            &ca_key,
            &other_key,
            CertType::User,
            &["alice"],
            0,
            u64::MAX,
            None,
        );
        std::fs::write(&cert_path, mismatched.to_openssh().unwrap()).unwrap();
        let error = load_client_key_with_certificate(private_key_path.to_str().unwrap(), None)
            .err()
            .expect("mismatched certificate");
        assert!(error.contains("does not match private key"), "{error}");

        let key = test_private_key(TEST_ED25519_KEY);
        let host_certificate = build_test_certificate(
            &ca_key,
            &key,
            CertType::Host,
            &["example.test"],
            0,
            u64::MAX,
            None,
        );
        std::fs::write(&cert_path, host_certificate.to_openssh().unwrap()).unwrap();
        let error = load_client_key_with_certificate(private_key_path.to_str().unwrap(), None)
            .err()
            .expect("host certificate must be rejected");
        assert!(error.contains("not a user certificate"), "{error}");

        std::fs::write(&cert_path, "not a certificate\n").unwrap();
        let error = load_client_key_with_certificate(private_key_path.to_str().unwrap(), None)
            .err()
            .expect("malformed certificate must be rejected");
        assert!(
            error.contains("Failed to parse certificate file"),
            "{error}"
        );

        let missing_explicit = dir.join("missing-cert.pub");
        let error = load_client_key_with_certificate(missing_explicit.to_str().unwrap(), None)
            .err()
            .expect("missing explicit certificate must fail");
        assert!(error.contains("Key file not found"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_certificate_with_encrypted_private_key_without_leaking_passphrase() {
        let dir = temp_key_dir("cert-encrypted-key");
        let encrypted = write_temp_key(&dir, "id_encrypted", TEST_ENCRYPTED_KEY);
        let key = load_client_key(encrypted.to_str().unwrap(), Some("testpass")).unwrap();
        let ca_key = test_private_key(TEST_RSA_KEY);
        let certificate =
            build_test_certificate(&ca_key, &key, CertType::User, &["alice"], 0, u64::MAX, None);
        let cert_path = dir.join("id_encrypted-cert.pub");
        std::fs::write(&cert_path, certificate.to_openssh().unwrap()).unwrap();

        let loaded =
            load_client_key_with_certificate(encrypted.to_str().unwrap(), Some("testpass"))
                .unwrap();
        assert_eq!(loaded.certificate.as_ref(), Some(&certificate));

        let error = load_client_key_with_certificate(
            encrypted.to_str().unwrap(),
            Some("wrong-secret-phrase"),
        )
        .err()
        .expect("wrong passphrase must fail");
        assert!(error.contains("Failed to decrypt key file"), "{error}");
        assert!(!error.contains("testpass"), "{error}");
        assert!(!error.contains("wrong-secret-phrase"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classifies_certificate_agent_identities_for_rsa_policy() {
        let ca_key = test_private_key(TEST_ED25519_KEY);
        let ed25519_key = test_private_key(TEST_ECDSA_KEY);
        let rsa_key = test_private_key(TEST_RSA_KEY);
        let ed25519_cert = build_test_certificate(
            &ca_key,
            &ed25519_key,
            CertType::User,
            &["alice"],
            0,
            u64::MAX,
            None,
        );
        let rsa_cert = build_test_certificate(
            &ca_key,
            &rsa_key,
            CertType::User,
            &["alice"],
            0,
            u64::MAX,
            None,
        );
        assert!(!agent_identity_uses_rsa(&AgentIdentity::Certificate {
            certificate: ed25519_cert,
            comment: String::new(),
        }));
        assert!(agent_identity_uses_rsa(&AgentIdentity::Certificate {
            certificate: rsa_cert,
            comment: String::new(),
        }));
        assert!(!agent_identity_uses_rsa(&AgentIdentity::PublicKey {
            key: ed25519_key.public_key().clone(),
            comment: String::new(),
        }));
        assert!(agent_identity_uses_rsa(&AgentIdentity::PublicKey {
            key: rsa_key.public_key().clone(),
            comment: String::new(),
        }));
    }

    #[cfg(unix)]
    #[test]
    fn mock_agent_certificate_identity_is_returned_for_authentication() {
        use std::io::{Read as _, Write as _};
        use std::os::unix::net::UnixListener;

        fn write_agent_string(buffer: &mut Vec<u8>, bytes: &[u8]) {
            buffer.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            buffer.extend_from_slice(bytes);
        }

        let ca_key = test_private_key(TEST_ED25519_KEY);
        let key = test_private_key(TEST_ECDSA_KEY);
        let certificate =
            build_test_certificate(&ca_key, &key, CertType::User, &["alice"], 0, u64::MAX, None);
        let server_certificate = certificate.clone();
        let dir = temp_key_dir("agent-cert");
        let socket = dir.join("agent.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut len = [0u8; 4];
            stream.read_exact(&mut len).unwrap();
            let len = u32::from_be_bytes(len) as usize;
            let mut request = vec![0u8; len];
            stream.read_exact(&mut request).unwrap();
            let mut body = vec![12];
            body.extend_from_slice(&1u32.to_be_bytes());
            write_agent_string(&mut body, &server_certificate.to_bytes().unwrap());
            write_agent_string(&mut body, b"cert-comment");
            let mut reply = Vec::new();
            reply.extend_from_slice(&(body.len() as u32).to_be_bytes());
            reply.extend_from_slice(&body);
            stream.write_all(&reply).unwrap();
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let identities = runtime.block_on(async {
            let mut agent = connect_agent_socket(&socket).await.unwrap();
            request_agent_identities(&mut agent).await.unwrap()
        });
        server.join().unwrap();
        assert_eq!(identities.len(), 1);
        match &identities[0] {
            AgentIdentity::Certificate {
                certificate: parsed,
                comment,
            } => {
                assert_eq!(parsed, &certificate);
                assert_eq!(comment, "cert-comment");
                assert!(!agent_identity_uses_rsa(&identities[0]));
            }
            other => panic!("expected certificate identity, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
