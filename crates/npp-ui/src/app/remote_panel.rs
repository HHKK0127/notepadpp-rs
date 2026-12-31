//! Remote file browser panel and FTP/SFTP actions.

use std::path::{Path, PathBuf};

use super::*;

/// Private per-user cache directory for downloaded remote files.
fn remote_download_dir() -> Result<PathBuf, String> {
    npp_core::remote::ensure_remote_cache_dir(&Config::config_dir())
}

/// Build a safe local path for `name` inside `dir`, rejecting traversal.
fn local_download_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    npp_core::remote::remote_cache_file_path(dir, name)
}

/// A connection waiting for the user to confirm an unknown SFTP host key.
pub(super) struct RemoteHostKeyPrompt {
    pub(super) connection: npp_core::remote::RemoteConnection,
    pub(super) challenge: npp_core::remote::HostKeyChallenge,
}

/// Quick-connect form values extracted from the dialog inputs.
#[derive(Clone)]
struct QuickConnectForm {
    name: String,
    host: String,
    username: String,
    password: String,
    protocol: npp_core::remote::RemoteProtocol,
    port_text: String,
    remote_dir_text: String,
    key_path_text: String,
    key_passphrase: String,
    use_ssh_agent: bool,
    ca_cert_path_text: String,
    accept_invalid_certs: bool,
    client_cert_path_text: String,
    client_key_path_text: String,
    client_key_passphrase: String,
    passive: bool,
    data_protection: npp_core::remote::FtpDataProtection,
}

impl QuickConnectForm {
    /// Build a connection profile, keeping `existing` profile values for
    /// empty port/remote_dir fields. An empty key path selects ssh-agent
    /// authentication when `use_ssh_agent` is set, otherwise password
    /// authentication. The key passphrase is taken verbatim from the form
    /// (empty means no passphrase; it is never inherited from `existing`).
    /// The caller validates `name` and `host`.
    fn to_connection(
        &self,
        existing: Option<&npp_core::remote::RemoteConnection>,
    ) -> Result<npp_core::remote::RemoteConnection, String> {
        let settings = npp_core::remote::resolve_quick_connect_settings(
            self.protocol,
            &self.port_text,
            &self.remote_dir_text,
            &self.key_path_text,
            &self.key_passphrase,
            self.use_ssh_agent,
            existing,
        )?;
        let (accept_invalid_certs, ca_cert_path) = npp_core::remote::validate_tls_options(
            self.protocol,
            self.accept_invalid_certs,
            &self.ca_cert_path_text,
        )?;
        let (client_cert_path, client_key_path, client_key_passphrase) =
            npp_core::remote::validate_client_auth_options(
                self.protocol,
                &self.client_cert_path_text,
                &self.client_key_path_text,
                &self.client_key_passphrase,
            )?;
        npp_core::remote::validate_ftp_data_mode(self.protocol, self.passive)?;
        let data_protection = npp_core::remote::validate_ftps_data_protection(
            self.protocol,
            self.data_protection.as_str(),
        )?;
        Ok(npp_core::remote::RemoteConnection {
            name: self.name.clone(),
            host: self.host.clone(),
            port: settings.port,
            username: self.username.clone(),
            password: self.password.clone(),
            remote_dir: settings.remote_dir,
            protocol: self.protocol.as_str().to_string(),
            key_path: settings.key_path,
            key_passphrase: settings.key_passphrase,
            use_ssh_agent: settings.use_ssh_agent,
            ca_cert_path,
            accept_invalid_certs,
            client_cert_path,
            client_key_path,
            client_key_passphrase,
            passive: self.passive,
            data_protection: data_protection.as_str().to_string(),
        })
    }
}

/// Merge a saved connection into the latest on-disk profile list, replacing
/// an existing profile with the same name and preserving all other entries.
fn merge_remote_connections(
    mut connections: Vec<npp_core::remote::RemoteConnection>,
    connection: npp_core::remote::RemoteConnection,
) -> Vec<npp_core::remote::RemoteConnection> {
    connections.retain(|existing| existing.name != connection.name);
    connections.push(connection);
    connections
}

/// Drop the in-memory master password (closing the panel locks the store).
fn clear_remote_master_password_state(
    master_password: &mut Option<npp_core::remote::MasterPassword>,
) {
    *master_password = None;
}

/// Mark the cached profile list unusable after a store load failure. The
/// cache is cleared so an empty or stale list cannot overwrite profiles, and
/// an authentication failure discards any retained master password.
fn record_remote_connections_load_failure(
    connections: &mut Vec<npp_core::remote::RemoteConnection>,
    load_failed: &mut bool,
    master_password: &mut Option<npp_core::remote::MasterPassword>,
    error: &npp_core::remote::ConnectionStoreError,
) {
    connections.clear();
    *load_failed = true;
    if matches!(
        error,
        npp_core::remote::ConnectionStoreError::WrongMasterPasswordOrCorrupted
    ) {
        clear_remote_master_password_state(master_password);
    }
}

/// Store a freshly loaded profile list and clear the load-failure state.
fn record_remote_connections_load_success(
    connections: &mut Vec<npp_core::remote::RemoteConnection>,
    load_failed: &mut bool,
    loaded: Vec<npp_core::remote::RemoteConnection>,
) {
    *connections = loaded;
    *load_failed = false;
}

/// Whether the panel may save a profile for the current load state.
fn remote_connection_save_allowed(load_failed: bool) -> bool {
    !load_failed
}

/// Apply a saved profile's protocol and FTPS data-protection selection to the
/// quick-connect form so connecting from the saved list keeps the PROT C
/// plaintext-data warning visible for that profile.
fn apply_saved_connection_protection(
    connection: &npp_core::remote::RemoteConnection,
    protocol: &mut npp_core::remote::RemoteProtocol,
    data_protection: &mut npp_core::remote::FtpDataProtection,
) {
    if let Ok(profile_protocol) = connection.protocol_kind() {
        *protocol = profile_protocol;
    }
    *data_protection = if protocol.uses_tls() {
        connection.data_protection_kind().unwrap_or_default()
    } else {
        npp_core::remote::FtpDataProtection::Private
    };
}

impl NotepadApp {
    /// Clear the in-memory master password and masked input so closing the
    /// remote panel locks the store and discards any unsent password input.
    pub(super) fn remote_clear_master_password(&mut self, cx: &mut Context<Self>) {
        clear_remote_master_password_state(&mut self.remote_master_password);
        self.remote_master_password_input
            .update(cx, |input, cx| input.set_value(String::new(), cx));
    }

    /// Connect interactively: an unknown SFTP host key pauses for explicit
    /// TOFU confirmation instead of connecting.
    pub(super) fn remote_connect(
        &mut self,
        conn: &npp_core::remote::RemoteConnection,
        cx: &mut Context<Self>,
    ) {
        self.remote_host_key_prompt = None;
        self.remote_status = loc_format(self.loc.get("remote.connecting"), &[&conn.host]);
        if let Some(mut previous) = self.remote_session.take() {
            previous.quit();
        }
        match npp_core::remote::RemoteSession::connect_interactive(conn) {
            Ok(npp_core::remote::RemoteConnectOutcome::Connected(session)) => {
                self.finish_remote_connect(session);
            }
            Ok(npp_core::remote::RemoteConnectOutcome::UnknownHostKey(challenge)) => {
                let info = challenge.info();
                self.remote_status = loc_format(
                    self.loc.get("remote.host_key_waiting"),
                    &[&info.host, &info.port.to_string()],
                );
                self.remote_host_key_prompt = Some(RemoteHostKeyPrompt {
                    connection: conn.clone(),
                    challenge,
                });
                self.remote_files.clear();
            }
            Err(e) => {
                self.remote_status =
                    loc_format(self.loc.get("remote.connection_error"), &[&e.to_string()]);
                self.remote_files.clear();
            }
        }
        cx.notify();
    }

