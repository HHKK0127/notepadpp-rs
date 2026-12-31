//! TLS support for explicit FTPS (AUTH TLS / PROT P) and implicit FTPS
//! (TLS from connect on port 990).
//!
//! Certificate verification is enabled by default. The trust store combines
//! the platform root store with the bundled Mozilla root set; a profile may add
//! a custom CA PEM file (`ca_cert_path`) or explicitly disable verification
//! (`accept_invalid_certs`) for self-signed servers. The server name used for
//! SNI and host name verification is the profile host (IP addresses are
//! verified against IP SANs and do not send SNI). FTPS can also present a
//! client certificate and PEM/OpenSSH private key (`client_cert_path`,
//! `client_key_path`, optional `client_key_passphrase`) for client certificate
//! authentication; the same key decryption support as SFTP key files is used.

use std::fs;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    WebPkiSupportedAlgorithms, ring, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{
    CertificateDer, PrivateKeyDer, PrivatePkcs1KeyDer, PrivatePkcs8KeyDer, PrivateSec1KeyDer,
    ServerName, UnixTime,
};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::{
    AlertDescription, ClientConfig, ClientConnection, DigitallySignedStruct, Error as RustlsError,
    InconsistentKeys, RootCertStore, SignatureScheme, StreamOwned,
};

use super::sftp_key::{PemPrivateKeyDer, load_tls_client_key_der};

/// Per-connection TLS configuration shared by the control and data sockets.
#[derive(Clone)]
pub(crate) struct FtpTlsContext {
    config: Arc<ClientConfig>,
    server_name: ServerName<'static>,
    host: String,
}

impl FtpTlsContext {
    pub(crate) fn host(&self) -> &str {
        &self.host
    }
}

impl std::fmt::Debug for FtpTlsContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FtpTlsContext")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

/// Client certificate authentication inputs for an FTPS TLS context.
pub(crate) struct FtpTlsClientAuth<'a> {
    pub cert_path: &'a str,
    pub key_path: &'a str,
    pub key_passphrase: &'a str,
}

/// Build the TLS context for an FTPS connection.
pub(crate) fn build_context(
    host: &str,
    ca_cert_path: &str,
    accept_invalid_certs: bool,
    client_auth: Option<FtpTlsClientAuth<'_>>,
) -> Result<FtpTlsContext, String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("Invalid TLS server name: empty host".to_string());
    }
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| format!("Invalid TLS server name: {host}"))?;

    let mut roots = RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    let _ = roots.add_parsable_certificates(native.certs);
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    if !ca_cert_path.trim().is_empty() {
        let path = crate::remote::normalize_ca_cert_path(ca_cert_path)?;
        let expanded = crate::remote::expand_home_path(&path)?;
        let pem = read_pem_file(&expanded, "CA certificate")?;
        let certs = parse_pem_certificates(&pem, "CA certificate")?;
        for cert in certs {
            roots
                .add(cert)
                .map_err(|e| format!("Invalid CA certificate in {}: {e}", expanded.display()))?;
        }
    }

    let client_identity = match client_auth {
        Some(auth) => Some(load_client_identity(auth)?),
        None => None,
    };

    #[allow(deprecated)] // ring provider has no post-quantum alternative in this build
    let provider = Arc::new(ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS configuration failed: {e}"))?;
    let builder = if accept_invalid_certs {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoCertificateVerification::new(
                provider.signature_verification_algorithms,
            )))
    } else {
        builder.with_root_certificates(roots)
    };
    let config = match client_identity {
        Some((certs, key)) => {
            // Load the signing key directly from the zeroizing DER buffer instead
            // of copying the private key into a plain `Vec` for rustls.
            let key_der = match &key {
                PemPrivateKeyDer::Pkcs1(bytes) => {
                    PrivateKeyDer::Pkcs1(PrivatePkcs1KeyDer::from(bytes.as_slice()))
                }
                PemPrivateKeyDer::Pkcs8(bytes) => {
                    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(bytes.as_slice()))
                }
                PemPrivateKeyDer::Sec1(bytes) => {
                    PrivateKeyDer::Sec1(PrivateSec1KeyDer::from(bytes.as_slice()))
                }
            };
            let signing_key =
                ring::sign::any_supported_type(&key_der).map_err(map_client_identity_error)?;
            let certified_key = CertifiedKey::new(certs, signing_key);
            certified_key
                .keys_match()
                .map_err(map_client_identity_error)?;
            builder.with_client_cert_resolver(Arc::new(SingleCertAndKey::from(certified_key)))
        }
        None => builder.with_no_client_auth(),
    };

    Ok(FtpTlsContext {
        config: Arc::new(config),
        server_name,
        host: host.to_string(),
    })
}

