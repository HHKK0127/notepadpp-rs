//! Private key decoding for SFTP public key authentication.
//!
//! This module decodes PEM and PKCS#8 private keys that `russh` does not
//! decrypt itself without its PPK/argon2 feature:
//!
//! - traditional PEM encrypted keys (`Proc-Type: 4,ENCRYPTED` and `DEK-Info`)
//!   for PKCS#1 RSA and SEC1 ECDSA keys, using OpenSSL's EVP_BytesToKey (MD5
//!   with the first 8 IV bytes as salt) and AES-128/192/256-CBC, DES-EDE3-CBC,
//!   DES-CBC, or RC2-CBC (RC2-40/64-CBC with matching effective key bits);
//! - PKCS#8 encrypted keys (`ENCRYPTED PRIVATE KEY`), using PKCS#5 PBES2 with
//!   PBKDF2 (HMAC-SHA1/SHA-2) or scrypt and AES-CBC or 3DES-CBC, PKCS#5 PBES1
//!   with PBKDF1 (MD2/MD5/SHA-1) and DES-CBC or RC2-CBC, or PKCS#12 PBE with
//!   SHA-1 and 3-key/2-key 3DES, 128/40-bit RC2-CBC, or 128/40-bit RC4;
//! - unencrypted PEM/PKCS#8 RSA, ECDSA (P-256/P-384/P-521) and Ed25519 keys;
//! - OpenSSH private keys (`OPENSSH PRIVATE KEY`), including passphrase-
//!   encrypted keys, converted to PKCS#8/SEC1 DER for FTPS client authentication
//!   (RSA, Ed25519 and ECDSA P-256/P-384; other key types are rejected).
//!
//! RC2 effective key bits are derived the way OpenSSL does when the cipher
//! name does not carry them: 128 bits (16-byte key) for `RC2-CBC`, 40 bits
//! (5-byte key) for `RC2-40-CBC`, and 64 bits (8-byte key) for `RC2-64-CBC`;
//! PKCS#5 PBES1 RC2-CBC uses a 64-bit effective key and PKCS#12 RC2 uses
//! 128-bit or 40-bit effective keys as named by the algorithm OID.
//!
//! Error messages never include key contents or passphrases. Unsupported
//! formats/algorithms are rejected with a clear message.

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::{
    BlockCipherDecrypt, BlockModeDecrypt, InnerIvInit, KeyInit, KeyIvInit, block_padding::Pkcs7,
};
use pkcs8::der::Decode as _;
use pkcs8::der::asn1::{AnyRef, OctetStringRef};
use pkcs8::{
    AlgorithmIdentifierRef, DecodePrivateKey, EncodePrivateKey as _, ObjectIdentifier,
    PrivateKeyInfoRef,
};
use ssh_key::PrivateKey;
use ssh_key::private::{EcdsaKeypair, Ed25519Keypair, KeypairData, RsaKeypair};
use zeroize::{Zeroize, Zeroizing};

const RSA_ENCRYPTION_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const EC_PUBLIC_KEY_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const ED25519_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");

const PBES2_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.13");
const PBE_WITH_MD2_AND_DES_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.1");
const PBE_WITH_MD5_AND_DES_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.3");
const PBE_WITH_MD2_AND_RC2_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.4");
const PBE_WITH_MD5_AND_RC2_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.6");
const PBE_WITH_SHA1_AND_DES_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.10");
const PBE_WITH_SHA1_AND_RC2_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.11");

const PBE_WITH_SHA1_AND_128_BIT_RC4_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.12.1.1");
const PBE_WITH_SHA1_AND_40_BIT_RC4_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.12.1.2");
const PBE_WITH_SHA1_AND_3_KEY_TRIPLE_DES_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.12.1.3");
const PBE_WITH_SHA1_AND_2_KEY_TRIPLE_DES_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.12.1.4");
const PBE_WITH_SHA1_AND_128_BIT_RC2_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.12.1.5");
const PBE_WITH_SHA1_AND_40_BIT_RC2_CBC_OID: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.12.1.6");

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
    DesCbc,
    Rc2Cbc,
    Rc2_40Cbc,
    Rc2_64Cbc,
}

