//! Master-password encryption for saved remote connection credentials.
//!
//! Legacy `remote-connections.json` files are a pretty-printed JSON array of
//! [`RemoteConnection`] profiles. When a master password is set, the store is
//! saved instead as a versioned encrypted envelope:
//!
//! ```json
//! {
//!   "format": "notepadpp-rs-remote-connections-encrypted",
//!   "version": 1,
//!   "kdf": "pbkdf2-hmac-sha256",
//!   "iterations": 600000,
//!   "salt": "<base64>",
//!   "cipher": "aes-256-gcm",
//!   "nonce": "<base64>",
//!   "ciphertext": "<base64>"
//! }
//! ```
//!
//! The 256-bit key is derived from the master password with PBKDF2-HMAC-SHA256
//! and a random 16-byte salt; the whole connection list (including password,
//! key passphrase and client key passphrase fields) is encrypted and
//! authenticated with AES-256-GCM. The envelope header is bound as associated
//! data so downgrade or header tampering fails authentication. A wrong
//! password, corrupted ciphertext or truncated header is reported as a clear
//! error that never includes secrets, and never falls back to plain text.
//!
//! Plain legacy arrays remain readable. When a master password is active they
//! are re-encrypted on the next save (or immediately by the UI apply action),
//! and a plain-text save is refused while the existing store is encrypted.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, Generate, KeyInit, Nonce, Payload};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pbkdf2::pbkdf2_hmac;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use super::RemoteConnection;

/// Marker stored in the top-level `format` field of encrypted stores.
pub const ENCRYPTED_FORMAT: &str = "notepadpp-rs-remote-connections-encrypted";
/// Current encrypted envelope version.
pub const ENCRYPTION_VERSION: u32 = 1;
/// PBKDF2-HMAC-SHA256 iteration count used when writing encrypted stores.
pub const PBKDF2_ITERATIONS: u32 = 600_000;

const KDF_NAME: &str = "pbkdf2-hmac-sha256";
const CIPHER_NAME: &str = "aes-256-gcm";
const SALT_LEN: usize = 16;
const KEY_LEN: usize = 32;
const MAX_PBKDF2_ITERATIONS: u32 = 10_000_000;
const MAX_STORE_BYTES: usize = 64 * 1024 * 1024;

/// A master password held only in memory.
///
/// The password is zeroized on drop and redacted from `Debug` output.
pub struct MasterPassword(Zeroizing<String>);

impl MasterPassword {
    /// Wrap a non-empty master password. Empty passwords are rejected so an
    /// accidental empty field never silently disables encryption.
    pub fn new(password: impl Into<String>) -> Result<Self, ConnectionStoreError> {
        let password = password.into();
        if password.is_empty() {
            return Err(ConnectionStoreError::InvalidMasterPassword);
        }
        Ok(Self(Zeroizing::new(password)))
    }

    /// Borrow the password for key derivation.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for MasterPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterPassword(***)")
    }
}

/// Errors from loading or saving the remote connection store.
///
/// Display strings never contain passwords, derived keys or connection data.
#[derive(Debug)]
pub enum ConnectionStoreError {
    Io(io::Error),
    /// An empty master password was rejected.
    InvalidMasterPassword,
    /// The store is encrypted but no master password was supplied (or a
    /// plain-text save tried to overwrite an encrypted store).
    MasterPasswordRequired,
    /// AES-GCM authentication failed (wrong password or modified data).
    WrongMasterPasswordOrCorrupted,
    /// A top-level JSON object is not a recognized encrypted store.
    UnsupportedFormat,
    /// A recognized encrypted store uses an unsupported envelope version.
    UnsupportedVersion(u32),
    /// The store is malformed. The reason is a static diagnostic only.
    Corrupt(&'static str),
}

impl fmt::Display for ConnectionStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "Failed to access remote connection store: {err}"),
            Self::InvalidMasterPassword => f.write_str("Master password must not be empty"),
            Self::MasterPasswordRequired => {
                f.write_str("Master password is required for encrypted remote connections")
            }
            Self::WrongMasterPasswordOrCorrupted => {
                f.write_str("Incorrect master password or corrupted encrypted remote connections")
            }
            Self::UnsupportedFormat => f.write_str("Unsupported remote connection store format"),
            Self::UnsupportedVersion(version) => write!(
                f,
                "Unsupported remote connection store encryption version: {version}"
            ),
            Self::Corrupt(reason) => write!(f, "Corrupt remote connection store: {reason}"),
        }
    }
}