fn map_client_identity_error(error: RustlsError) -> String {
    match error {
        RustlsError::InconsistentKeys(InconsistentKeys::KeyMismatch) => {
            "Client certificate and private key do not match".to_string()
        }
        RustlsError::InconsistentKeys(_) => {
            "Client certificate and private key are inconsistent".to_string()
        }
        other => format!("Client certificate authentication setup failed: {other}"),
    }
}

fn read_pem_file(path: &std::path::Path, label: &str) -> Result<String, String> {
    let metadata = fs::metadata(path)
        .map_err(|e| format!("Failed to read {label} file {}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "{label} path is not a regular file: {}",
            path.display()
        ));
    }
    fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {label} file {}: {e}", path.display()))
}

fn load_client_identity(
    auth: FtpTlsClientAuth<'_>,
) -> Result<(Vec<CertificateDer<'static>>, PemPrivateKeyDer), String> {
    let cert_path = crate::remote::normalize_client_cert_path(auth.cert_path)?;
    let key_path = crate::remote::normalize_client_key_path(auth.key_path)?;
    if cert_path.is_empty() || key_path.is_empty() {
        return Err(
            "Client certificate and private key must both be specified for FTPS client authentication"
                .to_string(),
        );
    }
    let expanded_cert = crate::remote::expand_home_path_for(&cert_path, "client certificate")?;
    let cert_pem = read_pem_file(&expanded_cert, "client certificate")?;
    let certs = parse_pem_certificates(&cert_pem, "client certificate")?;

    let expanded_key = crate::remote::expand_home_path_for(&key_path, "client private key")?;
    let key_pem = read_pem_file(&expanded_key, "client private key")?;
    let passphrase = (!auth.key_passphrase.is_empty()).then_some(auth.key_passphrase);
    let key = load_tls_client_key_der(&expanded_key, &key_pem, passphrase)?.ok_or_else(|| {
        format!(
            "Client private key file is not a PEM private key or an OpenSSH private key: {}",
            expanded_key.display()
        )
    })?;
    Ok((certs, key))
}

/// Parse one or more PEM certificate blocks (`-----BEGIN CERTIFICATE-----`).
fn parse_pem_certificates(pem: &str, label: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let mut certs = Vec::new();
    let mut lines = pem.lines();
    while let Some(line) = lines.next() {
        if line.trim() != "-----BEGIN CERTIFICATE-----" {
            continue;
        }
        let mut body = String::new();
        let mut found_end = false;
        for line in lines.by_ref() {
            let trimmed = line.trim();
            if trimmed == "-----END CERTIFICATE-----" {
                found_end = true;
                break;
            }
            body.push_str(trimmed);
        }
        if !found_end {
            return Err(format!("Invalid {label} file: unterminated PEM block"));
        }
        let der = STANDARD
            .decode(body.as_bytes())
            .map_err(|_| format!("Invalid {label} file: invalid base64"))?;
        if der.is_empty() {
            return Err(format!("Invalid {label} file: empty certificate"));
        }
        certs.push(CertificateDer::from(der));
    }
    if certs.is_empty() {
        return Err(format!("Invalid {label} file: no certificates found"));
    }
    Ok(certs)
}

/// Wrap an established TCP stream in TLS and complete the handshake eagerly so
/// certificate and protocol errors surface before any FTP command is sent.
pub(crate) fn wrap_tls(
    stream: TcpStream,
    context: &FtpTlsContext,
    label: &str,
) -> Result<FtpStream, String> {
    let conn = ClientConnection::new(context.config.clone(), context.server_name.clone())
        .map_err(|e| format!("{label} TLS setup failed: {e}"))?;
    let mut tls = StreamOwned::new(conn, stream);
    if tls.conn.is_handshaking() {
        tls.conn
            .complete_io(&mut tls.sock)
            .map_err(|e| format_tls_error(label, &context.host, e))?;
    }
    Ok(FtpStream::Tls(Box::new(tls)))
}

