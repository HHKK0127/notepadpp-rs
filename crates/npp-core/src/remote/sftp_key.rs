//! Private key decoding for SFTP public key authentication.
//!
//! This module decodes PEM and PKCS#8 private keys that `russh` does not
//! decrypt itself without its PPK/argon2 feature:
//!
//! - traditional PEM encrypted keys (`Proc-Type: 4,ENCRYPTED` and `DEK-Info`)
//!   for PKCS#1 RSA and SEC1 ECDSA keys, using OpenSSL's EVP_BytesToKey (MD5
//!   with the first 8 IV bytes as salt) and AES-128/192/256-CBC or
//!   DES-EDE3-CBC;
//! - PKCS#8 encrypted keys (`ENCRYPTED PRIVATE KEY`), using PKCS#5 PBES2 with
//!   PBKDF2 (HMAC-SHA1/SHA-2) or scrypt and AES-CBC or 3DES-CBC;
//! - unencrypted PEM/PKCS#8 RSA, ECDSA (P-256/P-384/P-521) and Ed25519 keys.
//!
//! Error messages never include key contents or passphrases. Unsupported
//! formats/algorithms (for example PBES1, RC2, or single-DES) are rejected
//! with a clear message.

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::{BlockCipherDecrypt, BlockModeDecrypt, KeyInit, KeyIvInit, block_padding::Pkcs7};
use pkcs8::{DecodePrivateKey, ObjectIdentifier, PrivateKeyInfoRef};
use ssh_key::PrivateKey;
use ssh_key::private::{EcdsaKeypair, Ed25519Keypair, RsaKeypair};
use zeroize::Zeroizing;

const RSA_ENCRYPTION_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const EC_PUBLIC_KEY_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const ED25519_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");

/// A parsed PEM block (label, RFC 1421 style headers and DER body).
struct PemBlock<'a> {
    label: &'a str,
    headers: Vec<(&'a str, &'a str)>,
    der: Vec<u8>,
}

impl PemBlock<'_> {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| *value)
    }
}

/// PEM encryption ciphers supported for traditional `Proc-Type` encryption.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PemCipher {
    Aes128,
    Aes192,
    Aes256,
    DesEde3,
}

impl PemCipher {
    fn parse(name: &str) -> Result<Self, String> {
        match name.trim().to_ascii_uppercase().as_str() {
            "AES-128-CBC" => Ok(Self::Aes128),
            "AES-192-CBC" => Ok(Self::Aes192),
            "AES-256-CBC" => Ok(Self::Aes256),
            "DES-EDE3-CBC" => Ok(Self::DesEde3),
            other => Err(format!(
                "unsupported encrypted PEM cipher '{}'",
                sanitize_label(other)
            )),
        }
    }

    fn key_len(self) -> usize {
        match self {
            Self::Aes128 => 16,
            Self::Aes192 => 24,
            Self::Aes256 => 32,
            Self::DesEde3 => 24,
        }
    }

    fn iv_len(self) -> usize {
        match self {
            Self::Aes128 | Self::Aes192 | Self::Aes256 => 16,
            Self::DesEde3 => 8,
        }
    }
}

/// Decode a PEM/PKCS#8 private key from `contents`.
///
/// Returns `Ok(None)` when `contents` has no PEM begin marker so the caller
/// can report the original OpenSSH loader error.
pub(super) fn load_pem_key(
    path: &Path,
    contents: &str,
    passphrase: Option<&str>,
) -> Result<Option<PrivateKey>, String> {
    let Some(block) = parse_pem_block(contents).map_err(|detail| key_load_error(path, detail))?
    else {
        return Ok(None);
    };

    let passphrase = passphrase.filter(|value| !value.is_empty());
    let key = match block.label {
        "ENCRYPTED PRIVATE KEY" => decrypt_pkcs8_key(path, &block, passphrase)?,
        "PRIVATE KEY" => {
            decode_maybe_legacy_encrypted(path, &block, passphrase, |der, encrypted| {
                decode_pkcs8_der(der, encrypted)
            })?
        }
        "RSA PRIVATE KEY" => {
            decode_maybe_legacy_encrypted(path, &block, passphrase, |der, encrypted| {
                decode_rsa_pkcs1_der(der).map_err(|_| {
                    if encrypted {
                        Pkcs8DecodeError::DecryptFailed
                    } else {
                        Pkcs8DecodeError::Invalid
                    }
                })
            })?
        }
        "EC PRIVATE KEY" => {
            decode_maybe_legacy_encrypted(path, &block, passphrase, |der, encrypted| {
                decode_ec_sec1_der(der).map_err(|_| {
                    if encrypted {
                        Pkcs8DecodeError::DecryptFailed
                    } else {
                        Pkcs8DecodeError::Invalid
                    }
                })
            })?
        }
        other => {
            return Err(key_load_error(
                path,
                format!(
                    "unsupported PEM private key label '{}'",
                    sanitize_label(other)
                ),
            ));
        }
    };
    Ok(Some(key))
}