impl std::error::Error for ConnectionStoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for ConnectionStoreError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Result of loading the connection store from disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedConnections {
    pub connections: Vec<RemoteConnection>,
    /// True when the file was an encrypted envelope and was decrypted.
    pub encrypted: bool,
}

#[derive(Serialize, Deserialize)]
struct EncryptedConnectionStore {
    format: String,
    version: u32,
    kdf: String,
    iterations: u32,
    salt: String,
    cipher: String,
    nonce: String,
    ciphertext: String,
}

fn derive_key(password: &str, salt: &[u8], iterations: u32) -> Zeroizing<[u8; KEY_LEN]> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, iterations, &mut *key);
    key
}

fn envelope_aad(
    format: &str,
    version: u32,
    kdf: &str,
    iterations: u32,
    cipher: &str,
    salt: &[u8],
) -> Vec<u8> {
    let mut aad = Vec::new();
    for part in [format.as_bytes(), kdf.as_bytes(), cipher.as_bytes()] {
        aad.extend_from_slice(&(part.len() as u64).to_be_bytes());
        aad.extend_from_slice(part);
    }
    aad.extend_from_slice(&version.to_be_bytes());
    aad.extend_from_slice(&iterations.to_be_bytes());
    aad.extend_from_slice(&(salt.len() as u64).to_be_bytes());
    aad.extend_from_slice(salt);
    aad
}

fn parse_connection_values(values: Vec<serde_json::Value>) -> Vec<RemoteConnection> {
    values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect()
}

/// Serialize a connection list into the plain legacy JSON array.
fn render_plain_store(connections: &[RemoteConnection]) -> Result<String, ConnectionStoreError> {
    serde_json::to_string_pretty(connections)
        .map_err(|_| ConnectionStoreError::Corrupt("failed to serialize connections"))
}

/// Render the connection store, encrypting it when a master password is set.
pub fn render_connection_store(
    connections: &[RemoteConnection],
    master_password: Option<&MasterPassword>,
) -> Result<String, ConnectionStoreError> {
    let Some(master_password) = master_password else {
        return render_plain_store(connections);
    };
    let plaintext = Zeroizing::new(
        serde_json::to_vec(connections)
            .map_err(|_| ConnectionStoreError::Corrupt("failed to serialize connections"))?,
    );
    let salt: [u8; SALT_LEN] = Generate::generate();
    let nonce = Nonce::<Aes256Gcm>::generate();
    let aad = envelope_aad(
        ENCRYPTED_FORMAT,
        ENCRYPTION_VERSION,
        KDF_NAME,
        PBKDF2_ITERATIONS,
        CIPHER_NAME,
        &salt,
    );
    let key = derive_key(master_password.as_str(), &salt, PBKDF2_ITERATIONS);
    let cipher = Aes256Gcm::new_from_slice(&*key)
        .map_err(|_| ConnectionStoreError::Corrupt("failed to initialize cipher"))?;
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| ConnectionStoreError::Corrupt("failed to encrypt connections"))?;
    let envelope = EncryptedConnectionStore {
        format: ENCRYPTED_FORMAT.to_string(),
        version: ENCRYPTION_VERSION,
        kdf: KDF_NAME.to_string(),
        iterations: PBKDF2_ITERATIONS,
        salt: STANDARD.encode(salt),
        cipher: CIPHER_NAME.to_string(),
        nonce: STANDARD.encode(nonce.as_slice()),
        ciphertext: STANDARD.encode(ciphertext),
    };
    serde_json::to_string_pretty(&envelope)
        .map_err(|_| ConnectionStoreError::Corrupt("failed to serialize encrypted store"))
}