    /// List the remote directory and store `session` after a successful connect.
    fn finish_remote_connect(&mut self, mut session: npp_core::remote::RemoteSession) {
        match session.list() {
            Ok(files) => {
                self.remote_status = loc_format(
                    self.loc.get("remote.connected_entries"),
                    &[&files.len().to_string()],
                );
                self.remote_files = files;
            }
            Err(e) => {
                self.remote_status =
                    loc_format(self.loc.get("remote.list_failed"), &[&e.to_string()]);
                self.remote_files.clear();
            }
        }
        self.remote_session = Some(session);
    }

    /// User approved the unknown host key: append it to known_hosts, then
    /// connect with strict verification. Any write or connect failure leaves
    /// no session and reports the error.
    pub(super) fn remote_confirm_host_key(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.remote_host_key_prompt.take() else {
            return;
        };
        match prompt.challenge.trust() {
            Ok(()) => match npp_core::remote::RemoteSession::connect(&prompt.connection) {
                Ok(session) => self.finish_remote_connect(session),
                Err(e) => {
                    self.remote_status =
                        loc_format(self.loc.get("remote.connection_error"), &[&e.to_string()]);
                    self.remote_files.clear();
                }
            },
            Err(e) => {
                self.remote_status = loc_format(
                    self.loc.get("remote.host_key_trust_failed"),
                    &[&e.to_string()],
                );
                self.remote_files.clear();
            }
        }
        cx.notify();
    }

    /// User rejected or cancelled the unknown host key: do not connect and do
    /// not modify known_hosts.
    pub(super) fn remote_reject_host_key(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.remote_host_key_prompt.take() else {
            return;
        };
        let info = prompt.challenge.info();
        self.remote_status = loc_format(
            self.loc.get("remote.host_key_rejected"),
            &[&info.host, &info.port.to_string()],
        );
        self.remote_files.clear();
        cx.notify();
    }