pub(crate) fn format_tls_error(label: &str, host: &str, error: io::Error) -> String {
    let Some(rustls_error) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<RustlsError>())
    else {
        return format!("{label} failed: {error}");
    };
    match rustls_error {
        RustlsError::InvalidCertificate(cert_error) => {
            use rustls::CertificateError;
            match cert_error {
                CertificateError::UnknownIssuer => format!(
                    "{label} failed for {host}: certificate verification failed (self-signed or unknown CA). \
                     Add the CA certificate to the profile's ca_cert_path or, only if you trust this server, \
                     enable accept_invalid_certs"
                ),
                CertificateError::NotValidForName
                | CertificateError::NotValidForNameContext { .. } => {
                    format!(
                        "{label} failed for {host}: server certificate does not match the host name"
                    )
                }
                CertificateError::Expired
                | CertificateError::ExpiredContext { .. }
                | CertificateError::NotValidYet
                | CertificateError::NotValidYetContext { .. } => format!(
                    "{label} failed for {host}: server certificate is expired or not yet valid"
                ),
                other => {
                    format!("{label} failed for {host}: certificate verification failed: {other}")
                }
            }
        }
        RustlsError::NoCertificatesPresented => format!(
            "{label} failed for {host}: server requested a client certificate but none is configured"
        ),
        RustlsError::AlertReceived(alert) => match alert {
            AlertDescription::CertificateRequired => format!(
                "{label} failed for {host}: server requires a client certificate \
                 (configure FTPS client certificate authentication)"
            ),
            AlertDescription::BadCertificate
            | AlertDescription::CertificateExpired
            | AlertDescription::CertificateRevoked
            | AlertDescription::CertificateUnknown
            | AlertDescription::UnsupportedCertificate
            | AlertDescription::UnknownCA
            | AlertDescription::AccessDenied
            | AlertDescription::HandshakeFailure => format!(
                "{label} failed for {host}: server rejected the TLS client certificate \
                 or handshake (alert: {alert:?})"
            ),
            other => format!("{label} failed for {host}: alert {other:?}"),
        },
        other => format!("{label} failed for {host}: {other}"),
    }
}

/// A plain or TLS-wrapped FTP stream (used for control and data connections).
pub(crate) enum FtpStream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
    /// Transient placeholder used while upgrading a control stream to TLS.
    Placeholder,
}

impl FtpStream {
    pub(crate) fn plain(stream: TcpStream) -> Self {
        Self::Plain(stream)
    }

    pub(crate) fn placeholder() -> Self {
        Self::Placeholder
    }

    /// Flush pending TLS records (control commands and uploads).
    pub(crate) fn flush_stream(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => {
                stream.flush()?;
                while stream.conn.wants_write() {
                    stream.conn.write_tls(&mut stream.sock)?;
                }
                stream.sock.flush()
            }
            Self::Placeholder => Err(io::Error::other("stream unavailable")),
        }
    }

    /// Gracefully close the write side of a data connection. For TLS, send a
    /// `close_notify` alert before shutting down the TCP write half.
    pub(crate) fn shutdown_write(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.shutdown(Shutdown::Write),
            Self::Tls(stream) => {
                stream.conn.send_close_notify();
                while stream.conn.wants_write() {
                    if stream.conn.write_tls(&mut stream.sock)? == 0 {
                        break;
                    }
                }
                stream.sock.flush()?;
                stream.sock.shutdown(Shutdown::Write)
            }
            Self::Placeholder => Err(io::Error::other("stream unavailable")),
        }
    }

    /// Drain the peer side after [`Self::shutdown_write`] until EOF,
    /// `close_notify`, or `timeout`. TLS 1.3 servers send session tickets
    /// after the handshake; leaving those records unread and closing the
    /// socket makes Windows send a TCP RST, which can make the server abort
    /// the upload before sending its final response. Errors and timeouts are
    /// ignored because this is best-effort cleanup.
    pub(crate) fn drain_after_shutdown(&mut self, timeout: Duration) {
        let mut buf = [0u8; 1024];
        match self {
            Self::Plain(stream) => {
                let _ = stream.set_read_timeout(Some(timeout));
                while let Ok(read) = stream.read(&mut buf) {
                    if read == 0 {
                        break;
                    }
                }
            }
            Self::Tls(stream) => {
                let _ = stream.sock.set_read_timeout(Some(timeout));
                while let Ok(read) = stream.read(&mut buf) {
                    if read == 0 {
                        break;
                    }
                }
            }
            Self::Placeholder => {}
        }
    }
}

impl Read for FtpStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Tls(stream) => stream.read(buf),
            Self::Placeholder => Err(io::Error::other("stream unavailable")),
        }
    }
}

impl Write for FtpStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Tls(stream) => stream.write(buf),
            Self::Placeholder => Err(io::Error::other("stream unavailable")),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_stream()
    }
}

/// Verifier that accepts any certificate. Only used when `accept_invalid_certs`
/// is explicitly enabled in the connection profile.
#[derive(Debug)]
struct NoCertificateVerification {
    algorithms: WebPkiSupportedAlgorithms,
}

impl NoCertificateVerification {
    fn new(algorithms: WebPkiSupportedAlgorithms) -> Self {
        Self { algorithms }
    }
}

impl ServerCertVerifier for NoCertificateVerification {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}