/// Parse a connection store, supporting both plain legacy arrays and
/// encrypted envelopes. Encrypted envelopes require the correct master
/// password and never fall back to treating the file as plain text.
pub fn parse_connection_store(
    text: &str,
    master_password: Option<&MasterPassword>,
) -> Result<LoadedConnections, ConnectionStoreError> {
    if text.trim().is_empty() {
        return Ok(LoadedConnections {
            connections: Vec::new(),
            encrypted: false,
        });
    }
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| ConnectionStoreError::Corrupt("invalid JSON"))?;
    match &value {
        serde_json::Value::Array(_) => {
            let serde_json::Value::Array(values) = value else {
                unreachable!();
            };
            Ok(LoadedConnections {
                connections: parse_connection_values(values),
                encrypted: false,
            })
        }
        serde_json::Value::Object(_) => parse_encrypted_store(value, master_password),
        _ => Err(ConnectionStoreError::Corrupt(
            "expected a connection array or encrypted object",
        )),
    }
}

fn parse_encrypted_store(
    value: serde_json::Value,
    master_password: Option<&MasterPassword>,
) -> Result<LoadedConnections, ConnectionStoreError> {
    let format = value
        .get("format")
        .and_then(serde_json::Value::as_str)
        .ok_or(ConnectionStoreError::UnsupportedFormat)?;
    if format != ENCRYPTED_FORMAT {
        return Err(ConnectionStoreError::UnsupportedFormat);
    }
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or(ConnectionStoreError::Corrupt("missing encryption version"))?;
    if version != u64::from(ENCRYPTION_VERSION) {
        return Err(ConnectionStoreError::UnsupportedVersion(
            u32::try_from(version).unwrap_or(u32::MAX),
        ));
    }
    let envelope: EncryptedConnectionStore = serde_json::from_value(value)
        .map_err(|_| ConnectionStoreError::Corrupt("invalid encrypted store header"))?;
    if envelope.kdf != KDF_NAME || envelope.cipher != CIPHER_NAME {
        return Err(ConnectionStoreError::Corrupt(
            "unsupported encryption parameters",
        ));
    }
    if envelope.iterations == 0 || envelope.iterations > MAX_PBKDF2_ITERATIONS {
        return Err(ConnectionStoreError::Corrupt(
            "invalid key derivation iterations",
        ));
    }
    let salt = STANDARD
        .decode(&envelope.salt)
        .map_err(|_| ConnectionStoreError::Corrupt("invalid salt encoding"))?;
    if salt.len() != SALT_LEN {
        return Err(ConnectionStoreError::Corrupt("invalid salt length"));
    }
    let nonce = Nonce::<Aes256Gcm>::try_from(
        STANDARD
            .decode(&envelope.nonce)
            .map_err(|_| ConnectionStoreError::Corrupt("invalid nonce encoding"))?,
    )
    .map_err(|_| ConnectionStoreError::Corrupt("invalid nonce length"))?;
    let ciphertext = STANDARD
        .decode(&envelope.ciphertext)
        .map_err(|_| ConnectionStoreError::Corrupt("invalid ciphertext encoding"))?;
    if ciphertext.len() < 16 || ciphertext.len() > MAX_STORE_BYTES {
        return Err(ConnectionStoreError::Corrupt("invalid ciphertext length"));
    }
    let master_password = master_password.ok_or(ConnectionStoreError::MasterPasswordRequired)?;
    let aad = envelope_aad(
        &envelope.format,
        envelope.version,
        &envelope.kdf,
        envelope.iterations,
        &envelope.cipher,
        &salt,
    );
    let key = derive_key(master_password.as_str(), &salt, envelope.iterations);
    let cipher = Aes256Gcm::new_from_slice(&*key)
        .map_err(|_| ConnectionStoreError::Corrupt("failed to initialize cipher"))?;
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| ConnectionStoreError::WrongMasterPasswordOrCorrupted)?,
    );
    let plaintext_value: serde_json::Value = serde_json::from_slice(&plaintext)
        .map_err(|_| ConnectionStoreError::Corrupt("decrypted payload is not valid JSON"))?;
    let serde_json::Value::Array(values) = plaintext_value else {
        return Err(ConnectionStoreError::Corrupt(
            "decrypted payload is not a connection array",
        ));
    };
    Ok(LoadedConnections {
        connections: parse_connection_values(values),
        encrypted: true,
    })
}