impl PemCipher {
    fn parse(name: &str) -> Result<Self, String> {
        match name.trim().to_ascii_uppercase().as_str() {
            "AES-128-CBC" => Ok(Self::Aes128),
            "AES-192-CBC" => Ok(Self::Aes192),
            "AES-256-CBC" => Ok(Self::Aes256),
            "DES-EDE3-CBC" => Ok(Self::DesEde3),
            "DES-CBC" => Ok(Self::DesCbc),
            "RC2-CBC" => Ok(Self::Rc2Cbc),
            "RC2-40-CBC" => Ok(Self::Rc2_40Cbc),
            "RC2-64-CBC" => Ok(Self::Rc2_64Cbc),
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
            Self::DesCbc => 8,
            Self::Rc2Cbc => 16,
            Self::Rc2_40Cbc => 5,
            Self::Rc2_64Cbc => 8,
        }
    }

    fn iv_len(self) -> usize {
        match self {
            Self::Aes128 | Self::Aes192 | Self::Aes256 => 16,
            Self::DesEde3 | Self::DesCbc | Self::Rc2Cbc | Self::Rc2_40Cbc | Self::Rc2_64Cbc => 8,
        }
    }
}

/// DER-encoded private key used for TLS client authentication (FTPS).
///
/// The buffers are wrapped in [`Zeroizing`] so decrypted key material is
/// cleared on drop.
pub(super) enum PemPrivateKeyDer {
    Pkcs1(Zeroizing<Vec<u8>>),
    Pkcs8(Zeroizing<Vec<u8>>),
    Sec1(Zeroizing<Vec<u8>>),
}

impl PemPrivateKeyDer {
    /// Borrow the DER-encoded key bytes without copying them into a plain buffer.
    #[cfg(test)]
    pub(super) fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Pkcs1(bytes) | Self::Pkcs8(bytes) | Self::Sec1(bytes) => bytes.as_slice(),
        }
    }
}

impl Zeroize for PemPrivateKeyDer {
    fn zeroize(&mut self) {
        match self {
            Self::Pkcs1(bytes) | Self::Pkcs8(bytes) | Self::Sec1(bytes) => bytes.zeroize(),
        }
    }
}

/// Outcome of decoding an OpenSSH private key without exposing key details.
pub(super) enum OpenSshKeyError {
    Invalid,
    PassphraseRequired,
    DecryptFailed,
}

/// Decode an OpenSSH private key and decrypt it with `passphrase` when needed.
///
/// Shared by SFTP key loading and FTPS client authentication. Error variants
/// distinguish invalid key data, a missing passphrase and a wrong passphrase.
pub(super) fn load_openssh_private_key(
    contents: &str,
    passphrase: Option<&str>,
) -> Result<PrivateKey, OpenSshKeyError> {
    let key = PrivateKey::from_openssh(contents).map_err(|_| OpenSshKeyError::Invalid)?;
    if !key.is_encrypted() {
        return Ok(key);
    }
    let Some(passphrase) = passphrase.filter(|value| !value.is_empty()) else {
        return Err(OpenSshKeyError::PassphraseRequired);
    };
    key.decrypt(passphrase.as_bytes())
        .map_err(|_| OpenSshKeyError::DecryptFailed)
}

