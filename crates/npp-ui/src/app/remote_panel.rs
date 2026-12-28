//! Remote file browser panel and FTP/SFTP actions.

use super::*;

impl NotepadApp {
    #[allow(dead_code)]
    /// Connect to `conn` and refresh the listing.
    pub(super) fn remote_connect(
        &mut self,
        conn: &npp_core::remote::RemoteConnection,
        cx: &mut Context<Self>,
    ) {
        self.remote_status = loc_format(self.loc.get("remote.connecting"), &[&conn.host]);
        match npp_core::remote::RemoteSession::connect(conn) {
            Ok(mut session) => {
                let files = session.list().unwrap_or_default();
                self.remote_status = loc_format(
                    self.loc.get("remote.connected_entries"),
                    &[&files.len().to_string()],
                );
                self.remote_files = files;
                self.remote_session = Some(session);
            }
            Err(e) => {
                self.remote_status =
                    loc_format(self.loc.get("remote.connection_error"), &[&e.to_string()]);
                self.remote_session = None;
                self.remote_files.clear();
            }
        }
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
                Ok(()) => {
                    let files = session.list().unwrap_or_default();
                    self.remote_status = loc_format(
                        self.loc.get("remote.entries_in"),
                        &[&files.len().to_string(), session.pwd()],
                    );
                    self.remote_files = files;
                }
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
        let Some(session) = self.remote_session.as_mut() else {
            return;
        };
        let path = npp_core::remote::join_remote_path(session.pwd(), name);
        match session.retrieve(&path) {
            Ok(bytes) => {
                // Write to a temp file and open it.
                let dir = std::env::temp_dir().join("notepadpp-rs-remote");
                let _ = std::fs::create_dir_all(&dir);
                let local = dir.join(name);
                match npp_core::atomic::atomic_write(&local, &bytes) {
                    Ok(()) => {
                        self.open_path(local, cx);
                        self.remote_status = loc_format(
                            self.loc.get("remote.downloaded"),
                            &[name, &bytes.len().to_string()],
                        );
                    }
                    Err(e) => {
                        self.remote_status =
                            loc_format(self.loc.get("remote.write_failed"), &[&e.to_string()]);
                    }
                }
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
        match session.store(&remote_path, text.as_bytes()) {
            Ok(()) => {
                self.remote_status = loc_format(self.loc.get("remote.uploaded"), &[&name]);
            }
            Err(e) => {
                self.remote_status =
                    loc_format(self.loc.get("remote.upload_failed"), &[&e.to_string()]);
            }
        }
        self.remote_refresh(cx);
    }

    /// Delete a remote file by name.
    pub(super) fn remote_delete(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(session) = self.remote_session.as_mut() {
            let path = npp_core::remote::join_remote_path(session.pwd(), name);
            match session.delete(&path) {
                Ok(()) => {
                    self.remote_status = loc_format(self.loc.get("remote.deleted"), &[name]);
                }
                Err(e) => {
                    self.remote_status =
                        loc_format(self.loc.get("remote.delete_failed"), &[&e.to_string()]);
                }
            }
        }
        self.remote_refresh(cx);
    }

    /// Save the quick-connect form as a connection profile.
    pub(super) fn remote_save_connection(&mut self, cx: &mut Context<Self>) {
        let host = self.remote_host_input.read(cx).value().trim().to_string();
        if host.is_empty() {
            self.remote_status = self.loc.get("remote.enter_host").to_string();
            cx.notify();
            return;
        }
        let name = self.remote_name_input.read(cx).value().trim().to_string();
        let name = if name.is_empty() { host.clone() } else { name };
        let protocol = self.remote_protocol;
        let conn = npp_core::remote::RemoteConnection {
            name,
            host,
            port: protocol.default_port(),
            username: self.remote_user_input.read(cx).value().trim().to_string(),
            password: self.remote_pass_input.read(cx).value().to_string(),
            remote_dir: "/".to_string(),
            protocol: protocol.as_str().to_string(),
        };
        let mut conns = npp_core::remote::load_connections();
        conns.retain(|c| c.name != conn.name);
        conns.push(conn.clone());
        match npp_core::remote::save_connections(&conns) {
            Ok(()) => {
                self.remote_status =
                    loc_format(self.loc.get("remote.saved_connection"), &[&conn.name]);
                self.remote_connect(&conn, cx);
            }
            Err(e) => {
                self.remote_status =
                    loc_format(self.loc.get("status.save_failed"), &[&e.to_string()]);
            }
        }
        cx.notify();
    }

    pub(super) fn render_remote_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let connections = npp_core::remote::load_connections();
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
                                    this.remote_protocol = npp_core::remote::RemoteProtocol::Ftp;
                                    cx.notify();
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
                                    this.remote_protocol = npp_core::remote::RemoteProtocol::Sftp;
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
                            .child(input_box(self.remote_pass_input.clone(), "rpass"))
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
                                    this.remote_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }
}