/// Load the connection store from `path`. A missing or empty file yields an
/// empty plain store. Encrypted stores require the correct master password.
pub fn load_connection_store_from_path(
    path: &Path,
    master_password: Option<&MasterPassword>,
) -> Result<LoadedConnections, ConnectionStoreError> {
    match fs::read_to_string(path) {
        Ok(text) => parse_connection_store(&text, master_password),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(LoadedConnections {
            connections: Vec::new(),
            encrypted: false,
        }),
        Err(err) => Err(ConnectionStoreError::Io(err)),
    }
}

fn existing_store_is_encrypted(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&text)
    else {
        return false;
    };
    map.get("format").and_then(serde_json::Value::as_str) == Some(ENCRYPTED_FORMAT)
}

fn write_private_store(path: &Path, text: &str) -> Result<(), ConnectionStoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    crate::atomic::atomic_write_private_str(path, text)?;
    Ok(())
}

/// Save the connection store to `path` with owner-only atomic writes.
///
/// Passing `None` writes the plain legacy array, but refuses to overwrite an
/// existing encrypted store so encryption is never silently downgraded.
pub fn save_connection_store_to_path(
    path: &Path,
    connections: &[RemoteConnection],
    master_password: Option<&MasterPassword>,
) -> Result<(), ConnectionStoreError> {
    if master_password.is_none() && existing_store_is_encrypted(path) {
        return Err(ConnectionStoreError::MasterPasswordRequired);
    }
    let text = render_connection_store(connections, master_password)?;
    write_private_store(path, &text)
}