/// Decode a PEM or OpenSSH private key to DER for TLS client authentication.
///
/// Supports the same unencrypted and encrypted PEM/PKCS#8 formats as
/// [`load_pem_key`] (PKCS#8, PKCS#1 RSA, SEC1 EC, legacy `Proc-Type`
/// encryption and encrypted PKCS#8) plus OpenSSH private keys (RSA, Ed25519
/// and ECDSA P-256/P-384 are converted to PKCS#8/SEC1 DER for rustls). Returns
/// `Ok(None)` when `contents` has no PEM begin marker.
pub(super) fn load_tls_client_key_der(
    path: &Path,
    contents: &str,
    passphrase: Option<&str>,
) -> Result<Option<PemPrivateKeyDer>, String> {
    let Some(block) = parse_pem_block(contents).map_err(|detail| key_load_error(path, detail))?
    else {
        return Ok(None);
    };

    let passphrase = passphrase.filter(|value| !value.is_empty());
    let key = match block.label {
        "ENCRYPTED PRIVATE KEY" => {
            let der = decrypt_pkcs8_der(path, &block, passphrase)?;
            validate_pkcs8_der(path, der.as_slice(), true)?;
            PemPrivateKeyDer::Pkcs8(der)
        }
        "PRIVATE KEY" => {
            let (der, encrypted) = decrypt_maybe_legacy_der(path, &block, passphrase)?;
            validate_pkcs8_der(path, der.as_slice(), encrypted)?;
            PemPrivateKeyDer::Pkcs8(der)
        }
        "RSA PRIVATE KEY" => {
            let (der, encrypted) = decrypt_maybe_legacy_der(path, &block, passphrase)?;
            use rsa::pkcs1::DecodeRsaPrivateKey;
            rsa::PrivateKey::from_pkcs1_der(der.as_slice()).map_err(|_| {
                if encrypted {
                    decrypt_error(path)
                } else {
                    key_load_error(path, "invalid private key data")
                }
            })?;
            PemPrivateKeyDer::Pkcs1(der)
        }
        "EC PRIVATE KEY" => {
            let (der, encrypted) = decrypt_maybe_legacy_der(path, &block, passphrase)?;
            validate_sec1_der(path, der.as_slice(), encrypted)?;
            PemPrivateKeyDer::Sec1(der)
        }
        "OPENSSH PRIVATE KEY" => {
            let key =
                load_openssh_private_key(contents, passphrase).map_err(|error| match error {
                    OpenSshKeyError::Invalid => {
                        key_load_error(path, "invalid OpenSSH private key data")
                    }
                    OpenSshKeyError::PassphraseRequired => passphrase_required_error(path),
                    OpenSshKeyError::DecryptFailed => decrypt_error(path),
                })?;
            openssh_key_to_tls_der(path, &key)?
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

/// Convert a decrypted OpenSSH private key to DER formats rustls can use.
fn openssh_key_to_tls_der(path: &Path, key: &PrivateKey) -> Result<PemPrivateKeyDer, String> {
    let invalid = || key_load_error(path, "invalid OpenSSH private key data");
    match key.key_data() {
        KeypairData::Rsa(keypair) => {
            let private = rsa::PrivateKey::try_from(keypair).map_err(|_| invalid())?;
            let der = private.to_pkcs8_der().map_err(|_| invalid())?;
            Ok(PemPrivateKeyDer::Pkcs8(Zeroizing::new(
                der.as_bytes().to_vec(),
            )))
        }
        KeypairData::Ecdsa(keypair) => {
            let der = match keypair {
                EcdsaKeypair::NistP256 { private, .. } => {
                    let secret =
                        p256::SecretKey::from_slice(private.as_slice()).map_err(|_| invalid())?;
                    secret.to_sec1_der().map_err(|_| invalid())?
                }
                EcdsaKeypair::NistP384 { private, .. } => {
                    let secret =
                        p384::SecretKey::from_slice(private.as_slice()).map_err(|_| invalid())?;
                    secret.to_sec1_der().map_err(|_| invalid())?
                }
                EcdsaKeypair::NistP521 { .. } => {
                    return Err(unsupported_openssh_key_error(path, key.algorithm()));
                }
            };
            Ok(PemPrivateKeyDer::Sec1(der))
        }
        KeypairData::Ed25519(keypair) => {
            let signing = ed25519_dalek::SigningKey::from(&keypair.private);
            let der = signing.to_pkcs8_der().map_err(|_| invalid())?;
            Ok(PemPrivateKeyDer::Pkcs8(Zeroizing::new(
                der.as_bytes().to_vec(),
            )))
        }
        _ => Err(unsupported_openssh_key_error(path, key.algorithm())),
    }
}

fn unsupported_openssh_key_error(path: &Path, algorithm: ssh_key::Algorithm) -> String {
    key_load_error(
        path,
        format!(
            "unsupported OpenSSH private key type '{}' for TLS client authentication \
             (supported: RSA, ECDSA P-256/P-384, Ed25519)",
            sanitize_label(algorithm.as_ref())
        ),
    )
}

fn validate_pkcs8_der(path: &Path, der: &[u8], encrypted: bool) -> Result<(), String> {
    PrivateKeyInfoRef::try_from(der)
        .map(|_| ())
        .map_err(|_| invalid_key_error(path, encrypted))
}

fn validate_sec1_der(path: &Path, der: &[u8], encrypted: bool) -> Result<(), String> {
    if p256::SecretKey::from_sec1_der(der).is_ok()
        || p384::SecretKey::from_sec1_der(der).is_ok()
        || p521::SecretKey::from_sec1_der(der).is_ok()
    {
        Ok(())
    } else {
        Err(invalid_key_error(path, encrypted))
    }
}

fn invalid_key_error(path: &Path, encrypted: bool) -> String {
    if encrypted {
        decrypt_error(path)
    } else {
        key_load_error(path, "invalid private key data")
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
    let (der, encrypted) = decrypt_maybe_legacy_der(path, block, passphrase)?;
    decode(&der, encrypted).map_err(|error| match error {
        Pkcs8DecodeError::DecryptFailed => decrypt_error(path),
        Pkcs8DecodeError::Invalid => key_load_error(path, "invalid private key data"),
        Pkcs8DecodeError::Unsupported(detail) => key_load_error(path, detail),
    })
}

fn decrypt_maybe_legacy_der(
    path: &Path,
    block: &PemBlock<'_>,
    passphrase: Option<&str>,
) -> Result<(Zeroizing<Vec<u8>>, bool), String> {
    let legacy_encrypted =
        legacy_pem_encrypted(block).map_err(|detail| key_load_error(path, detail))?;
    let encrypted = legacy_encrypted || block.label == "ENCRYPTED PRIVATE KEY";
    let der = if legacy_encrypted {
        decrypt_legacy_pem(path, block, passphrase)?
    } else {
        Zeroizing::new(block.der.clone())
    };
    Ok((der, encrypted))
}

/// Decrypt an `ENCRYPTED PRIVATE KEY` (PKCS#8) block to PKCS#8 DER.
fn decrypt_pkcs8_der(
    path: &Path,
    block: &PemBlock<'_>,
    passphrase: Option<&str>,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let Some(passphrase) = passphrase else {
        return Err(passphrase_required_error(path));
    };
    let (algorithm, encrypted_data) = parse_encrypted_pkcs8(&block.der)
        .map_err(|()| key_load_error(path, "invalid encrypted PKCS#8 private key"))?;
    decrypt_pkcs8_data(path, algorithm, encrypted_data, passphrase.as_bytes())
}

/// Decode an `ENCRYPTED PRIVATE KEY` (PKCS#8) block.
fn decrypt_pkcs8_key(
    path: &Path,
    block: &PemBlock<'_>,
    passphrase: Option<&str>,
) -> Result<PrivateKey, String> {
    let decrypted = decrypt_pkcs8_der(path, block, passphrase)?;
    decode_pkcs8_der(decrypted.as_slice(), true).map_err(|error| match error {
        Pkcs8DecodeError::DecryptFailed | Pkcs8DecodeError::Invalid => decrypt_error(path),
        Pkcs8DecodeError::Unsupported(detail) => key_load_error(path, detail),
    })
}

fn parse_encrypted_pkcs8(der: &[u8]) -> Result<(AlgorithmIdentifierRef<'_>, &[u8]), ()> {
    let any = AnyRef::from_der(der).map_err(|_| ())?;
    any.sequence(|reader| -> Result<_, pkcs8::der::Error> {
        let algorithm = AlgorithmIdentifierRef::decode(reader)?;
        let encrypted_data = <&OctetStringRef>::decode(reader)?;
        Ok((algorithm, encrypted_data.as_bytes()))
    })
    .map_err(|_| ())
}

fn decrypt_pkcs8_data(
    path: &Path,
    algorithm: AlgorithmIdentifierRef<'_>,
    encrypted_data: &[u8],
    passphrase: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    match algorithm.oid {
        PBES2_OID => {
            let scheme = pkcs8::pkcs5::EncryptionScheme::try_from(algorithm)
                .map_err(|_| key_load_error(path, "invalid encrypted PKCS#8 parameters"))?;
            scheme
                .decrypt(passphrase, encrypted_data)
                .map(Zeroizing::new)
                .map_err(|error| map_pkcs5_decrypt_error(path, error))
        }
        PBE_WITH_MD2_AND_DES_CBC_OID => decrypt_pbes1(
            path,
            Pbkdf1Digest::Md2,
            PbeCipher::DesCbc,
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_MD5_AND_DES_CBC_OID => decrypt_pbes1(
            path,
            Pbkdf1Digest::Md5,
            PbeCipher::DesCbc,
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_SHA1_AND_DES_CBC_OID => decrypt_pbes1(
            path,
            Pbkdf1Digest::Sha1,
            PbeCipher::DesCbc,
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_MD2_AND_RC2_CBC_OID => decrypt_pbes1(
            path,
            Pbkdf1Digest::Md2,
            PbeCipher::Rc2 { effective_bits: 64 },
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_MD5_AND_RC2_CBC_OID => decrypt_pbes1(
            path,
            Pbkdf1Digest::Md5,
            PbeCipher::Rc2 { effective_bits: 64 },
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_SHA1_AND_RC2_CBC_OID => decrypt_pbes1(
            path,
            Pbkdf1Digest::Sha1,
            PbeCipher::Rc2 { effective_bits: 64 },
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_SHA1_AND_3_KEY_TRIPLE_DES_CBC_OID => decrypt_pkcs12_pbe(
            path,
            Pkcs12Cipher::TdesEde3,
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_SHA1_AND_2_KEY_TRIPLE_DES_CBC_OID => decrypt_pkcs12_pbe(
            path,
            Pkcs12Cipher::TdesEde2,
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_SHA1_AND_128_BIT_RC2_CBC_OID => decrypt_pkcs12_pbe(
            path,
            Pkcs12Cipher::Rc2 {
                key_len: 16,
                effective_bits: 128,
            },
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_SHA1_AND_40_BIT_RC2_CBC_OID => decrypt_pkcs12_pbe(
            path,
            Pkcs12Cipher::Rc2 {
                key_len: 5,
                effective_bits: 40,
            },
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_SHA1_AND_128_BIT_RC4_OID => decrypt_pkcs12_pbe(
            path,
            Pkcs12Cipher::Rc4 { key_len: 16 },
            algorithm,
            passphrase,
            encrypted_data,
        ),
        PBE_WITH_SHA1_AND_40_BIT_RC4_OID => decrypt_pkcs12_pbe(
            path,
            Pkcs12Cipher::Rc4 { key_len: 5 },
            algorithm,
            passphrase,
            encrypted_data,
        ),
        oid => Err(key_load_error(
            path,
            format!("unsupported encrypted PKCS#8 algorithm ({oid})"),
        )),
    }
}

fn map_pkcs5_decrypt_error(path: &Path, error: pkcs8::pkcs5::Error) -> String {
    match error {
        pkcs8::pkcs5::Error::UnsupportedAlgorithm { oid } => key_load_error(
            path,
            format!("unsupported encrypted PKCS#8 algorithm ({oid})"),
        ),
        pkcs8::pkcs5::Error::NoPbes1CryptSupport => {
            key_load_error(path, "unsupported encrypted PKCS#8 algorithm (PBES1)")
        }
        pkcs8::pkcs5::Error::AlgorithmParametersInvalid { oid } => key_load_error(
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
        PemCipher::DesCbc => decrypt_cbc::<des::Des>(key, iv, ciphertext),
        // OpenSSL's legacy PEM modes derive RC2 effective key bits from the
        // cipher's fixed key length: 16 bytes -> 128 bits, 5 -> 40, 8 -> 64.
        PemCipher::Rc2Cbc => decrypt_rc2_cbc(key, 128, iv, ciphertext),
        PemCipher::Rc2_40Cbc => decrypt_rc2_cbc(key, 40, iv, ciphertext),
        PemCipher::Rc2_64Cbc => decrypt_rc2_cbc(key, 64, iv, ciphertext),
    }
}

fn decrypt_cbc<C>(key: &[u8], iv: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()>
where
    C: BlockCipherDecrypt + KeyInit,
{
    let decryptor = cbc::Decryptor::<C>::new_from_slices(key, iv).map_err(|_| ())?;
    decrypt_padded_cbc(decryptor, ciphertext)
}

fn decrypt_rc2_cbc(
    key: &[u8],
    effective_bits: usize,
    iv: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ()> {
    let cipher = rc2::Rc2::new_with_eff_key_len(key, effective_bits);
    let decryptor = cbc::Decryptor::<rc2::Rc2>::inner_iv_slice_init(cipher, iv).map_err(|_| ())?;
    decrypt_padded_cbc(decryptor, ciphertext)
}

fn decrypt_padded_cbc<M>(decryptor: M, ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()>
where
    M: BlockModeDecrypt,
{
    let mut buffer = Zeroizing::new(ciphertext.to_vec());
    let len = decryptor
        .decrypt_padded::<Pkcs7>(&mut buffer[..])
        .map_err(|_| ())?
        .len();
    buffer.truncate(len);
    Ok(buffer)
}

#[derive(Clone, Copy)]
enum Pbkdf1Digest {
    Md2,
    Md5,
    Sha1,
}

#[derive(Clone, Copy)]
enum PbeCipher {
    DesCbc,
    Rc2 { effective_bits: usize },
}

#[derive(Clone, Copy)]
enum Pkcs12Cipher {
    TdesEde3,
    TdesEde2,
    Rc2 {
        key_len: usize,
        effective_bits: usize,
    },
    Rc4 {
        key_len: usize,
    },
}

struct PbeParameters {
    salt: Vec<u8>,
    iterations: u32,
}

fn parse_pbe_parameters(algorithm: AlgorithmIdentifierRef<'_>) -> Result<PbeParameters, String> {
    let parameters = algorithm
        .parameters
        .ok_or_else(|| "encrypted PKCS#8 key is missing PBE parameters".to_string())?;
    let (salt, iterations) = parameters
        .sequence(|reader| -> Result<_, pkcs8::der::Error> {
            let salt = <&OctetStringRef>::decode(reader)?;
            let iterations = u32::decode(reader)?;
            Ok((salt.as_bytes().to_vec(), iterations))
        })
        .map_err(|_| "invalid encrypted PKCS#8 PBE parameters".to_string())?;
    if iterations == 0 {
        return Err("invalid encrypted PKCS#8 PBE parameters (zero iteration count)".to_string());
    }
    Ok(PbeParameters { salt, iterations })
}

fn decrypt_pbes1(
    path: &Path,
    digest: Pbkdf1Digest,
    cipher: PbeCipher,
    algorithm: AlgorithmIdentifierRef<'_>,
    passphrase: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let params = parse_pbe_parameters(algorithm).map_err(|detail| key_load_error(path, detail))?;
    let dk = match digest {
        Pbkdf1Digest::Md2 => pbkdf1_md2(passphrase, &params.salt, params.iterations),
        Pbkdf1Digest::Md5 => pbkdf1_md5(passphrase, &params.salt, params.iterations),
        Pbkdf1Digest::Sha1 => pbkdf1_sha1(passphrase, &params.salt, params.iterations),
    };
    let key = &dk[..8];
    let iv = &dk[8..16];
    let plaintext = match cipher {
        PbeCipher::DesCbc => decrypt_cbc::<des::Des>(key, iv, ciphertext),
        PbeCipher::Rc2 { effective_bits } => decrypt_rc2_cbc(key, effective_bits, iv, ciphertext),
    };
    plaintext.map_err(|()| decrypt_error(path))
}

fn decrypt_pkcs12_pbe(
    path: &Path,
    cipher: Pkcs12Cipher,
    algorithm: AlgorithmIdentifierRef<'_>,
    passphrase: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let params = parse_pbe_parameters(algorithm).map_err(|detail| key_load_error(path, detail))?;
    let key_len = match cipher {
        Pkcs12Cipher::TdesEde3 => 24,
        Pkcs12Cipher::TdesEde2 => 16,
        Pkcs12Cipher::Rc2 { key_len, .. } | Pkcs12Cipher::Rc4 { key_len } => key_len,
    };
    let encoded_password = pkcs12_encode_password(passphrase);
    let key = pkcs12_kdf_sha1(
        &encoded_password,
        &params.salt,
        1,
        params.iterations,
        key_len,
    );
    let plaintext = if matches!(cipher, Pkcs12Cipher::Rc4 { .. }) {
        decrypt_rc4(&key, ciphertext)
    } else {
        let iv = pkcs12_kdf_sha1(&encoded_password, &params.salt, 2, params.iterations, 8);
        match cipher {
            Pkcs12Cipher::TdesEde3 => decrypt_cbc::<des::TdesEde3>(&key, &iv, ciphertext),
            Pkcs12Cipher::TdesEde2 => decrypt_cbc::<des::TdesEde2>(&key, &iv, ciphertext),
            Pkcs12Cipher::Rc2 { effective_bits, .. } => {
                decrypt_rc2_cbc(&key, effective_bits, &iv, ciphertext)
            }
            Pkcs12Cipher::Rc4 { .. } => unreachable!("RC4 handled above"),
        }
    };
    plaintext.map_err(|()| decrypt_error(path))
}

fn decrypt_rc4(key: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()> {
    use rc4::{KeyInit, StreamCipher};

    let mut cipher = rc4::Rc4::new_from_slice(key).map_err(|_| ())?;
    let mut buffer = Zeroizing::new(ciphertext.to_vec());
    cipher.apply_keystream(&mut buffer);
    Ok(buffer)
}

/// PBKDF1 (RFC 8018 Section 5.1) with MD2, returning the 16-byte DK used by
/// PBES1 (8-byte key followed by 8-byte IV).
fn pbkdf1_md2(password: &[u8], salt: &[u8], iterations: u32) -> Zeroizing<[u8; 16]> {
    use md2::{Digest, Md2};

    let mut hasher = Md2::new();
    hasher.update(password);
    hasher.update(salt);
    let mut digest = Zeroizing::new([0u8; 16]);
    digest.copy_from_slice(&hasher.finalize());
    for _ in 1..iterations {
        let next = Md2::digest(&digest[..]);
        digest.copy_from_slice(&next);
    }
    digest
}

/// PBKDF1 (RFC 8018 Section 5.1) with MD5, returning the 16-byte DK used by
/// PBES1 (8-byte key followed by 8-byte IV).
fn pbkdf1_md5(password: &[u8], salt: &[u8], iterations: u32) -> Zeroizing<[u8; 16]> {
    use md5::{Digest, Md5};

    let mut hasher = Md5::new();
    hasher.update(password);
    hasher.update(salt);
    let mut digest = Zeroizing::new([0u8; 16]);
    digest.copy_from_slice(&hasher.finalize());
    for _ in 1..iterations {
        let next = Md5::digest(&digest[..]);
        digest.copy_from_slice(&next);
    }
    digest
}

/// PBKDF1 (RFC 8018 Section 5.1) with SHA-1, truncated to the 16-byte DK used
/// by PBES1 (8-byte key followed by 8-byte IV).
fn pbkdf1_sha1(password: &[u8], salt: &[u8], iterations: u32) -> Zeroizing<[u8; 16]> {
    use sha1::{Digest, Sha1};

    let mut hasher = Sha1::new();
    hasher.update(password);
    hasher.update(salt);
    let mut state = Zeroizing::new([0u8; 20]);
    state.copy_from_slice(&hasher.finalize());
    for _ in 1..iterations {
        let next = Sha1::digest(&state[..]);
        state.copy_from_slice(&next);
    }
    let mut dk = Zeroizing::new([0u8; 16]);
    dk.copy_from_slice(&state[..16]);
    dk
}

/// Encode a passphrase as the NUL-terminated UTF-16BE BMPString required by
/// the PKCS#12 password-based key derivation (RFC 7292 Appendix B.1).
fn pkcs12_encode_password(passphrase: &[u8]) -> Zeroizing<Vec<u8>> {
    let text = String::from_utf8_lossy(passphrase);
    let mut encoded = Zeroizing::new(Vec::with_capacity(text.len() * 2 + 2));
    for unit in text.encode_utf16() {
        encoded.extend_from_slice(&unit.to_be_bytes());
    }
    encoded.extend_from_slice(&[0, 0]);
    encoded
}

/// PKCS#12 key/IV derivation with SHA-1 (RFC 7292 Appendix B.2).
fn pkcs12_kdf_sha1(
    password: &[u8],
    salt: &[u8],
    id: u8,
    iterations: u32,
    output_len: usize,
) -> Zeroizing<Vec<u8>> {
    use sha1::{Digest, Sha1};

    const V: usize = 64;
    const U: usize = 20;

    let d = [id; V];
    let salt_len = if salt.is_empty() {
        0
    } else {
        V * salt.len().div_ceil(V)
    };
    let password_len = if password.is_empty() {
        0
    } else {
        V * password.len().div_ceil(V)
    };
    let mut i_buf = Zeroizing::new(Vec::with_capacity(salt_len + password_len));
    for index in 0..salt_len {
        i_buf.push(salt[index % salt.len()]);
    }
    for index in 0..password_len {
        i_buf.push(password[index % password.len()]);
    }

    let mut out = Zeroizing::new(Vec::with_capacity(output_len));
    let mut a = [0u8; U];
    while out.len() < output_len {
        let mut hasher = Sha1::new();
        hasher.update(d);
        hasher.update(&i_buf[..]);
        a.copy_from_slice(&hasher.finalize());
        for _ in 1..iterations {
            let next = Sha1::digest(a);
            a.copy_from_slice(&next);
        }
        let remaining = output_len - out.len();
        let take = remaining.min(U);
        out.extend_from_slice(&a[..take]);
        if out.len() >= output_len {
            break;
        }
        let mut b = [0u8; V];
        for (index, byte) in b.iter_mut().enumerate() {
            *byte = a[index % U];
        }
        for block in i_buf.chunks_mut(V) {
            let mut carry: u16 = 1;
            for index in (0..V).rev() {
                let sum = carry + u16::from(block[index]) + u16::from(b[index]);
                block[index] = sum as u8;
                carry = sum >> 8;
            }
        }
    }
    out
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