fn decode_maybe_legacy_encrypted(
    path: &Path,
    block: &PemBlock<'_>,
    passphrase: Option<&str>,
    decode: impl FnOnce(&[u8], bool) -> Result<PrivateKey, Pkcs8DecodeError>,
) -> Result<PrivateKey, String> {
    let legacy_encrypted =
        legacy_pem_encrypted(block).map_err(|detail| key_load_error(path, detail))?;
    let encrypted = legacy_encrypted || block.label == "ENCRYPTED PRIVATE KEY";
    let der = if legacy_encrypted {
        decrypt_legacy_pem(path, block, passphrase)?
    } else {
        Zeroizing::new(block.der.clone())
    };
    decode(&der, encrypted).map_err(|error| match error {
        Pkcs8DecodeError::DecryptFailed => decrypt_error(path),
        Pkcs8DecodeError::Invalid => key_load_error(path, "invalid private key data"),
        Pkcs8DecodeError::Unsupported(detail) => key_load_error(path, detail),
    })
}

/// Decode an `ENCRYPTED PRIVATE KEY` (PKCS#8) block.
fn decrypt_pkcs8_key(
    path: &Path,
    block: &PemBlock<'_>,
    passphrase: Option<&str>,
) -> Result<PrivateKey, String> {
    let Some(passphrase) = passphrase else {
        return Err(passphrase_required_error(path));
    };
    let encrypted = pkcs8::EncryptedPrivateKeyInfoRef::try_from(block.der.as_slice())
        .map_err(|_| key_load_error(path, "invalid encrypted PKCS#8 private key"))?;
    let decrypted = encrypted
        .decrypt(passphrase.as_bytes())
        .map_err(|error| map_pkcs8_decrypt_error(path, error))?;
    decode_pkcs8_der(decrypted.as_bytes(), true).map_err(|error| match error {
        Pkcs8DecodeError::DecryptFailed | Pkcs8DecodeError::Invalid => decrypt_error(path),
        Pkcs8DecodeError::Unsupported(detail) => key_load_error(path, detail),
    })
}

fn map_pkcs8_decrypt_error(path: &Path, error: pkcs8::Error) -> String {
    match error {
        pkcs8::Error::EncryptedPrivateKey(pkcs8::pkcs5::Error::UnsupportedAlgorithm { oid }) => {
            key_load_error(
                path,
                format!("unsupported encrypted PKCS#8 algorithm ({oid})"),
            )
        }
        pkcs8::Error::EncryptedPrivateKey(pkcs8::pkcs5::Error::NoPbes1CryptSupport) => {
            key_load_error(path, "unsupported encrypted PKCS#8 algorithm (PBES1)")
        }
        pkcs8::Error::EncryptedPrivateKey(pkcs8::pkcs5::Error::AlgorithmParametersInvalid {
            oid,
        }) => key_load_error(
            path,
            format!("invalid encrypted PKCS#8 parameters for algorithm {oid}"),
        ),
        _ => decrypt_error(path),
    }
}

fn legacy_pem_encrypted(block: &PemBlock<'_>) -> Result<bool, String> {
    let proc_type = block.header("Proc-Type");
    let dek_info = block.header("DEK-Info");
    if let Some(proc_type) = proc_type {
        let normalized = proc_type
            .split(',')
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(",");
        match normalized.to_ascii_uppercase().as_str() {
            "4,ENCRYPTED" => {}
            "4,MIC-ONLY" | "4,MIC-CLEAR" => {
                return Err("unsupported PEM Proc-Type (MIC-only keys are not supported)".into());
            }
            _ => return Err("invalid or unsupported PEM Proc-Type header".into()),
        }
        if dek_info.is_none() {
            return Err("encrypted PEM key is missing the DEK-Info header".into());
        }
        return Ok(true);
    }
    Ok(dek_info.is_some())
}

fn decrypt_legacy_pem(
    path: &Path,
    block: &PemBlock<'_>,
    passphrase: Option<&str>,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let Some(passphrase) = passphrase else {
        return Err(passphrase_required_error(path));
    };
    let dek_info = block
        .header("DEK-Info")
        .ok_or_else(|| key_load_error(path, "encrypted PEM key is missing the DEK-Info header"))?;
    let (cipher_name, iv_hex) = dek_info
        .split_once(',')
        .ok_or_else(|| key_load_error(path, "invalid PEM DEK-Info header"))?;
    let cipher = PemCipher::parse(cipher_name).map_err(|detail| key_load_error(path, detail))?;
    let iv =
        decode_hex(iv_hex.trim()).ok_or_else(|| key_load_error(path, "invalid PEM DEK-Info IV"))?;
    if iv.len() != cipher.iv_len() {
        return Err(key_load_error(path, "invalid PEM DEK-Info IV length"));
    }
    // Legacy PEM encryption uses EvpBytesToKey with MD5 and the IV's first
    // 8 bytes as the salt (the IV itself is taken from DEK-Info).
    let key = evp_bytes_to_key_md5(passphrase.as_bytes(), &iv[..8], cipher.key_len());
    decrypt_legacy_cbc(cipher, &key, &iv, &block.der).map_err(|()| decrypt_error(path))
}