/// Decrypt (if needed) and rewrite the store as a plain array. Requires the
/// correct master password when the existing file is encrypted, and never
/// modifies the file on error.
pub fn disable_connection_encryption_at_path(
    path: &Path,
    master_password: Option<&MasterPassword>,
) -> Result<Vec<RemoteConnection>, ConnectionStoreError> {
    let loaded = load_connection_store_from_path(path, master_password)?;
    if loaded.encrypted {
        let text = render_plain_store(&loaded.connections)?;
        write_private_store(path, &text)?;
    }
    Ok(loaded.connections)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    fn temp_store_path(label: &str) -> PathBuf {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "npp-remote-cred-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("remote-connections.json")
    }

    fn sample_connections() -> Vec<RemoteConnection> {
        vec![
            RemoteConnection {
                name: "ftp-main".to_string(),
                host: "ftp.example.com".to_string(),
                port: 21,
                username: "alice".to_string(),
                password: "ftp-secret-password".to_string(),
                remote_dir: "/pub".to_string(),
                protocol: "ftp".to_string(),
                ..RemoteConnection::default()
            },
            RemoteConnection {
                name: "sftp-main".to_string(),
                host: "sftp.example.com".to_string(),
                port: 22,
                username: "alice".to_string(),
                password: "sftp-secret-password".to_string(),
                remote_dir: "/srv".to_string(),
                protocol: "sftp".to_string(),
                key_path: "/home/alice/.ssh/id_ed25519".to_string(),
                key_passphrase: "key-secret-passphrase".to_string(),
                ..RemoteConnection::default()
            },
            RemoteConnection {
                name: "ftps-client".to_string(),
                host: "ftps.example.com".to_string(),
                port: 990,
                username: "alice".to_string(),
                password: "ftps-secret-password".to_string(),
                remote_dir: "/".to_string(),
                protocol: "ftpsi".to_string(),
                client_cert_path: "/etc/ssl/client.pem".to_string(),
                client_key_path: "/etc/ssl/client.key".to_string(),
                client_key_passphrase: "client-key-secret-passphrase".to_string(),
                passive: false,
                ..RemoteConnection::default()
            },
        ]
    }

    fn assert_no_secrets(text: &str) {
        for secret in [
            "ftp-secret-password",
            "sftp-secret-password",
            "ftps-secret-password",
            "key-secret-passphrase",
            "client-key-secret-passphrase",
            "correct-password",
            "wrong-password",
        ] {
            assert!(!text.contains(secret), "leaked secret {secret:?} in {text}");
        }
    }

    #[test]
    fn encrypt_decrypt_round_trip_preserves_all_secret_fields() {
        let connections = sample_connections();
        let password = MasterPassword::new("correct-password").unwrap();
        let encrypted = render_connection_store(&connections, Some(&password)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&encrypted).unwrap();
        assert_eq!(
            value.get("format").and_then(serde_json::Value::as_str),
            Some(ENCRYPTED_FORMAT)
        );
        assert_eq!(
            value.get("version").and_then(serde_json::Value::as_u64),
            Some(u64::from(ENCRYPTION_VERSION))
        );
        assert_eq!(
            value.get("kdf").and_then(serde_json::Value::as_str),
            Some(KDF_NAME)
        );
        assert_eq!(
            value.get("cipher").and_then(serde_json::Value::as_str),
            Some(CIPHER_NAME)
        );
        assert_eq!(
            value.get("iterations").and_then(serde_json::Value::as_u64),
            Some(u64::from(PBKDF2_ITERATIONS))
        );
        assert_no_secrets(&encrypted);

        let loaded = parse_connection_store(&encrypted, Some(&password)).unwrap();
        assert!(loaded.encrypted);
        assert_eq!(loaded.connections, connections);
        // A fresh salt/nonce makes every save unique.
        let again = render_connection_store(&connections, Some(&password)).unwrap();
        assert_ne!(encrypted, again);
    }

    #[test]
    fn plain_store_is_backward_compatible_and_legacy_fields_default() {
        let connections = sample_connections();
        let plain = render_connection_store(&connections, None).unwrap();
        assert_eq!(plain, serde_json::to_string_pretty(&connections).unwrap());
        let loaded = parse_connection_store(&plain, None).unwrap();
        assert!(!loaded.encrypted);
        assert_eq!(loaded.connections, connections);
        // A plain store remains readable even if a password is supplied.
        let password = MasterPassword::new("unused").unwrap();
        let loaded_with_pw = parse_connection_store(&plain, Some(&password)).unwrap();
        assert!(!loaded_with_pw.encrypted);
        assert_eq!(loaded_with_pw.connections, connections);

        let legacy = r#"[
            {"name":"old","host":"example.com"},
            {"name":"bad","port":"not-a-number"}
        ]"#;
        let loaded = parse_connection_store(legacy, None).unwrap();
        assert!(!loaded.encrypted);
        assert_eq!(loaded.connections.len(), 1);
        assert_eq!(loaded.connections[0].name, "old");
        assert_eq!(loaded.connections[0].port, 21);
        assert_eq!(loaded.connections[0].protocol, "ftp");
        assert_eq!(loaded.connections[0].remote_dir, "/");
        assert!(loaded.connections[0].passive);
        assert!(loaded.connections[0].key_passphrase.is_empty());
        assert!(loaded.connections[0].client_key_passphrase.is_empty());
    }

    #[test]
    fn wrong_password_and_tampering_are_rejected_without_leaking_secrets() {
        let connections = sample_connections();
        let password = MasterPassword::new("correct-password").unwrap();
        let encrypted = render_connection_store(&connections, Some(&password)).unwrap();

        let wrong = MasterPassword::new("wrong-password").unwrap();
        let error = parse_connection_store(&encrypted, Some(&wrong)).unwrap_err();
        assert!(matches!(
            error,
            ConnectionStoreError::WrongMasterPasswordOrCorrupted
        ));
        assert_no_secrets(&error.to_string());
        assert!(!error.to_string().contains("ftp-secret-password"));

        // Missing password never falls back to plain text.
        let error = parse_connection_store(&encrypted, None).unwrap_err();
        assert!(matches!(
            error,
            ConnectionStoreError::MasterPasswordRequired
        ));
        assert_no_secrets(&error.to_string());

        // Tampered ciphertext fails authentication.
        let mut value: serde_json::Value = serde_json::from_str(&encrypted).unwrap();
        let ciphertext = value["ciphertext"].as_str().unwrap().to_string();
        let mut bytes = STANDARD.decode(&ciphertext).unwrap();
        bytes[0] ^= 0x01;
        value["ciphertext"] = serde_json::Value::String(STANDARD.encode(bytes));
        let tampered = serde_json::to_string(&value).unwrap();
        let error = parse_connection_store(&tampered, Some(&password)).unwrap_err();
        assert!(matches!(
            error,
            ConnectionStoreError::WrongMasterPasswordOrCorrupted
        ));
        assert_no_secrets(&error.to_string());

        // Tampered header (iterations) fails authentication instead of
        // deriving a different key and yielding garbage.
        let mut value: serde_json::Value = serde_json::from_str(&encrypted).unwrap();
        value["iterations"] = serde_json::Value::from(1000);
        let tampered = serde_json::to_string(&value).unwrap();
        let error = parse_connection_store(&tampered, Some(&password)).unwrap_err();
        assert!(matches!(
            error,
            ConnectionStoreError::WrongMasterPasswordOrCorrupted
        ));

        // Unsupported versions and malformed headers are explicit errors.
        let mut value: serde_json::Value = serde_json::from_str(&encrypted).unwrap();
        value["version"] = serde_json::Value::from(99);
        let future = serde_json::to_string(&value).unwrap();
        let error = parse_connection_store(&future, Some(&password)).unwrap_err();
        assert!(matches!(
            error,
            ConnectionStoreError::UnsupportedVersion(99)
        ));

        let bad_header = r#"{"format":"notepadpp-rs-remote-connections-encrypted","version":1}"#;
        let error = parse_connection_store(bad_header, Some(&password)).unwrap_err();
        assert!(matches!(error, ConnectionStoreError::Corrupt(_)));
        assert_no_secrets(&error.to_string());

        let unknown_format = r#"{"format":"something-else","version":1}"#;
        assert!(matches!(
            parse_connection_store(unknown_format, Some(&password)).unwrap_err(),
            ConnectionStoreError::UnsupportedFormat
        ));
    }

    #[test]
    fn master_password_wrapper_rejects_empty_and_redacts_debug() {
        assert!(matches!(
            MasterPassword::new(""),
            Err(ConnectionStoreError::InvalidMasterPassword)
        ));
        assert!(
            !ConnectionStoreError::InvalidMasterPassword
                .to_string()
                .is_empty()
        );

        let password = MasterPassword::new("top-secret-master").unwrap();
        let debug = format!("{password:?}");
        assert_eq!(debug, "MasterPassword(***)");
        assert!(!debug.contains("top-secret-master"));
        assert_eq!(password.as_str(), "top-secret-master");
    }

    #[test]
    fn file_store_encrypts_migrates_and_disables_with_private_permissions() {
        let path = temp_store_path("file");
        let connections = sample_connections();
        let password = MasterPassword::new("correct-password").unwrap();

        // Legacy plain-text save (no master password).
        save_connection_store_to_path(&path, &connections, None).unwrap();
        let plain_text = fs::read_to_string(&path).unwrap();
        let plain_value: serde_json::Value = serde_json::from_str(&plain_text).unwrap();
        assert!(plain_value.is_array());

        // Loading with a master password still reads the plain legacy file
        // and reports it as unencrypted so the caller can migrate it on save.
        let loaded = load_connection_store_from_path(&path, Some(&password)).unwrap();
        assert!(!loaded.encrypted);
        assert_eq!(loaded.connections, connections);

        // Saving with the master password encrypts the whole store.
        save_connection_store_to_path(&path, &loaded.connections, Some(&password)).unwrap();
        let encrypted_text = fs::read_to_string(&path).unwrap();
        assert!(encrypted_text.contains(ENCRYPTED_FORMAT));
        assert_no_secrets(&encrypted_text);
        let encrypted_value: serde_json::Value = serde_json::from_str(&encrypted_text).unwrap();
        assert!(encrypted_value.is_object());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Encrypted store requires the password.
        assert!(matches!(
            load_connection_store_from_path(&path, None).unwrap_err(),
            ConnectionStoreError::MasterPasswordRequired
        ));
        let wrong = MasterPassword::new("wrong-password").unwrap();
        assert!(matches!(
            load_connection_store_from_path(&path, Some(&wrong)).unwrap_err(),
            ConnectionStoreError::WrongMasterPasswordOrCorrupted
        ));
        let loaded = load_connection_store_from_path(&path, Some(&password)).unwrap();
        assert!(loaded.encrypted);
        assert_eq!(loaded.connections, connections);

        // A plain save refuses to downgrade or overwrite an encrypted store.
        let error = save_connection_store_to_path(&path, &connections, None).unwrap_err();
        assert!(matches!(
            error,
            ConnectionStoreError::MasterPasswordRequired
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), encrypted_text);

        // Disabling requires the correct password and leaves the file intact
        // on error (including when no password is supplied).
        let error = disable_connection_encryption_at_path(&path, None).unwrap_err();
        assert!(matches!(
            error,
            ConnectionStoreError::MasterPasswordRequired
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), encrypted_text);
        let error = disable_connection_encryption_at_path(&path, Some(&wrong)).unwrap_err();
        assert!(matches!(
            error,
            ConnectionStoreError::WrongMasterPasswordOrCorrupted
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), encrypted_text);

        let restored = disable_connection_encryption_at_path(&path, Some(&password)).unwrap();
        assert_eq!(restored, connections);
        let restored_text = fs::read_to_string(&path).unwrap();
        let restored_value: serde_json::Value = serde_json::from_str(&restored_text).unwrap();
        assert!(restored_value.is_array());
        assert!(!restored_text.contains(ENCRYPTED_FORMAT));
        let loaded = load_connection_store_from_path(&path, None).unwrap();
        assert!(!loaded.encrypted);
        assert_eq!(loaded.connections, connections);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_and_empty_store_load_as_empty_plain() {
        let path = temp_store_path("missing");
        let loaded = load_connection_store_from_path(&path, None).unwrap();
        assert!(loaded.connections.is_empty());
        assert!(!loaded.encrypted);
        // Disabling on a missing store is a no-op and does not create a file.
        assert!(
            disable_connection_encryption_at_path(&path, None)
                .unwrap()
                .is_empty()
        );
        assert!(!path.exists());

        fs::write(&path, "  \n").unwrap();
        let loaded = load_connection_store_from_path(&path, None).unwrap();
        assert!(loaded.connections.is_empty());
        assert!(!loaded.encrypted);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