    /// Reload the current remote directory listing.
    pub(super) fn remote_refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.remote_session.as_mut() {
            match session.list() {
                Ok(files) => {
                    self.remote_status =
                        loc_format(self.loc.get("remote.entries"), &[&files.len().to_string()]);
                    self.remote_files = files;
                }
                Err(e) => {
                    self.remote_status =
                        loc_format(self.loc.get("remote.list_failed"), &[&e.to_string()]);
                }
            }
        }
        cx.notify();
    }

    /// Enter a subdirectory (or go up when `name` is `".."`).
    pub(super) fn remote_cd(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(session) = self.remote_session.as_mut() {
            let target = if name == ".." {
                npp_core::remote::parent_remote_path(session.pwd())
            } else if name.starts_with('/') {
                name.to_string()
            } else {
                npp_core::remote::join_remote_path(session.pwd(), name)
            };
            match session.cwd(&target) {
                Ok(()) => match session.list() {
                    Ok(files) => {
                        self.remote_status = loc_format(
                            self.loc.get("remote.entries_in"),
                            &[&files.len().to_string(), session.pwd()],
                        );
                        self.remote_files = files;
                    }
                    Err(e) => {
                        self.remote_status =
                            loc_format(self.loc.get("remote.list_failed"), &[&e.to_string()]);
                        self.remote_files.clear();
                    }
                },
                Err(e) => {
                    self.remote_status =
                        loc_format(self.loc.get("remote.cd_failed"), &[&e.to_string()]);
                }
            }
        }
        cx.notify();
    }

    /// Download a remote file and open it in a new tab.
    pub(super) fn remote_open_file(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Err(error) = npp_core::remote::validate_remote_name(name) {
            self.remote_status = loc_format(self.loc.get("remote.download_failed"), &[&error]);
            cx.notify();
            return;
        }
        let Some(session) = self.remote_session.as_mut() else {
            return;
        };
        let path = npp_core::remote::join_remote_path(session.pwd(), name);
        let target = match remote_download_dir().and_then(|dir| local_download_path(&dir, name)) {
            Ok(target) => target,
            Err(e) => {
                self.remote_status =
                    loc_format(self.loc.get("remote.write_failed"), &[&e.to_string()]);
                cx.notify();
                return;
            }
        };
        match session.download_to_file(&path, &target, npp_core::remote::DownloadOptions::default())
        {
            Ok(bytes) => {
                self.open_path(target, cx);
                self.remote_status = loc_format(
                    self.loc.get("remote.downloaded"),
                    &[name, &bytes.to_string()],
                );
            }
            Err(e) => {
                self.remote_status =
                    loc_format(self.loc.get("remote.download_failed"), &[&e.to_string()]);
            }
        }
        cx.notify();
    }

    /// Upload the active document to the current remote directory.
    pub(super) fn remote_upload_active(&mut self, cx: &mut Context<Self>) {
        // Read the active document first (avoids borrowing `self` twice).
        let payload = self.tabs.get(self.active_index()).map(|tab| {
            let v = tab.view.read(cx);
            (
                v.state.text(),
                v.state
                    .file_name()
                    .unwrap_or_else(|| "untitled.txt".to_string()),
            )
        });
        let Some((text, name)) = payload else {
            return;
        };
        let Some(session) = self.remote_session.as_mut() else {
            self.remote_status = self.loc.get("remote.not_connected").to_string();
            cx.notify();
            return;
        };
        let remote_path = npp_core::remote::join_remote_path(session.pwd(), &name);
        let status = match session.store(&remote_path, text.as_bytes()) {
            Ok(()) => loc_format(self.loc.get("remote.uploaded"), &[&name]),
            Err(e) => loc_format(self.loc.get("remote.upload_failed"), &[&e.to_string()]),
        };
        self.remote_refresh(cx);
        self.remote_status = status;
        cx.notify();
    }

    /// Delete a remote file by name.
    pub(super) fn remote_delete(&mut self, name: &str, cx: &mut Context<Self>) {
        let status = if let Some(session) = self.remote_session.as_mut() {
            match npp_core::remote::validate_remote_name(name) {
                Ok(()) => {
                    let path = npp_core::remote::join_remote_path(session.pwd(), name);
                    match session.delete(&path) {
                        Ok(()) => loc_format(self.loc.get("remote.deleted"), &[name]),
                        Err(e) => {
                            loc_format(self.loc.get("remote.delete_failed"), &[&e.to_string()])
                        }
                    }
                }
                Err(e) => loc_format(self.loc.get("remote.delete_failed"), &[&e]),
            }
        } else {
            String::new()
        };
        self.remote_refresh(cx);
        if !status.is_empty() {
            self.remote_status = status;
        }
        cx.notify();
    }

    /// Switch the quick-connect protocol, following the protocol default port
    /// (FTP 21 / explicit FTPS 21 / implicit FTPS 990 / SFTP 22) while keeping
    /// a user-entered custom port.
    pub(super) fn remote_switch_protocol(
        &mut self,
        protocol: npp_core::remote::RemoteProtocol,
        cx: &mut Context<Self>,
    ) {
        let previous = self.remote_protocol;
        self.remote_protocol = protocol;
        if protocol == npp_core::remote::RemoteProtocol::Sftp {
            self.remote_passive = true;
        }
        if !protocol.uses_tls() {
            self.remote_data_protection = npp_core::remote::FtpDataProtection::Private;
        }
        let current = self.remote_port_input.read(cx).value().to_string();
        let next = npp_core::remote::port_text_after_protocol_switch(&current, previous, protocol);
        if next != current {
            self.remote_port_input
                .update(cx, |input, cx| input.set_value(next, cx));
        }
        cx.notify();
    }

    /// Localized message for connection-store load/save errors. Never include
    /// connection data or master passwords beyond the core's generic errors.
    fn remote_store_error_message(&self, error: &npp_core::remote::ConnectionStoreError) -> String {
        match error {
            npp_core::remote::ConnectionStoreError::InvalidMasterPassword => {
                self.loc.get("remote.master_password_empty").to_string()
            }
            npp_core::remote::ConnectionStoreError::MasterPasswordRequired => {
                self.loc.get("remote.master_password_required").to_string()
            }
            npp_core::remote::ConnectionStoreError::WrongMasterPasswordOrCorrupted => {
                self.loc.get("remote.master_password_error").to_string()
            }
            _ => loc_format(self.loc.get("remote.store_error"), &[&error.to_string()]),
        }
    }

    /// Reload saved profiles into the panel cache. Encrypted stores require the
    /// in-memory master password; errors are shown without secret material.
    pub(super) fn remote_reload_connections(&mut self, cx: &mut Context<Self>) {
        match npp_core::remote::load_connections_with_password(self.remote_master_password.as_ref())
        {
            Ok(loaded) => record_remote_connections_load_success(
                &mut self.remote_connections,
                &mut self.remote_connections_load_failed,
                loaded.connections,
            ),
            Err(error) => {
                let discard_password = matches!(
                    error,
                    npp_core::remote::ConnectionStoreError::WrongMasterPasswordOrCorrupted
                );
                record_remote_connections_load_failure(
                    &mut self.remote_connections,
                    &mut self.remote_connections_load_failed,
                    &mut self.remote_master_password,
                    &error,
                );
                if discard_password {
                    self.remote_clear_master_password(cx);
                }
                self.remote_status = self.remote_store_error_message(&error);
            }
        }
    }

    /// Set a new master password or unlock an existing encrypted store.
    /// Enabling encryption immediately rewrites a legacy plain-text store
    /// encrypted; a wrong password leaves the file untouched.
    pub(super) fn remote_apply_master_password(&mut self, cx: &mut Context<Self>) {
        let entered = self
            .remote_master_password_input
            .read(cx)
            .value()
            .to_string();
        let password = match npp_core::remote::MasterPassword::new(entered) {
            Ok(password) => password,
            Err(_) => {
                self.remote_status = self.loc.get("remote.master_password_empty").to_string();
                cx.notify();
                return;
            }
        };
        match npp_core::remote::load_connections_with_password(Some(&password)) {
            Ok(loaded) => {
                let encrypted = loaded.encrypted;
                record_remote_connections_load_success(
                    &mut self.remote_connections,
                    &mut self.remote_connections_load_failed,
                    loaded.connections,
                );
                if encrypted {
                    self.remote_master_password = Some(password);
                    self.remote_master_password_input
                        .update(cx, |input, cx| input.set_value(String::new(), cx));
                    self.remote_status = self
                        .loc
                        .get("remote.master_password_enabled_status")
                        .to_string();
                } else {
                    match npp_core::remote::save_connections_with_password(
                        &self.remote_connections,
                        Some(&password),
                    ) {
                        Ok(()) => {
                            self.remote_master_password = Some(password);
                            self.remote_master_password_input
                                .update(cx, |input, cx| input.set_value(String::new(), cx));
                            self.remote_status = self
                                .loc
                                .get("remote.master_password_enabled_status")
                                .to_string();
                        }
                        Err(error) => {
                            let message = self.remote_store_error_message(&error);
                            self.remote_status = message;
                        }
                    }
                }
            }
            Err(error) => {
                let discard_password = matches!(
                    error,
                    npp_core::remote::ConnectionStoreError::WrongMasterPasswordOrCorrupted
                );
                record_remote_connections_load_failure(
                    &mut self.remote_connections,
                    &mut self.remote_connections_load_failed,
                    &mut self.remote_master_password,
                    &error,
                );
                if discard_password {
                    self.remote_clear_master_password(cx);
                }
                let message = self.remote_store_error_message(&error);
                self.remote_status = message;
            }
        }
        cx.notify();
    }

    /// Remove master-password encryption and rewrite the store as plain text.
    /// The current in-memory password or a freshly entered one is required
    /// when the store is encrypted; failures leave the encrypted file intact.
    pub(super) fn remote_disable_master_password(&mut self, cx: &mut Context<Self>) {
        let entered = self
            .remote_master_password_input
            .read(cx)
            .value()
            .to_string();
        self.remote_master_password_input
            .update(cx, |input, cx| input.set_value(String::new(), cx));
        let result = if entered.is_empty() {
            npp_core::remote::disable_connection_encryption(self.remote_master_password.as_ref())
        } else {
            match npp_core::remote::MasterPassword::new(entered) {
                Ok(password) => npp_core::remote::disable_connection_encryption(Some(&password)),
                Err(error) => Err(error),
            }
        };
        match result {
            Ok(connections) => {
                record_remote_connections_load_success(
                    &mut self.remote_connections,
                    &mut self.remote_connections_load_failed,
                    connections,
                );
                self.remote_master_password = None;
                self.remote_status = self
                    .loc
                    .get("remote.master_password_disabled_status")
                    .to_string();
            }
            Err(error) => {
                record_remote_connections_load_failure(
                    &mut self.remote_connections,
                    &mut self.remote_connections_load_failed,
                    &mut self.remote_master_password,
                    &error,
                );
                let message = self.remote_store_error_message(&error);
                self.remote_status = message;
            }
        }
        cx.notify();
    }

    /// Save the quick-connect form as a connection profile.
    pub(super) fn remote_save_connection(&mut self, cx: &mut Context<Self>) {
        if !remote_connection_save_allowed(self.remote_connections_load_failed) {
            self.remote_status = self.loc.get("remote.store_load_failed").to_string();
            cx.notify();
            return;
        }
        let host = self.remote_host_input.read(cx).value().trim().to_string();
        if host.is_empty() {
            self.remote_status = self.loc.get("remote.enter_host").to_string();
            cx.notify();
            return;
        }
        let name = self.remote_name_input.read(cx).value().trim().to_string();
        let name = if name.is_empty() { host.clone() } else { name };
        let form = QuickConnectForm {
            name,
            host,
            username: self.remote_user_input.read(cx).value().trim().to_string(),
            password: self.remote_pass_input.read(cx).value().to_string(),
            protocol: self.remote_protocol,
            port_text: self.remote_port_input.read(cx).value().to_string(),
            remote_dir_text: self.remote_dir_input.read(cx).value().to_string(),
            key_path_text: self.remote_key_input.read(cx).value().to_string(),
            key_passphrase: self.remote_passphrase_input.read(cx).value().to_string(),
            use_ssh_agent: self.remote_use_ssh_agent,
            ca_cert_path_text: self.remote_ca_cert_input.read(cx).value().to_string(),
            accept_invalid_certs: self.remote_accept_invalid_certs,
            client_cert_path_text: self.remote_client_cert_input.read(cx).value().to_string(),
            client_key_path_text: self.remote_client_key_input.read(cx).value().to_string(),
            client_key_passphrase: self
                .remote_client_key_passphrase_input
                .read(cx)
                .value()
                .to_string(),
            passive: self.remote_passive,
            data_protection: self.remote_data_protection,
        };
        // Re-read the store just before saving so profiles changed by another
        // process or manual editing are merged instead of overwritten, and a
        // store that became encrypted (or unreadable) is never downgraded.
        let conns = match npp_core::remote::load_connections_with_password(
            self.remote_master_password.as_ref(),
        ) {
            Ok(loaded) => {
                self.remote_connections_load_failed = false;
                loaded.connections
            }
            Err(error) => {
                let discard_password = matches!(
                    error,
                    npp_core::remote::ConnectionStoreError::WrongMasterPasswordOrCorrupted
                );
                record_remote_connections_load_failure(
                    &mut self.remote_connections,
                    &mut self.remote_connections_load_failed,
                    &mut self.remote_master_password,
                    &error,
                );
                if discard_password {
                    self.remote_clear_master_password(cx);
                }
                let message = self.remote_store_error_message(&error);
                self.remote_status = message;
                cx.notify();
                return;
            }
        };
        let existing = conns.iter().find(|c| c.name == form.name).cloned();
        let conn = match form.to_connection(existing.as_ref()) {
            Ok(conn) => conn,
            Err(error) => {
                self.remote_status = loc_format(self.loc.get("remote.invalid_settings"), &[&error]);
                cx.notify();
                return;
            }
        };
        let conns = merge_remote_connections(conns, conn.clone());
        match npp_core::remote::save_connections_with_password(
            &conns,
            self.remote_master_password.as_ref(),
        ) {
            Ok(()) => {
                self.remote_connections = conns;
                self.remote_port_input
                    .update(cx, |input, cx| input.set_value(conn.port.to_string(), cx));
                let remote_dir = conn.remote_dir.clone();
                self.remote_dir_input
                    .update(cx, |input, cx| input.set_value(remote_dir, cx));
                let key_path = conn.key_path.clone();
                self.remote_key_input
                    .update(cx, |input, cx| input.set_value(key_path, cx));
                self.remote_use_ssh_agent = conn.use_ssh_agent;
                let ca_cert_path = conn.ca_cert_path.clone();
                self.remote_ca_cert_input
                    .update(cx, |input, cx| input.set_value(ca_cert_path, cx));
                self.remote_accept_invalid_certs = conn.accept_invalid_certs;
                let client_cert_path = conn.client_cert_path.clone();
                self.remote_client_cert_input
                    .update(cx, |input, cx| input.set_value(client_cert_path, cx));
                let client_key_path = conn.client_key_path.clone();
                self.remote_client_key_input
                    .update(cx, |input, cx| input.set_value(client_key_path, cx));
                self.remote_passive = conn.passive;
                self.remote_data_protection = conn.data_protection_kind().unwrap_or_default();
                self.remote_status =
                    loc_format(self.loc.get("remote.saved_connection"), &[&conn.name]);
                self.remote_connect(&conn, cx);
            }
            Err(e) => {
                let message = self.remote_store_error_message(&e);
                self.remote_status = message;
            }
        }
        cx.notify();
    }

    pub(super) fn render_remote_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let connections = self.remote_connections.clone();
        let master_password_enabled = self.remote_master_password.is_some();
        let conn_items: Vec<gpui::AnyElement> = connections
            .iter()
            .enumerate()
            .map(|(i, conn)| {
                let name = conn.name.clone();
                let host = conn.host.clone();
                let port = conn.port;
                let protocol = conn
                    .protocol_kind()
                    .map(|protocol| protocol.as_str().to_string())
                    .unwrap_or_else(|_| conn.protocol.clone());
                let label = format!("{name} ({protocol}://{host}:{port})");
                let conn_clone = conn.clone();
                div()
                    .id(gpui::SharedString::from(format!("remote-{i}")))
                    .px(px(6.0))
                    .py(px(3.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        apply_saved_connection_protection(
                            &conn_clone,
                            &mut this.remote_protocol,
                            &mut this.remote_data_protection,
                        );
                        this.remote_connect(&conn_clone, cx);
                    }))
                    .child(label)
                    .into_any_element()
            })
            .collect();

        let connected = self.remote_session.is_some();
        let pwd = self
            .remote_session
            .as_ref()
            .map(|s| s.pwd().to_string())
            .unwrap_or_default();

        // File listing rows (directories first).
        let mut entries: Vec<(bool, String, u64)> = self
            .remote_files
            .iter()
            .map(|f| (f.is_dir, f.name.clone(), f.size))
            .collect();
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let file_rows: Vec<gpui::AnyElement> = entries
            .iter()
            .enumerate()
            .map(|(i, (is_dir, name, size))| {
                let is_dir = *is_dir;
                let name = name.clone();
                let name_del = name.clone();
                let label = if is_dir {
                    loc_format(self.loc.get("remote.dir_label"), &[&name])
                } else {
                    loc_format(
                        self.loc.get("remote.file_size_label"),
                        &[&name, &size.to_string()],
                    )
                };
                let name_open = name.clone();
                let mut row = crate::components::ListItem::new(("rf", i))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        if is_dir {
                            this.remote_cd(&name_open, cx);
                        } else {
                            this.remote_open_file(&name_open, cx);
                        }
                    }))
                    .child(crate::components::Label::new(label).truncate());
                if !is_dir {
                    row = row.end_slot(
                        crate::components::IconButton::new(("rf-del", i), "✕")
                            .style(crate::components::ButtonStyle::Transparent)
                            .size(crate::components::ButtonSize::Compact)
                            .hover_background(theme::danger_bg())
                            .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.remote_delete(&name_del, cx);
                            })),
                    );
                }
                row.into_any_element()
            })
            .collect();

        let input_box = |input: gpui::Entity<TextInput>, id: &'static str| {
            div()
                .id(id)
                .flex_1()
                .h(px(text_input::INPUT_HEIGHT))
                .border_1()
                .border_color(rgb(theme::chrome_border()))
                .rounded_md()
                .overflow_hidden()
                .child(input)
        };

        div()
            .id("remote-panel")
            .key_context("RemotePanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.remote_open = false;
                this.remote_host_key_prompt = None;
                this.remote_connections.clear();
                this.remote_connections_load_failed = false;
                this.remote_clear_master_password(cx);
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-3")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(560.0))
                    .max_h(relative(0.85))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(12.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .text_base()
                            .child(self.loc.get("remote.connections").to_string()),
                    )
                    .children(conn_items)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.master_password").to_string()),
                            )
                            .child(input_box(
                                self.remote_master_password_input.clone(),
                                "rmasterpass",
                            ))
                            .child(dialog_button(
                                self.loc.get("remote.master_password_apply").to_string(),
                                "remote-master-apply",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_apply_master_password(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("remote.master_password_remove").to_string(),
                                "remote-master-remove",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_disable_master_password(cx);
                                }),
                            )),
                    )
                    .child(
                        div().text_xs().child(
                            self.loc
                                .get(if master_password_enabled {
                                    "remote.master_password_state_on"
                                } else {
                                    "remote.master_password_state_off"
                                })
                                .to_string(),
                        ),
                    )
                    .child(
                        crate::components::Divider::horizontal()
                            .color(crate::components::DividerColor::Border),
                    )
                    // Quick-connect form.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.protocol").to_string()),
                            )
                            .child(toggle_chip(
                                format!(
                                    "{} ({})",
                                    npp_core::remote::RemoteProtocol::Ftp.label(),
                                    npp_core::remote::RemoteProtocol::Ftp.default_port()
                                ),
                                "remote-proto-ftp",
                                self.remote_protocol == npp_core::remote::RemoteProtocol::Ftp,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_switch_protocol(
                                        npp_core::remote::RemoteProtocol::Ftp,
                                        cx,
                                    );
                                }),
                            ))
                            .child(toggle_chip(
                                format!(
                                    "{} ({})",
                                    npp_core::remote::RemoteProtocol::Ftps.label(),
                                    npp_core::remote::RemoteProtocol::Ftps.default_port()
                                ),
                                "remote-proto-ftps",
                                self.remote_protocol == npp_core::remote::RemoteProtocol::Ftps,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_switch_protocol(
                                        npp_core::remote::RemoteProtocol::Ftps,
                                        cx,
                                    );
                                }),
                            ))
                            .child(toggle_chip(
                                format!(
                                    "{} ({})",
                                    npp_core::remote::RemoteProtocol::Ftpsi.label(),
                                    npp_core::remote::RemoteProtocol::Ftpsi.default_port()
                                ),
                                "remote-proto-ftpsi",
                                self.remote_protocol == npp_core::remote::RemoteProtocol::Ftpsi,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_switch_protocol(
                                        npp_core::remote::RemoteProtocol::Ftpsi,
                                        cx,
                                    );
                                }),
                            ))
                            .child(toggle_chip(
                                format!(
                                    "{} ({})",
                                    npp_core::remote::RemoteProtocol::Sftp.label(),
                                    npp_core::remote::RemoteProtocol::Sftp.default_port()
                                ),
                                "remote-proto-sftp",
                                self.remote_protocol == npp_core::remote::RemoteProtocol::Sftp,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_switch_protocol(
                                        npp_core::remote::RemoteProtocol::Sftp,
                                        cx,
                                    );
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.name").to_string()),
                            )
                            .child(input_box(self.remote_name_input.clone(), "rname"))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.host").to_string()),
                            )
                            .child(input_box(self.remote_host_input.clone(), "rhost")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.user").to_string()),
                            )
                            .child(input_box(self.remote_user_input.clone(), "ruser"))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.pass").to_string()),
                            )
                            .child(input_box(self.remote_pass_input.clone(), "rpass")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.key").to_string()),
                            )
                            .child(input_box(self.remote_key_input.clone(), "rkey"))
                            .child(toggle_chip(
                                self.loc.get("remote.ssh_agent").to_string(),
                                "remote-ssh-agent",
                                self.remote_use_ssh_agent,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_use_ssh_agent = !this.remote_use_ssh_agent;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.passphrase").to_string()),
                            )
                            .child(input_box(
                                self.remote_passphrase_input.clone(),
                                "rpassphrase",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.ca_cert").to_string()),
                            )
                            .child(input_box(self.remote_ca_cert_input.clone(), "rcacert"))
                            .child(toggle_chip(
                                self.loc.get("remote.insecure_tls").to_string(),
                                "remote-insecure-tls",
                                self.remote_accept_invalid_certs,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_accept_invalid_certs =
                                        !this.remote_accept_invalid_certs;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.client_cert").to_string()),
                            )
                            .child(input_box(
                                self.remote_client_cert_input.clone(),
                                "rclientcert",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.client_key").to_string()),
                            )
                            .child(input_box(
                                self.remote_client_key_input.clone(),
                                "rclientkey",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.passphrase").to_string()),
                            )
                            .child(input_box(
                                self.remote_client_key_passphrase_input.clone(),
                                "rclientkeypass",
                            )),
                    )
                    .when(self.remote_accept_invalid_certs, |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::spell_error()))
                                .child(self.loc.get("remote.insecure_tls_warning").to_string()),
                        )
                    })
                    .when(
                        self.remote_protocol != npp_core::remote::RemoteProtocol::Sftp,
                        |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .w(px(60.0))
                                            .child(self.loc.get("remote.data_mode").to_string()),
                                    )
                                    .child(toggle_chip(
                                        self.loc.get("remote.passive_mode").to_string(),
                                        "remote-mode-passive",
                                        self.remote_passive,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.remote_passive = true;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(toggle_chip(
                                        self.loc.get("remote.active_mode").to_string(),
                                        "remote-mode-active",
                                        !self.remote_passive,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.remote_passive = false;
                                            cx.notify();
                                        }),
                                    )),
                            )
                        },
                    )
                    .when(self.remote_protocol.uses_tls(), |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .w(px(60.0))
                                        .child(self.loc.get("remote.data_protection").to_string()),
                                )
                                .child(toggle_chip(
                                    self.loc.get("remote.data_protection_private").to_string(),
                                    "remote-prot-p",
                                    self.remote_data_protection
                                        == npp_core::remote::FtpDataProtection::Private,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.remote_data_protection =
                                            npp_core::remote::FtpDataProtection::Private;
                                        cx.notify();
                                    }),
                                ))
                                .child(toggle_chip(
                                    self.loc.get("remote.data_protection_clear").to_string(),
                                    "remote-prot-c",
                                    self.remote_data_protection
                                        == npp_core::remote::FtpDataProtection::Clear,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.remote_data_protection =
                                            npp_core::remote::FtpDataProtection::Clear;
                                        cx.notify();
                                    }),
                                )),
                        )
                        .when(
                            self.remote_data_protection
                                == npp_core::remote::FtpDataProtection::Clear,
                            |d| {
                                d.child(
                                    div().text_xs().text_color(rgb(theme::spell_error())).child(
                                        self.loc.get("remote.clear_data_warning").to_string(),
                                    ),
                                )
                            },
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.port").to_string()),
                            )
                            .child(input_box(self.remote_port_input.clone(), "rport"))
                            .child(
                                div()
                                    .w(px(60.0))
                                    .child(self.loc.get("remote.dir").to_string()),
                            )
                            .child(input_box(self.remote_dir_input.clone(), "rdir"))
                            .child(dialog_button(
                                self.loc.get("remote.connect").to_string(),
                                "remote-connect",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.remote_save_connection(cx);
                                }),
                            )),
                    )
                    // Remote directory listing.
                    .when(connected, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(div().text_xs().child(pwd.clone()))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(4.0))
                                        .child(dialog_button(
                                            self.loc.get("remote.up").to_string(),
                                            "remote-up",
                                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                                this.remote_cd("..", cx);
                                            }),
                                        ))
                                        .child(dialog_button(
                                            self.loc.get("remote.upload").to_string(),
                                            "remote-upload",
                                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                                this.remote_upload_active(cx);
                                            }),
                                        ))
                                        .child(dialog_button(
                                            self.loc.get("remote.refresh").to_string(),
                                            "remote-refresh",
                                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                                this.remote_refresh(cx);
                                            }),
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id("remote-files")
                                .h(px(220.0))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .border_1()
                                .border_color(rgb(theme::chrome_border()))
                                .rounded_md()
                                .children(file_rows),
                        )
                    })
                    .children((!self.remote_status.is_empty()).then(|| {
                        crate::components::Banner::new()
                            .severity(crate::components::Severity::from_message(
                                &self.remote_status,
                            ))
                            .child(self.remote_status.clone())
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "remote-close",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    if let Some(session) = this.remote_session.as_mut() {
                                        session.quit();
                                    }
                                    this.remote_session = None;
                                    this.remote_files.clear();
                                    this.remote_connections.clear();
                                    this.remote_connections_load_failed = false;
                                    this.remote_host_key_prompt = None;
                                    this.remote_clear_master_password(cx);
                                    this.remote_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    /// Confirmation dialog for an unknown SFTP host key (TOFU). Rejecting,
    /// clicking the backdrop or pressing Escape drops the pending connection
    /// without modifying known_hosts.
    pub(super) fn render_remote_host_key_confirm(
        &mut self,
        info: npp_core::remote::HostKeyInfo,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id("remote-host-key-backdrop")
            .key_context("RemoteHostKeyConfirm")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.remote_reject_host_key(cx);
            }))
            .child(
                div()
                    .id("remote-host-key-dialog")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(520.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .text_base()
                            .child(self.loc.get("remote.host_key_title").to_string()),
                    )
                    .child(loc_format(
                        self.loc.get("remote.host_key_summary"),
                        &[&info.host, &info.port.to_string()],
                    ))
                    .child(loc_format(
                        self.loc.get("remote.host_key_details"),
                        &[&info.key_type, &info.fingerprint_sha256],
                    ))
                    .child(loc_format(
                        self.loc.get("remote.host_key_known_hosts"),
                        &[&info.known_hosts_path.display().to_string()],
                    ))
                    .child(self.loc.get("remote.host_key_warning").to_string())
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("remote.host_key_reject").to_string(),
                                "remote-host-key-reject",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.remote_reject_host_key(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("remote.host_key_trust").to_string(),
                                "remote-host-key-trust",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.remote_confirm_host_key(cx);
                                }),
                            )),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_paths_stay_inside_cache_directory() {
        let dir = std::env::temp_dir().join("npp-remote-panel-test");
        let path = local_download_path(&dir, "notes.txt").expect("valid name");
        assert_eq!(path.parent(), Some(dir.as_path()));
        for bad in ["../escape", "a/b", "a\\b", ".", "..", "", "nul\0byte"] {
            assert!(local_download_path(&dir, bad).is_err(), "{bad:?}");
        }
    }

    fn sftp_form(port_text: &str, remote_dir_text: &str, key_path_text: &str) -> QuickConnectForm {
        QuickConnectForm {
            name: "dev".to_string(),
            host: "example.com".to_string(),
            username: "alice".to_string(),
            password: "secret".to_string(),
            protocol: npp_core::remote::RemoteProtocol::Sftp,
            port_text: port_text.to_string(),
            remote_dir_text: remote_dir_text.to_string(),
            key_path_text: key_path_text.to_string(),
            key_passphrase: String::new(),
            use_ssh_agent: false,
            ca_cert_path_text: String::new(),
            accept_invalid_certs: false,
            client_cert_path_text: String::new(),
            client_key_path_text: String::new(),
            client_key_passphrase: String::new(),
            passive: true,
            data_protection: npp_core::remote::FtpDataProtection::Private,
        }
    }

    #[test]
    fn quick_connect_form_builds_connection_with_custom_port_and_dir() {
        let conn = sftp_form(" 2222 ", " /srv/app ", "")
            .to_connection(None)
            .expect("valid form");
        assert_eq!(conn.name, "dev");
        assert_eq!(conn.host, "example.com");
        assert_eq!(conn.username, "alice");
        assert_eq!(conn.password, "secret");
        assert_eq!(conn.protocol, "sftp");
        assert_eq!(
            conn.protocol_kind().unwrap(),
            npp_core::remote::RemoteProtocol::Sftp
        );
        assert_eq!(conn.port, 2222);
        assert_eq!(conn.remote_dir, "/srv/app");
        assert_eq!(conn.key_path, "");
        assert!(!conn.use_ssh_agent);
    }

    #[test]
    fn quick_connect_form_selects_ssh_agent_and_rejects_it_for_ftp() {
        let mut form = sftp_form(" 2222 ", " /srv/app ", "   ");
        form.use_ssh_agent = true;
        let conn = form.to_connection(None).expect("agent auth");
        assert!(conn.use_ssh_agent);
        assert_eq!(conn.key_path, "");
        assert_eq!(conn.port, 2222);
        assert_eq!(conn.remote_dir, "/srv/app");
        assert_eq!(conn.password, "secret");

        // A key file and the agent toggle are both kept; the key file wins.
        form.key_path_text = "/home/alice/.ssh/id_ed25519".to_string();
        let conn = form.to_connection(None).expect("key + agent");
        assert!(conn.use_ssh_agent);
        assert_eq!(conn.key_path, "/home/alice/.ssh/id_ed25519");

        form.protocol = npp_core::remote::RemoteProtocol::Ftp;
        form.key_path_text.clear();
        let error = match form.to_connection(None) {
            Ok(_) => panic!("FTP with ssh-agent must be rejected"),
            Err(error) => error,
        };
        assert!(error.contains("SSH agent"), "{error}");
    }

    #[test]
    fn quick_connect_form_stores_trimmed_key_path_and_empty_clears_it() {
        let conn = sftp_form("", "", " /home/alice/.ssh/id_ed25519 ")
            .to_connection(None)
            .expect("key path");
        assert_eq!(conn.key_path, "/home/alice/.ssh/id_ed25519");
        assert_eq!(conn.password, "secret");

        let password_conn = sftp_form("", "", "   ")
            .to_connection(None)
            .expect("password auth");
        assert_eq!(password_conn.key_path, "");
    }

    #[test]
    fn quick_connect_form_defaults_and_existing_profile_preservation() {
        let defaults = sftp_form("", "", "").to_connection(None).expect("defaults");
        assert_eq!(defaults.port, 22);
        assert_eq!(defaults.remote_dir, "/");
        assert_eq!(defaults.key_path, "");

        let existing = npp_core::remote::RemoteConnection {
            name: "dev".to_string(),
            host: "old.example.com".to_string(),
            port: 2200,
            username: "old".to_string(),
            password: String::new(),
            remote_dir: "/srv/data".to_string(),
            protocol: "sftp".to_string(),
            key_path: "/home/old/.ssh/id_rsa".to_string(),
            key_passphrase: "old passphrase".to_string(),
            use_ssh_agent: true,
            ca_cert_path: String::new(),
            accept_invalid_certs: false,
            client_cert_path: String::new(),
            client_key_path: String::new(),
            client_key_passphrase: String::new(),
            passive: true,
            data_protection: "private".to_string(),
        };
        let kept = sftp_form("", "", "")
            .to_connection(Some(&existing))
            .expect("kept");
        assert_eq!(kept.port, 2200);
        assert_eq!(kept.remote_dir, "/srv/data");
        assert_eq!(kept.host, "example.com");
        // Credential fields are explicit: empty key text, empty passphrase and
        // an off toggle select password authentication instead of inheriting
        // from the existing profile.
        assert_eq!(kept.key_path, "");
        assert_eq!(kept.key_passphrase, "");
        assert!(!kept.use_ssh_agent);

        let overridden = sftp_form("2022", "/opt/app", "/home/dev/.ssh/id_ed25519")
            .to_connection(Some(&existing))
            .expect("override");
        assert_eq!(overridden.port, 2022);
        assert_eq!(overridden.remote_dir, "/opt/app");
        assert_eq!(overridden.key_path, "/home/dev/.ssh/id_ed25519");
    }

    #[test]
    fn quick_connect_form_rejects_invalid_port_and_remote_dir() {
        assert!(sftp_form("0", "", "").to_connection(None).is_err());
        assert!(sftp_form("not-a-port", "", "").to_connection(None).is_err());
        assert!(
            sftp_form("22", "../escape", "")
                .to_connection(None)
                .is_err()
        );
    }

    #[test]
    fn quick_connect_form_rejects_invalid_key_path_and_ftp_keys() {
        for bad in ["/home/alice/key\0", "/home/alice/key\n", "/home/alice/"] {
            assert!(
                sftp_form("22", "/", bad).to_connection(None).is_err(),
                "{bad:?}"
            );
        }
        let mut ftp_form = sftp_form("21", "/", "/home/alice/.ssh/id_ed25519");
        ftp_form.protocol = npp_core::remote::RemoteProtocol::Ftp;
        assert!(ftp_form.to_connection(None).is_err());

        let agent_ftp = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftp,
            use_ssh_agent: true,
            ..sftp_form("21", "/", "")
        };
        assert!(agent_ftp.to_connection(None).is_err());

        let passphrase_ftp = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftp,
            key_passphrase: "secret-phrase".to_string(),
            ..sftp_form("21", "/", "")
        };
        let error = match passphrase_ftp.to_connection(None) {
            Ok(_) => panic!("FTP with a key passphrase must be rejected"),
            Err(error) => error,
        };
        assert!(error.contains("passphrase"), "{error}");
        assert!(!error.contains("secret-phrase"), "{error}");
    }

    #[test]
    fn quick_connect_form_stores_key_passphrase_verbatim_and_empty_clears_it() {
        let mut form = sftp_form("", "", "/home/alice/.ssh/id_ed25519");
        form.key_passphrase = " pass phrase ".to_string();
        let conn = form.to_connection(None).expect("passphrase");
        assert_eq!(conn.key_path, "/home/alice/.ssh/id_ed25519");
        assert_eq!(conn.key_passphrase, " pass phrase ");
        // The password stays independent from the key passphrase.
        assert_eq!(conn.password, "secret");

        let existing = npp_core::remote::RemoteConnection {
            key_passphrase: "saved passphrase".to_string(),
            ..conn.clone()
        };
        form.key_passphrase.clear();
        let cleared = form.to_connection(Some(&existing)).expect("cleared");
        assert_eq!(cleared.key_passphrase, "");
        assert_eq!(cleared.key_path, "/home/alice/.ssh/id_ed25519");
    }

    #[test]
    fn quick_connect_form_builds_ftps_connection_with_tls_options() {
        let mut form = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftps,
            ca_cert_path_text: " /etc/ssl/ca.pem ".to_string(),
            accept_invalid_certs: true,
            ..sftp_form("", "/", "")
        };
        let conn = form.to_connection(None).expect("valid FTPS form");
        assert_eq!(conn.protocol, "ftps");
        assert_eq!(conn.port, 21);
        assert_eq!(conn.ca_cert_path, "/etc/ssl/ca.pem");
        assert!(conn.accept_invalid_certs);
        assert_eq!(
            conn.protocol_kind().unwrap(),
            npp_core::remote::RemoteProtocol::Ftps
        );

        // Plain FTP keeps its TLS fields rejected; FTPS rejects SFTP keys.
        form.protocol = npp_core::remote::RemoteProtocol::Ftp;
        assert!(form.to_connection(None).is_err());
        form.protocol = npp_core::remote::RemoteProtocol::Ftps;
        form.key_path_text = "/home/alice/.ssh/id_ed25519".to_string();
        assert!(form.to_connection(None).is_err());

        // Empty CA field and off toggle are the safe defaults.
        let safe = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftps,
            ca_cert_path_text: String::new(),
            accept_invalid_certs: false,
            ..sftp_form("", "/", "")
        };
        let conn = safe.to_connection(None).expect("safe FTPS defaults");
        assert_eq!(conn.ca_cert_path, "");
        assert!(!conn.accept_invalid_certs);
    }

    #[test]
    fn quick_connect_form_builds_ftps_client_certificate_connection() {
        let mut form = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftps,
            client_cert_path_text: " /etc/ssl/client.pem ".to_string(),
            client_key_path_text: " /etc/ssl/client.key ".to_string(),
            client_key_passphrase: " pass phrase ".to_string(),
            ..sftp_form("", "/", "")
        };
        let conn = form.to_connection(None).expect("valid FTPS client auth");
        assert_eq!(conn.client_cert_path, "/etc/ssl/client.pem");
        assert_eq!(conn.client_key_path, "/etc/ssl/client.key");
        assert_eq!(conn.client_key_passphrase, " pass phrase ");
        assert_eq!(conn.ca_cert_path, "");
        assert!(!conn.accept_invalid_certs);

        let implicit = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftpsi,
            ..form.clone()
        };
        let conn = implicit
            .to_connection(None)
            .expect("implicit FTPS client auth");
        assert_eq!(conn.protocol, "ftpsi");
        assert_eq!(conn.port, 990);
        assert_eq!(conn.client_key_path, "/etc/ssl/client.key");

        // Empty client fields clear authentication (no profile inheritance).
        form.client_cert_path_text.clear();
        form.client_key_path_text.clear();
        form.client_key_passphrase.clear();
        let cleared = form.to_connection(None).expect("cleared client auth");
        assert_eq!(cleared.client_cert_path, "");
        assert_eq!(cleared.client_key_path, "");
        assert_eq!(cleared.client_key_passphrase, "");

        // Certificate and key must be paired; SFTP/FTP reject client auth.
        form.client_cert_path_text = "/etc/ssl/client.pem".to_string();
        assert!(form.to_connection(None).is_err());
        form.client_key_path_text = "/etc/ssl/client.key".to_string();
        form.client_key_passphrase.clear();
        form.protocol = npp_core::remote::RemoteProtocol::Ftp;
        let error = form.to_connection(None).unwrap_err();
        assert!(error.contains("only supported for FTPS"), "{error}");
        form.protocol = npp_core::remote::RemoteProtocol::Sftp;
        let error = form.to_connection(None).unwrap_err();
        assert!(error.contains("only supported for FTPS"), "{error}");
    }

    #[test]
    fn quick_connect_form_builds_implicit_ftps_connection_with_port_990() {
        let form = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftpsi,
            ca_cert_path_text: " /etc/ssl/ca.pem ".to_string(),
            accept_invalid_certs: true,
            ..sftp_form("", "/", "")
        };
        let conn = form.to_connection(None).expect("valid implicit FTPS form");
        assert_eq!(conn.protocol, "ftpsi");
        assert_eq!(
            conn.protocol_kind().unwrap(),
            npp_core::remote::RemoteProtocol::Ftpsi
        );
        assert_eq!(conn.port, 990);
        assert_eq!(conn.ca_cert_path, "/etc/ssl/ca.pem");
        assert!(conn.accept_invalid_certs);

        let key_form = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftpsi,
            key_path_text: "/home/alice/.ssh/id_ed25519".to_string(),
            ..sftp_form("", "/", "")
        };
        assert!(key_form.to_connection(None).is_err());
        let agent_form = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftpsi,
            use_ssh_agent: true,
            ..sftp_form("", "/", "")
        };
        assert!(agent_form.to_connection(None).is_err());
        let safe = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftpsi,
            ..sftp_form("", "/", "")
        };
        let conn = safe
            .to_connection(None)
            .expect("safe implicit FTPS defaults");
        assert_eq!(conn.port, 990);
        assert_eq!(conn.ca_cert_path, "");
        assert!(!conn.accept_invalid_certs);
    }

    #[test]
    fn quick_connect_form_builds_active_ftp_connection_and_rejects_sftp_active() {
        let default = sftp_form("", "/", "")
            .to_connection(None)
            .expect("default form");
        assert!(default.passive);

        let mut active = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftp,
            passive: false,
            ..sftp_form("21", "/", "")
        };
        let conn = active.to_connection(None).expect("active FTP form");
        assert_eq!(conn.protocol, "ftp");
        assert!(!conn.passive);

        active.protocol = npp_core::remote::RemoteProtocol::Ftps;
        active.ca_cert_path_text = " /etc/ssl/ca.pem ".to_string();
        let conn = active
            .to_connection(None)
            .expect("active explicit FTPS form");
        assert_eq!(conn.protocol, "ftps");
        assert!(!conn.passive);
        assert_eq!(conn.ca_cert_path, "/etc/ssl/ca.pem");

        active.protocol = npp_core::remote::RemoteProtocol::Ftpsi;
        let conn = active
            .to_connection(None)
            .expect("active implicit FTPS form");
        assert_eq!(conn.protocol, "ftpsi");
        assert!(!conn.passive);

        active.protocol = npp_core::remote::RemoteProtocol::Sftp;
        active.ca_cert_path_text.clear();
        let error = match active.to_connection(None) {
            Ok(_) => panic!("active SFTP form must be rejected"),
            Err(error) => error,
        };
        assert!(error.contains("Active FTP mode"), "{error}");
        assert!(!error.contains("secret"), "{error}");
    }

    #[test]
    fn quick_connect_form_builds_ftps_prot_c_and_rejects_it_for_ftp_or_sftp() {
        let default = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftps,
            ..sftp_form("", "/", "")
        }
        .to_connection(None)
        .expect("default FTPS form");
        assert_eq!(default.data_protection, "private");
        assert_eq!(
            default.data_protection_kind().unwrap(),
            npp_core::remote::FtpDataProtection::Private
        );

        let mut form = QuickConnectForm {
            protocol: npp_core::remote::RemoteProtocol::Ftps,
            data_protection: npp_core::remote::FtpDataProtection::Clear,
            ..sftp_form("", "/", "")
        };
        let explicit = form.to_connection(None).expect("explicit FTPS PROT C");
        assert_eq!(explicit.protocol, "ftps");
        assert_eq!(explicit.data_protection, "clear");
        assert_eq!(
            explicit.data_protection_kind().unwrap(),
            npp_core::remote::FtpDataProtection::Clear
        );

        form.protocol = npp_core::remote::RemoteProtocol::Ftpsi;
        let implicit = form.to_connection(None).expect("implicit FTPS PROT C");
        assert_eq!(implicit.protocol, "ftpsi");
        assert_eq!(implicit.port, 990);
        assert_eq!(implicit.data_protection, "clear");

        for protocol in [
            npp_core::remote::RemoteProtocol::Ftp,
            npp_core::remote::RemoteProtocol::Sftp,
        ] {
            form.protocol = protocol;
            let error = match form.to_connection(None) {
                Ok(_) => panic!("PROT C must be rejected for {protocol:?}"),
                Err(error) => error,
            };
            assert!(error.contains("only supported for FTPS"), "{error}");
            assert!(!error.contains("secret"), "{error}");
        }
    }

    #[test]
    fn save_merge_preserves_reloaded_profiles_and_replaces_same_name() {
        let external = npp_core::remote::RemoteConnection {
            name: "external".to_string(),
            host: "external.example.com".to_string(),
            ..npp_core::remote::RemoteConnection::default()
        };
        let old_dev = npp_core::remote::RemoteConnection {
            name: "dev".to_string(),
            host: "old.example.com".to_string(),
            ..npp_core::remote::RemoteConnection::default()
        };
        let new_dev = npp_core::remote::RemoteConnection {
            name: "dev".to_string(),
            host: "new.example.com".to_string(),
            ..npp_core::remote::RemoteConnection::default()
        };
        let merged = merge_remote_connections(vec![external.clone(), old_dev], new_dev.clone());
        assert_eq!(merged.len(), 2);
        assert!(
            merged
                .iter()
                .any(|conn| conn.name == "external" && conn.host == "external.example.com")
        );
        let dev_profiles: Vec<_> = merged.iter().filter(|conn| conn.name == "dev").collect();
        assert_eq!(dev_profiles.len(), 1);
        assert_eq!(dev_profiles[0], &new_dev);
    }

    #[test]
    fn closing_panel_clears_master_password_state() {
        let mut password = Some(npp_core::remote::MasterPassword::new("correct-password").unwrap());
        clear_remote_master_password_state(&mut password);
        assert!(password.is_none());
        assert!(!format!("{password:?}").contains("correct-password"));
    }

    #[test]
    fn failed_connection_load_blocks_saves_and_discards_password_on_auth_failure() {
        let mut connections = vec![npp_core::remote::RemoteConnection {
            name: "existing".to_string(),
            ..npp_core::remote::RemoteConnection::default()
        }];
        let mut load_failed = false;
        let mut password = Some(npp_core::remote::MasterPassword::new("correct-password").unwrap());
        assert!(remote_connection_save_allowed(load_failed));

        let error = npp_core::remote::ConnectionStoreError::WrongMasterPasswordOrCorrupted;
        record_remote_connections_load_failure(
            &mut connections,
            &mut load_failed,
            &mut password,
            &error,
        );
        assert!(connections.is_empty());
        assert!(load_failed);
        assert!(!remote_connection_save_allowed(load_failed));
        assert!(password.is_none());
        assert!(!format!("{password:?}").contains("correct-password"));

        // Other load errors also clear the cache and block saving but keep a
        // password that was not rejected by authentication.
        let mut password = Some(npp_core::remote::MasterPassword::new("other-password").unwrap());
        let error = npp_core::remote::ConnectionStoreError::Io(std::io::Error::other("read"));
        record_remote_connections_load_failure(
            &mut connections,
            &mut load_failed,
            &mut password,
            &error,
        );
        assert!(connections.is_empty());
        assert!(load_failed);
        assert!(password.is_some());

        // A successful reload clears the failure and re-enables saving.
        let restored = vec![npp_core::remote::RemoteConnection {
            name: "reloaded".to_string(),
            ..npp_core::remote::RemoteConnection::default()
        }];
        record_remote_connections_load_success(
            &mut connections,
            &mut load_failed,
            restored.clone(),
        );
        assert_eq!(connections, restored);
        assert!(!load_failed);
        assert!(remote_connection_save_allowed(load_failed));
    }

    #[test]
    fn saved_profile_protection_updates_form_for_prot_c_warning() {
        use npp_core::remote::{FtpDataProtection, RemoteConnection, RemoteProtocol};

        let mut protocol = RemoteProtocol::Ftp;
        let mut protection = FtpDataProtection::Private;
        let clear_ftps = RemoteConnection {
            protocol: "ftps".to_string(),
            data_protection: "clear".to_string(),
            ..RemoteConnection::default()
        };
        apply_saved_connection_protection(&clear_ftps, &mut protocol, &mut protection);
        assert_eq!(protocol, RemoteProtocol::Ftps);
        assert_eq!(protection, FtpDataProtection::Clear);
        assert!(protocol.uses_tls());
        assert_eq!(protection, FtpDataProtection::Clear);

        let implicit_private = RemoteConnection {
            protocol: "ftpsi".to_string(),
            data_protection: "private".to_string(),
            ..RemoteConnection::default()
        };
        apply_saved_connection_protection(&implicit_private, &mut protocol, &mut protection);
        assert_eq!(protocol, RemoteProtocol::Ftpsi);
        assert_eq!(protection, FtpDataProtection::Private);

        let sftp_clear = RemoteConnection {
            protocol: "sftp".to_string(),
            data_protection: "clear".to_string(),
            ..RemoteConnection::default()
        };
        apply_saved_connection_protection(&sftp_clear, &mut protocol, &mut protection);
        assert_eq!(protocol, RemoteProtocol::Sftp);
        assert_eq!(protection, FtpDataProtection::Private);
    }
}
