//! Env-gated integration test skeleton for real FTP/FTPS/SFTP servers.
//!
//! The live tests are marked `#[ignore]` so a normal `cargo test` never opens
//! a network connection. Even with `--ignored`, a test skips immediately when
//! its required environment variables (`<PREFIX>HOST`, `<PREFIX>USER`) are
//! unset. Secrets are read only from the environment, never printed, and
//! masked in `Debug` and failure messages.
//!
//! The module is named `remote` so `cargo test -p npp-core remote::` also
//! matches the non-ignored gating/secret tests in this file.

mod remote {
    use std::fmt;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use npp_core::remote::{
        DownloadOptions, FtpDataProtection, RemoteConnection, RemoteProtocol, RemoteSession,
        join_remote_path, validate_remote_name, validate_remote_path,
    };

    /// Protocol variants exposed by the live-server skeleton.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum LiveProtocol {
        Ftp,
        FtpsExplicit,
        FtpsImplicit,
        Sftp,
    }

    impl LiveProtocol {
        /// Prefix shared by all environment variables for this protocol.
        fn env_prefix(self) -> &'static str {
            match self {
                Self::Ftp => "NPP_REMOTE_TEST_FTP_",
                Self::FtpsExplicit => "NPP_REMOTE_TEST_FTPS_",
                Self::FtpsImplicit => "NPP_REMOTE_TEST_FTPSI_",
                Self::Sftp => "NPP_REMOTE_TEST_SFTP_",
            }
        }

        /// Human-readable label used in test output.
        fn label(self) -> &'static str {
            match self {
                Self::Ftp => "FTP",
                Self::FtpsExplicit => "FTPS (explicit)",
                Self::FtpsImplicit => "FTPS (implicit)",
                Self::Sftp => "SFTP",
            }
        }

        /// Profile protocol string understood by `RemoteConnection`.
        fn protocol_name(self) -> &'static str {
            match self {
                Self::Ftp => "ftp",
                Self::FtpsExplicit => "ftps",
                Self::FtpsImplicit => "ftpsi",
                Self::Sftp => "sftp",
            }
        }

        /// Default port from `RemoteProtocol`.
        fn default_port(self) -> u16 {
            match self {
                Self::Ftp => RemoteProtocol::Ftp.default_port(),
                Self::FtpsExplicit => RemoteProtocol::Ftps.default_port(),
                Self::FtpsImplicit => RemoteProtocol::Ftpsi.default_port(),
                Self::Sftp => RemoteProtocol::Sftp.default_port(),
            }
        }
    }

    /// Environment-derived connection settings for one live test.
    struct LiveSettings {
        protocol: LiveProtocol,
        connection: RemoteConnection,
    }

    impl LiveSettings {
        /// Non-empty secret values that must never appear in output.
        fn secret_values(&self) -> Vec<String> {
            let connection = &self.connection;
            [
                &connection.password,
                &connection.key_passphrase,
                &connection.client_key_passphrase,
            ]
            .into_iter()
            .filter(|value| !value.is_empty())
            .cloned()
            .collect()
        }

        /// Authentication mode label safe to print.
        fn auth_mode_label(&self) -> &'static str {
            match self.protocol {
                LiveProtocol::Sftp => {
                    if !self.connection.key_path.is_empty() {
                        "public-key"
                    } else if self.connection.use_ssh_agent {
                        "ssh-agent"
                    } else {
                        "password"
                    }
                }
                LiveProtocol::FtpsExplicit | LiveProtocol::FtpsImplicit => {
                    if !self.connection.client_cert_path.is_empty() {
                        "client-certificate"
                    } else {
                        "password"
                    }
                }
                LiveProtocol::Ftp => "password",
            }
        }
    }

    impl fmt::Debug for LiveSettings {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            // Deliberately omit host, user, password, passphrases and key paths.
            f.debug_struct("LiveSettings")
                .field("protocol", &self.connection.protocol)
                .field("port", &self.connection.port)
                .field("remote_dir", &self.connection.remote_dir)
                .field("passive", &self.connection.passive)
                .field("auth", &self.auth_mode_label())
                .finish_non_exhaustive()
        }
    }

    fn env_key(kind: LiveProtocol, suffix: &str) -> String {
        format!("{}{}", kind.env_prefix(), suffix)
    }

    fn lookup_trimmed(
        get: &dyn Fn(&str) -> Option<String>,
        kind: LiveProtocol,
        suffix: &str,
    ) -> Option<String> {
        let key = env_key(kind, suffix);
        get(&key)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn lookup_raw(
        get: &dyn Fn(&str) -> Option<String>,
        kind: LiveProtocol,
        suffix: &str,
    ) -> Option<String> {
        let key = env_key(kind, suffix);
        get(&key).filter(|value| !value.is_empty())
    }

    fn lookup_bool(
        get: &dyn Fn(&str) -> Option<String>,
        kind: LiveProtocol,
        suffix: &str,
        default: bool,
    ) -> Result<bool, String> {
        let key = env_key(kind, suffix);
        match lookup_trimmed(get, kind, suffix) {
            None => Ok(default),
            Some(raw) => match raw.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Ok(true),
                "0" | "false" | "no" | "off" => Ok(false),
                _ => Err(format!(
                    "{key} must be a boolean (1/0, true/false, yes/no, on/off)"
                )),
            },
        }
    }

    /// Parse live-test settings from `get`. Returns `Ok(None)` when the
    /// protocol's required variables are completely absent (skip without
    /// connecting). Error messages never include secret values.
    fn load_live_settings(
        kind: LiveProtocol,
        get: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Option<LiveSettings>, String> {
        let host = lookup_trimmed(get, kind, "HOST");
        let user = lookup_trimmed(get, kind, "USER");
        if host.is_none() && user.is_none() {
            return Ok(None);
        }
        let host = host.ok_or_else(|| format!("{} is required", env_key(kind, "HOST")))?;
        let user = user.ok_or_else(|| format!("{} is required", env_key(kind, "USER")))?;

        let port = match lookup_trimmed(get, kind, "PORT") {
            Some(raw) => raw
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)
                .ok_or_else(|| {
                    format!("{} must be an integer in 1..=65535", env_key(kind, "PORT"))
                })?,
            None => kind.default_port(),
        };

        let remote_dir = lookup_trimmed(get, kind, "DIR").unwrap_or_else(|| "/".to_string());
        validate_remote_path(&remote_dir)
            .map_err(|_| format!("{} is not a valid remote directory", env_key(kind, "DIR")))?;

        let mut connection = RemoteConnection {
            name: format!("npp-remote-live-{}", kind.protocol_name()),
            host,
            port,
            username: user,
            password: lookup_raw(get, kind, "PASSWORD").unwrap_or_default(),
            remote_dir,
            protocol: kind.protocol_name().to_string(),
            ..RemoteConnection::default()
        };

        match kind {
            LiveProtocol::Ftp => {
                connection.passive = lookup_bool(get, kind, "PASSIVE", true)?;
            }
            LiveProtocol::FtpsExplicit | LiveProtocol::FtpsImplicit => {
                connection.passive = lookup_bool(get, kind, "PASSIVE", true)?;
                connection.ca_cert_path =
                    lookup_trimmed(get, kind, "CA_CERT_PATH").unwrap_or_default();
                connection.accept_invalid_certs =
                    lookup_bool(get, kind, "ACCEPT_INVALID_CERTS", false)?;
                connection.client_cert_path =
                    lookup_trimmed(get, kind, "CLIENT_CERT_PATH").unwrap_or_default();
                connection.client_key_path =
                    lookup_trimmed(get, kind, "CLIENT_KEY_PATH").unwrap_or_default();
                connection.client_key_passphrase =
                    lookup_raw(get, kind, "CLIENT_KEY_PASSPHRASE").unwrap_or_default();
                connection.data_protection = match lookup_trimmed(get, kind, "DATA_PROTECTION") {
                    Some(raw) => FtpDataProtection::parse(&raw)
                        .map(|protection| protection.as_str().to_string())
                        .map_err(|_| {
                            format!(
                                "{} must be private/prot_p or clear/prot_c",
                                env_key(kind, "DATA_PROTECTION")
                            )
                        })?,
                    None => FtpDataProtection::Private.as_str().to_string(),
                };
            }
            LiveProtocol::Sftp => {
                connection.key_path = lookup_trimmed(get, kind, "KEY_PATH").unwrap_or_default();
                connection.key_passphrase =
                    lookup_raw(get, kind, "KEY_PASSPHRASE").unwrap_or_default();
                connection.use_ssh_agent = lookup_bool(get, kind, "USE_SSH_AGENT", false)?;
                if !lookup_bool(get, kind, "PASSIVE", true)? {
                    return Err(format!(
                        "{} is not supported for SFTP (active FTP mode only)",
                        env_key(kind, "PASSIVE")
                    ));
                }
            }
        }

        Ok(Some(LiveSettings {
            protocol: kind,
            connection,
        }))
    }

    /// Replace configured secret values with `***` before formatting errors.
    ///
    /// Empty values are ignored, duplicates are collapsed, and secrets are
    /// replaced longest-first so a short secret that is a substring of a
    /// longer one cannot mask part of the longer value.
    fn redact_secrets(message: &str, secrets: &[String]) -> String {
        let mut ordered: Vec<&str> = secrets
            .iter()
            .map(String::as_str)
            .filter(|secret| !secret.is_empty())
            .collect();
        ordered.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
        ordered.dedup();
        let mut redacted = message.to_string();
        for secret in ordered {
            redacted = redacted.replace(secret, "***");
        }
        redacted
    }

    static UNIQUE_COUNTER: AtomicU64 = AtomicU64::new(0);

    /// Process/time/counter token for unique remote and local temp names.
    fn unique_token() -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let seq = UNIQUE_COUNTER.fetch_add(1, Ordering::Relaxed);
        format!("{}-{}-{}", std::process::id(), nanos, seq)
    }

    fn unique_remote_file_name() -> String {
        format!("npp-remote-live-{}.tmp", unique_token())
    }

    fn unique_local_temp_path() -> PathBuf {
        std::env::temp_dir().join(format!("npp-remote-live-{}.tmp", unique_token()))
    }

    /// Exercise the basic connection/listing/transfer/delete flow on one
    /// already-connected session. All failure text is redacted.
    fn exercise_live_flow(
        session: &mut RemoteSession,
        kind: LiveProtocol,
        redact: &dyn Fn(&str) -> String,
    ) -> Result<(), String> {
        session
            .list()
            .map_err(|error| format!("initial list failed: {}", redact(&error)))?;

        let file_name = unique_remote_file_name();
        validate_remote_name(&file_name)?;
        let remote_path = join_remote_path(session.pwd(), &file_name);
        validate_remote_path(&remote_path)?;
        let payload = format!(
            "notepadpp-rs {} live remote integration test {}\n",
            kind.label(),
            unique_token()
        );

        session
            .store(&remote_path, payload.as_bytes())
            .map_err(|error| format!("upload failed: {}", redact(&error)))?;

        let outcome = exercise_uploaded_file(
            session,
            &file_name,
            &remote_path,
            payload.as_bytes(),
            redact,
        );
        if outcome.is_err() {
            // Best-effort cleanup of the uniquely named remote temp file.
            let _ = session.delete(&remote_path);
        }
        outcome
    }

    fn exercise_uploaded_file(
        session: &mut RemoteSession,
        file_name: &str,
        remote_path: &str,
        payload: &[u8],
        redact: &dyn Fn(&str) -> String,
    ) -> Result<(), String> {
        let listed = session
            .list()
            .map_err(|error| format!("list after upload failed: {}", redact(&error)))?;
        let entry = listed
            .iter()
            .find(|entry| entry.name == file_name)
            .ok_or_else(|| format!("uploaded file {file_name} missing from listing"))?;
        if entry.is_dir {
            return Err(format!("uploaded file {file_name} listed as a directory"));
        }

        let retrieved = session
            .retrieve(remote_path)
            .map_err(|error| format!("retrieve failed: {}", redact(&error)))?;
        if retrieved != payload {
            return Err(format!(
                "retrieve content mismatch ({} bytes, expected {})",
                retrieved.len(),
                payload.len()
            ));
        }

        let local_path = unique_local_temp_path();
        let downloaded = session
            .download_to_file(remote_path, &local_path, DownloadOptions::in_memory())
            .map_err(|error| {
                let _ = fs::remove_file(&local_path);
                format!("download_to_file failed: {}", redact(&error))
            })?;
        let local_bytes = fs::read(&local_path).map_err(|error| {
            let _ = fs::remove_file(&local_path);
            format!("reading downloaded temp file failed: {error}")
        })?;
        let _ = fs::remove_file(&local_path);
        if downloaded != payload.len() as u64 || local_bytes != payload {
            return Err(format!(
                "download content mismatch ({} bytes transferred, {} on disk, expected {})",
                downloaded,
                local_bytes.len(),
                payload.len()
            ));
        }

        session
            .delete(remote_path)
            .map_err(|error| format!("delete failed: {}", redact(&error)))?;
        let after = session
            .list()
            .map_err(|error| format!("list after delete failed: {}", redact(&error)))?;
        if after.iter().any(|entry| entry.name == file_name) {
            return Err(format!("file still listed after delete: {file_name}"));
        }
        Ok(())
    }

    /// Run one env-gated live test. Skips without connecting when the
    /// required variables are absent.
    fn run_roundtrip_with(kind: LiveProtocol, get: &dyn Fn(&str) -> Option<String>) {
        let settings = match load_live_settings(kind, get) {
            Ok(Some(settings)) => settings,
            Ok(None) => {
                eprintln!(
                    "skipping {} live test: set {}HOST and {}USER",
                    kind.label(),
                    kind.env_prefix(),
                    kind.env_prefix()
                );
                return;
            }
            Err(message) => panic!("invalid {} live test environment: {message}", kind.label()),
        };
        let secrets = settings.secret_values();
        let redact = |message: &str| redact_secrets(message, &secrets);

        let mut session = RemoteSession::connect(&settings.connection)
            .unwrap_or_else(|error| panic!("{} connect failed: {}", kind.label(), redact(&error)));
        let outcome = exercise_live_flow(&mut session, kind, &redact);
        session.quit();
        if let Err(message) = outcome {
            panic!("{} live roundtrip failed: {message}", kind.label());
        }
    }

    /// Default environment variable lookup (empty values treated as unset).
    fn env_value(key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|value| !value.is_empty())
    }

    fn run_roundtrip(kind: LiveProtocol) {
        let get = |key: &str| env_value(key);
        run_roundtrip_with(kind, &get);
    }

    #[test]
    #[ignore = "requires a real FTP server; set NPP_REMOTE_TEST_FTP_HOST and NPP_REMOTE_TEST_FTP_USER"]
    fn ftp_live_roundtrip() {
        run_roundtrip(LiveProtocol::Ftp);
    }

    #[test]
    #[ignore = "requires a real explicit-FTPS server; set NPP_REMOTE_TEST_FTPS_HOST and NPP_REMOTE_TEST_FTPS_USER"]
    fn ftps_explicit_live_roundtrip() {
        run_roundtrip(LiveProtocol::FtpsExplicit);
    }

    #[test]
    #[ignore = "requires a real implicit-FTPS server; set NPP_REMOTE_TEST_FTPSI_HOST and NPP_REMOTE_TEST_FTPSI_USER"]
    fn ftps_implicit_live_roundtrip() {
        run_roundtrip(LiveProtocol::FtpsImplicit);
    }

    #[test]
    #[ignore = "requires a real SFTP server with a known host key; set NPP_REMOTE_TEST_SFTP_HOST and NPP_REMOTE_TEST_SFTP_USER"]
    fn sftp_live_roundtrip() {
        run_roundtrip(LiveProtocol::Sftp);
    }

    // ---- Non-ignored tests: gating, parsing and secret handling ----

    fn fake_env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + 'static {
        let map: std::collections::HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        move |key: &str| map.get(key).filter(|value| !value.is_empty()).cloned()
    }

    #[test]
    fn unset_environment_skips_every_protocol_without_connecting() {
        let get = |_key: &str| -> Option<String> { None };
        for kind in [
            LiveProtocol::Ftp,
            LiveProtocol::FtpsExplicit,
            LiveProtocol::FtpsImplicit,
            LiveProtocol::Sftp,
        ] {
            let loaded = load_live_settings(kind, &get).expect("missing env must skip cleanly");
            assert!(loaded.is_none(), "{kind:?} must skip when unset");
            // Must return immediately without attempting a connection.
            run_roundtrip_with(kind, &get);
        }
    }

    #[test]
    fn ftp_settings_defaults_and_overrides() {
        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTP_HOST", "127.0.0.1"),
            ("NPP_REMOTE_TEST_FTP_USER", "tester"),
        ]);
        let settings = load_live_settings(LiveProtocol::Ftp, &get)
            .expect("valid config")
            .expect("host/user present");
        assert_eq!(settings.connection.protocol, "ftp");
        assert_eq!(settings.connection.port, 21);
        assert_eq!(settings.connection.remote_dir, "/");
        assert_eq!(settings.connection.password, "");
        assert!(settings.connection.passive);
        assert_eq!(settings.connection.data_protection, "private");

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTP_HOST", "ftp.example.invalid"),
            ("NPP_REMOTE_TEST_FTP_USER", "tester"),
            ("NPP_REMOTE_TEST_FTP_PORT", "2121"),
            ("NPP_REMOTE_TEST_FTP_DIR", "/upload/incoming"),
            ("NPP_REMOTE_TEST_FTP_PASSWORD", "  spaces kept  "),
            ("NPP_REMOTE_TEST_FTP_PASSIVE", "false"),
        ]);
        let settings = load_live_settings(LiveProtocol::Ftp, &get)
            .expect("valid config")
            .expect("host/user present");
        assert_eq!(settings.connection.port, 2121);
        assert_eq!(settings.connection.remote_dir, "/upload/incoming");
        assert_eq!(settings.connection.password, "  spaces kept  ");
        assert!(!settings.connection.passive);
    }

    #[test]
    fn ftps_settings_defaults_and_tls_options() {
        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTPS_HOST", "ftps.example.invalid"),
            ("NPP_REMOTE_TEST_FTPS_USER", "tester"),
        ]);
        let explicit = load_live_settings(LiveProtocol::FtpsExplicit, &get)
            .expect("valid config")
            .expect("host/user present");
        assert_eq!(explicit.connection.protocol, "ftps");
        assert_eq!(explicit.connection.port, 21);
        assert_eq!(explicit.connection.data_protection, "private");
        assert!(!explicit.connection.accept_invalid_certs);

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTPSI_HOST", "ftpsi.example.invalid"),
            ("NPP_REMOTE_TEST_FTPSI_USER", "tester"),
            ("NPP_REMOTE_TEST_FTPSI_PORT", "9900"),
            ("NPP_REMOTE_TEST_FTPSI_CA_CERT_PATH", "/tmp/ca.pem"),
            ("NPP_REMOTE_TEST_FTPSI_ACCEPT_INVALID_CERTS", "1"),
            ("NPP_REMOTE_TEST_FTPSI_CLIENT_CERT_PATH", "/tmp/client.crt"),
            ("NPP_REMOTE_TEST_FTPSI_CLIENT_KEY_PATH", "/tmp/client.key"),
            ("NPP_REMOTE_TEST_FTPSI_CLIENT_KEY_PASSPHRASE", "client pass"),
            ("NPP_REMOTE_TEST_FTPSI_DATA_PROTECTION", "clear"),
            ("NPP_REMOTE_TEST_FTPSI_PASSIVE", "no"),
        ]);
        let implicit = load_live_settings(LiveProtocol::FtpsImplicit, &get)
            .expect("valid config")
            .expect("host/user present");
        assert_eq!(implicit.connection.protocol, "ftpsi");
        assert_eq!(implicit.connection.port, 9900);
        assert_eq!(implicit.connection.ca_cert_path, "/tmp/ca.pem");
        assert!(implicit.connection.accept_invalid_certs);
        assert_eq!(implicit.connection.client_cert_path, "/tmp/client.crt");
        assert_eq!(implicit.connection.client_key_path, "/tmp/client.key");
        assert_eq!(implicit.connection.client_key_passphrase, "client pass");
        assert_eq!(implicit.connection.data_protection, "clear");
        assert!(!implicit.connection.passive);

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTPSI_HOST", "ftpsi.example.invalid"),
            ("NPP_REMOTE_TEST_FTPSI_USER", "tester"),
        ]);
        let defaults = load_live_settings(LiveProtocol::FtpsImplicit, &get)
            .expect("valid config")
            .expect("host/user present");
        assert_eq!(defaults.connection.port, 990);
    }

    #[test]
    fn sftp_settings_defaults_and_auth_options() {
        let get = fake_env(&[
            ("NPP_REMOTE_TEST_SFTP_HOST", "sftp.example.invalid"),
            ("NPP_REMOTE_TEST_SFTP_USER", "tester"),
        ]);
        let defaults = load_live_settings(LiveProtocol::Sftp, &get)
            .expect("valid config")
            .expect("host/user present");
        assert_eq!(defaults.connection.protocol, "sftp");
        assert_eq!(defaults.connection.port, 22);
        assert_eq!(defaults.connection.key_path, "");
        assert!(!defaults.connection.use_ssh_agent);

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_SFTP_HOST", "sftp.example.invalid"),
            ("NPP_REMOTE_TEST_SFTP_USER", "tester"),
            ("NPP_REMOTE_TEST_SFTP_PORT", "2222"),
            ("NPP_REMOTE_TEST_SFTP_DIR", "/tmp/work"),
            ("NPP_REMOTE_TEST_SFTP_KEY_PATH", "/tmp/id_ed25519"),
            ("NPP_REMOTE_TEST_SFTP_KEY_PASSPHRASE", "key pass"),
            ("NPP_REMOTE_TEST_SFTP_USE_SSH_AGENT", "true"),
        ]);
        let keyed = load_live_settings(LiveProtocol::Sftp, &get)
            .expect("valid config")
            .expect("host/user present");
        assert_eq!(keyed.connection.port, 2222);
        assert_eq!(keyed.connection.remote_dir, "/tmp/work");
        assert_eq!(keyed.connection.key_path, "/tmp/id_ed25519");
        assert_eq!(keyed.connection.key_passphrase, "key pass");
        assert!(keyed.connection.use_ssh_agent);
    }

    #[test]
    fn invalid_or_partial_environment_is_rejected_without_secrets() {
        let get = fake_env(&[("NPP_REMOTE_TEST_FTP_HOST", "ftp.example.invalid")]);
        let err = load_live_settings(LiveProtocol::Ftp, &get).unwrap_err();
        assert!(
            err.contains("NPP_REMOTE_TEST_FTP_USER"),
            "unexpected error: {err}"
        );

        let secret = "very-secret-password-value";
        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTP_HOST", "ftp.example.invalid"),
            ("NPP_REMOTE_TEST_FTP_USER", "tester"),
            ("NPP_REMOTE_TEST_FTP_PASSWORD", secret),
            ("NPP_REMOTE_TEST_FTP_PORT", "not-a-port"),
        ]);
        let err = load_live_settings(LiveProtocol::Ftp, &get).unwrap_err();
        assert!(
            err.contains("NPP_REMOTE_TEST_FTP_PORT"),
            "unexpected error: {err}"
        );
        assert!(!err.contains(secret), "error leaked password: {err}");

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTP_HOST", "ftp.example.invalid"),
            ("NPP_REMOTE_TEST_FTP_USER", "tester"),
            ("NPP_REMOTE_TEST_FTP_PORT", "0"),
        ]);
        assert!(load_live_settings(LiveProtocol::Ftp, &get).is_err());

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTP_HOST", "ftp.example.invalid"),
            ("NPP_REMOTE_TEST_FTP_USER", "tester"),
            ("NPP_REMOTE_TEST_FTP_PASSIVE", "maybe"),
        ]);
        let err = load_live_settings(LiveProtocol::Ftp, &get).unwrap_err();
        assert!(
            err.contains("NPP_REMOTE_TEST_FTP_PASSIVE"),
            "unexpected error: {err}"
        );

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTPS_HOST", "ftps.example.invalid"),
            ("NPP_REMOTE_TEST_FTPS_USER", "tester"),
            ("NPP_REMOTE_TEST_FTPS_DATA_PROTECTION", "bogus"),
        ]);
        let err = load_live_settings(LiveProtocol::FtpsExplicit, &get).unwrap_err();
        assert!(
            err.contains("NPP_REMOTE_TEST_FTPS_DATA_PROTECTION"),
            "unexpected error: {err}"
        );

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_SFTP_HOST", "sftp.example.invalid"),
            ("NPP_REMOTE_TEST_SFTP_USER", "tester"),
            ("NPP_REMOTE_TEST_SFTP_PASSIVE", "false"),
        ]);
        let err = load_live_settings(LiveProtocol::Sftp, &get).unwrap_err();
        assert!(
            err.contains("NPP_REMOTE_TEST_SFTP_PASSIVE"),
            "unexpected error: {err}"
        );

        let get = fake_env(&[
            ("NPP_REMOTE_TEST_SFTP_HOST", "sftp.example.invalid"),
            ("NPP_REMOTE_TEST_SFTP_USER", "tester"),
            ("NPP_REMOTE_TEST_SFTP_DIR", "/bad/../dir"),
        ]);
        let err = load_live_settings(LiveProtocol::Sftp, &get).unwrap_err();
        assert!(
            err.contains("NPP_REMOTE_TEST_SFTP_DIR"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn debug_output_and_error_redaction_never_expose_secrets() {
        let password = "pw-secret-123";
        let client_passphrase = "client-pass-456";
        let get = fake_env(&[
            ("NPP_REMOTE_TEST_FTPS_HOST", "ftps.example.invalid"),
            ("NPP_REMOTE_TEST_FTPS_USER", "tester"),
            ("NPP_REMOTE_TEST_FTPS_PASSWORD", password),
            ("NPP_REMOTE_TEST_FTPS_CA_CERT_PATH", "/tmp/ca.pem"),
            ("NPP_REMOTE_TEST_FTPS_CLIENT_CERT_PATH", "/tmp/client.crt"),
            ("NPP_REMOTE_TEST_FTPS_CLIENT_KEY_PATH", "/tmp/client.key"),
            (
                "NPP_REMOTE_TEST_FTPS_CLIENT_KEY_PASSPHRASE",
                client_passphrase,
            ),
        ]);
        let settings = load_live_settings(LiveProtocol::FtpsExplicit, &get)
            .expect("valid config")
            .expect("host/user present");
        let debug = format!("{settings:?}");
        let connection_debug = format!("{:?}", settings.connection);
        for secret in [password, client_passphrase] {
            assert!(!debug.contains(secret), "LiveSettings Debug leaked secret");
            assert!(
                !connection_debug.contains(secret),
                "RemoteConnection Debug leaked secret"
            );
        }
        assert!(debug.contains("***") || !debug.contains("password"));
        assert!(settings.secret_values().contains(&password.to_string()));
        assert!(
            settings
                .secret_values()
                .contains(&client_passphrase.to_string())
        );

        let secrets = settings.secret_values();
        let redacted = redact_secrets(
            &format!("connect failed: {password} / {client_passphrase}"),
            &secrets,
        );
        assert_eq!(redacted, "connect failed: *** / ***");

        let key_passphrase = "sftp-key-pass-789";
        let get = fake_env(&[
            ("NPP_REMOTE_TEST_SFTP_HOST", "sftp.example.invalid"),
            ("NPP_REMOTE_TEST_SFTP_USER", "tester"),
            ("NPP_REMOTE_TEST_SFTP_PASSWORD", password),
            ("NPP_REMOTE_TEST_SFTP_KEY_PATH", "/tmp/id_ed25519"),
            ("NPP_REMOTE_TEST_SFTP_KEY_PASSPHRASE", key_passphrase),
        ]);
        let settings = load_live_settings(LiveProtocol::Sftp, &get)
            .expect("valid config")
            .expect("host/user present");
        let debug = format!("{settings:?}");
        assert!(!debug.contains(password));
        assert!(!debug.contains(key_passphrase));
        let connection_debug = format!("{:?}", settings.connection);
        assert!(!connection_debug.contains(password));
        assert!(!connection_debug.contains(key_passphrase));
    }

    #[test]
    fn redact_secrets_handles_overlapping_prefixes() {
        let secrets = vec![
            "abc".to_string(),
            "abcdef".to_string(),
            String::new(),
            "abc".to_string(),
        ];
        let redacted = redact_secrets("leaked abcdef and abc plus def", &secrets);
        assert_eq!(redacted, "leaked *** and *** plus def");
        assert!(!redacted.contains("abcdef"));
        assert!(!redacted.contains("abc"));
    }

    #[test]
    fn generated_live_names_and_paths_are_valid_and_safe() {
        for _ in 0..4 {
            let name = unique_remote_file_name();
            assert!(validate_remote_name(&name).is_ok());
            assert!(name.starts_with("npp-remote-live-"));
            assert!(name.ends_with(".tmp"));
            assert!(!name.contains('/') && !name.contains('\\') && !name.contains(".."));
            let joined = join_remote_path("/upload", &name);
            assert_eq!(joined, format!("/upload/{name}"));
            assert!(validate_remote_path(&joined).is_ok());
        }
        assert!(validate_remote_name("..").is_err());
        assert!(validate_remote_path("/upload/../escape").is_err());
        assert!(validate_remote_path("/upload/bad\nname").is_err());
    }
}