fn evp_bytes_to_key_md5(password: &[u8], salt: &[u8], key_len: usize) -> Zeroizing<Vec<u8>> {
    use md5::{Digest, Md5};

    let mut out = Zeroizing::new(Vec::with_capacity(key_len));
    let mut previous = Zeroizing::new(Vec::<u8>::new());
    while out.len() < key_len {
        let mut hasher = Md5::new();
        hasher.update(previous.as_slice());
        hasher.update(password);
        hasher.update(salt);
        let digest = hasher.finalize();
        previous.clear();
        previous.extend_from_slice(&digest);
        out.extend_from_slice(&digest);
    }
    out.truncate(key_len);
    out
}

fn decrypt_legacy_cbc(
    cipher: PemCipher,
    key: &[u8],
    iv: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ()> {
    match cipher {
        PemCipher::Aes128 => decrypt_cbc::<aes::Aes128>(key, iv, ciphertext),
        PemCipher::Aes192 => decrypt_cbc::<aes::Aes192>(key, iv, ciphertext),
        PemCipher::Aes256 => decrypt_cbc::<aes::Aes256>(key, iv, ciphertext),
        PemCipher::DesEde3 => decrypt_cbc::<des::TdesEde3>(key, iv, ciphertext),
    }
}

fn decrypt_cbc<C>(key: &[u8], iv: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()>
where
    C: BlockCipherDecrypt + KeyInit,
{
    let decryptor = cbc::Decryptor::<C>::new_from_slices(key, iv).map_err(|_| ())?;
    let mut buffer = Zeroizing::new(ciphertext.to_vec());
    let len = decryptor
        .decrypt_padded::<Pkcs7>(&mut buffer[..])
        .map_err(|_| ())?
        .len();
    buffer.truncate(len);
    Ok(buffer)
}

enum Pkcs8DecodeError {
    DecryptFailed,
    Invalid,
    Unsupported(String),
}

fn decode_pkcs8_der(der: &[u8], encrypted: bool) -> Result<PrivateKey, Pkcs8DecodeError> {
    let info = PrivateKeyInfoRef::try_from(der).map_err(|_| {
        if encrypted {
            Pkcs8DecodeError::DecryptFailed
        } else {
            Pkcs8DecodeError::Invalid
        }
    })?;
    let invalid = || {
        if encrypted {
            Pkcs8DecodeError::DecryptFailed
        } else {
            Pkcs8DecodeError::Invalid
        }
    };
    if info.algorithm.oid == RSA_ENCRYPTION_OID {
        let key = rsa::PrivateKey::from_pkcs8_der(der).map_err(|_| invalid())?;
        let keypair = RsaKeypair::try_from(key).map_err(|_| invalid())?;
        return Ok(PrivateKey::from(keypair));
    }
    if info.algorithm.oid == EC_PUBLIC_KEY_OID {
        return decode_ec_pkcs8_der(der).map_err(|_| invalid());
    }
    if info.algorithm.oid == ED25519_OID {
        let keypair_bytes =
            ed25519_dalek::pkcs8::KeypairBytes::from_pkcs8_der(der).map_err(|_| invalid())?;
        let signing_key =
            ed25519_dalek::SigningKey::try_from(&keypair_bytes).map_err(|_| invalid())?;
        return Ok(PrivateKey::from(Ed25519Keypair::from(signing_key)));
    }
    Err(Pkcs8DecodeError::Unsupported(format!(
        "unsupported PKCS#8 private key algorithm ({})",
        info.algorithm.oid
    )))
}

fn decode_rsa_pkcs1_der(der: &[u8]) -> Result<PrivateKey, ()> {
    use rsa::pkcs1::DecodeRsaPrivateKey;

    let key = rsa::PrivateKey::from_pkcs1_der(der).map_err(|_| ())?;
    let keypair = RsaKeypair::try_from(key).map_err(|_| ())?;
    Ok(PrivateKey::from(keypair))
}

fn decode_ec_sec1_der(der: &[u8]) -> Result<PrivateKey, ()> {
    if let Ok(secret) = p256::SecretKey::from_sec1_der(der) {
        return Ok(ec_private_key_from_p256(secret));
    }
    if let Ok(secret) = p384::SecretKey::from_sec1_der(der) {
        return Ok(ec_private_key_from_p384(secret));
    }
    if let Ok(secret) = p521::SecretKey::from_sec1_der(der) {
        return Ok(ec_private_key_from_p521(secret));
    }
    Err(())
}

fn decode_ec_pkcs8_der(der: &[u8]) -> Result<PrivateKey, ()> {
    if let Ok(secret) = p256::SecretKey::from_pkcs8_der(der) {
        return Ok(ec_private_key_from_p256(secret));
    }
    if let Ok(secret) = p384::SecretKey::from_pkcs8_der(der) {
        return Ok(ec_private_key_from_p384(secret));
    }
    if let Ok(secret) = p521::SecretKey::from_pkcs8_der(der) {
        return Ok(ec_private_key_from_p521(secret));
    }
    Err(())
}

fn ec_private_key_from_p256(secret: p256::SecretKey) -> PrivateKey {
    use p256::elliptic_curve::sec1::ToSec1Point;

    PrivateKey::from(EcdsaKeypair::NistP256 {
        public: secret.public_key().to_sec1_point(false),
        private: secret.into(),
    })
}

fn ec_private_key_from_p384(secret: p384::SecretKey) -> PrivateKey {
    use p384::elliptic_curve::sec1::ToSec1Point;

    PrivateKey::from(EcdsaKeypair::NistP384 {
        public: secret.public_key().to_sec1_point(false),
        private: secret.into(),
    })
}

fn ec_private_key_from_p521(secret: p521::SecretKey) -> PrivateKey {
    use p521::elliptic_curve::sec1::ToSec1Point;

    PrivateKey::from(EcdsaKeypair::NistP521 {
        public: secret.public_key().to_sec1_point(false),
        private: secret.into(),
    })
}

/// Parse the first PEM block in `contents`.
///
/// Returns `Ok(None)` when no `-----BEGIN ` line is present. Malformed PEM
/// blocks return an error detail that contains no key material.
fn parse_pem_block(contents: &str) -> Result<Option<PemBlock<'_>>, String> {
    let mut lines = contents.lines();
    let label = loop {
        let Some(line) = lines.next() else {
            return Ok(None);
        };
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("-----BEGIN ") {
            let Some(label) = rest.strip_suffix("-----") else {
                return Err("malformed PEM begin marker".to_string());
            };
            if label.is_empty() {
                return Err("malformed PEM begin marker".to_string());
            }
            break label;
        }
    };

    let mut headers = Vec::new();
    let mut body = String::new();
    let mut in_headers = true;
    let mut ended = false;
    for line in lines {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("-----END ") {
            let end_label = rest
                .strip_suffix("-----")
                .ok_or_else(|| "malformed PEM end marker".to_string())?;
            if end_label != label {
                return Err("PEM end marker does not match begin marker".to_string());
            }
            ended = true;
            break;
        }
        if trimmed.is_empty() {
            if !headers.is_empty() || body.is_empty() {
                in_headers = false;
            }
            continue;
        }
        if in_headers {
            if let Some((name, value)) = trimmed.split_once(':') {
                let name = name.trim();
                if name.is_empty() {
                    return Err("malformed PEM header".to_string());
                }
                headers.push((name, value.trim()));
                continue;
            }
            in_headers = false;
        }
        for ch in trimmed.chars() {
            if ch.is_ascii_whitespace() {
                continue;
            }
            if !ch.is_ascii() {
                return Err("PEM body contains non-ASCII characters".to_string());
            }
            body.push(ch);
        }
    }
    if !ended {
        return Err("PEM block is missing its end marker".to_string());
    }
    if body.is_empty() {
        return Err("PEM block has no base64 data".to_string());
    }
    let der = STANDARD
        .decode(body.as_bytes())
        .map_err(|_| "PEM body is not valid base64".to_string())?;
    Ok(Some(PemBlock {
        label,
        headers,
        der,
    }))
}

fn decode_hex(value: &str) -> Option<Vec<u8>> {
    let (pairs, remainder) = value.as_bytes().as_chunks::<2>();
    if pairs.is_empty() || !remainder.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(pairs.len());
    for &[hi_byte, lo_byte] in pairs {
        let hi = hex_nibble(hi_byte)?;
        let lo = hex_nibble(lo_byte)?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn sanitize_label(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ' '))
        .take(64)
        .collect()
}

fn key_load_error(path: &Path, detail: impl std::fmt::Display) -> String {
    format!("Failed to load key file {}: {detail}", path.display())
}

fn decrypt_error(path: &Path) -> String {
    format!(
        "Failed to decrypt key file {}: wrong passphrase or invalid key data",
        path.display()
    )
}

fn passphrase_required_error(path: &Path) -> String {
    format!(
        "Key file is passphrase-protected (enter the key passphrase): {}",
        path.display()
    )
}
