//! Outline, macro, plugin, compare, column and run dialogs/actions.

use super::*;

impl NotepadApp {
    /// Outline of the focused document (cached by version + language).
    pub(super) fn current_outline(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<npp_core::OutlineEntry> {
        let Some(tab) = self.tabs.get(self.active_index()) else {
            return Vec::new();
        };
        let doc_id = tab.doc_id.clone();
        let view = tab.view.clone();
        let (version, language, text) = {
            let v = view.read(cx);
            (v.state.version(), v.state.language(), v.state.text())
        };
        if let Some((id, v, l, entries)) = &self.outline_cache
            && *id == doc_id
            && *v == version
            && *l == language
        {
            return entries.clone();
        }
        let entries = npp_core::outline(&text, language);
        self.outline_cache = Some((doc_id, version, language, entries.clone()));
        entries
    }

    pub(super) fn goto_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.record_nav(cx);
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            let target = view
                .read(cx)
                .state
                .line_char_range(line)
                .map(|(start, _)| start);
            if let Some(char_idx) = target {
                view.update(cx, |v, cx| {
                    v.state.set_cursor(char_idx, false);
                    v.reveal_cursor(cx);
                });
            }
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(super) fn on_toggle_outline(
        &mut self,
        _: &ToggleOutline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.outline_open = !self.outline_open;
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(super) fn on_open_column_editor(
        &mut self,
        _: &OpenColumnEditor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.column_open = true;
        self.menu_open = None;
        window.focus(&self.column_text_input.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn on_macro_record(
        &mut self,
        _: &MacroRecord,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.macro_toggle_recording(cx);
    }

    pub(super) fn on_macro_play(
        &mut self,
        _: &MacroPlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.macro_play(window, cx);
    }

    pub(super) fn macro_toggle_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            view.update(cx, |v, cx| v.toggle_macro_recording(cx));
            let (recording, len) = {
                let v = view.read(cx);
                (v.is_macro_recording(), v.macro_len())
            };
            self.status_message = Some(if recording {
                self.loc.get("status.macro_record_started").to_string()
            } else {
                loc_format(
                    self.loc.get("status.macro_record_stopped"),
                    &[&len.to_string()],
                )
            });
        }
        cx.notify();
    }

    pub(super) fn macro_play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            let len = view.read(cx).macro_len();
            if len == 0 {
                self.status_message = Some(self.loc.get("status.no_macro").to_string());
            } else {
                view.update(cx, |v, cx| v.play_macro(window, cx));
                self.status_message = Some(loc_format(
                    self.loc.get("status.macro_played_steps"),
                    &[&len.to_string()],
                ));
            }
        }
        cx.notify();
    }

    /// Open the "save macro" dialog.
    pub(super) fn on_open_save_macro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.macro_name_open = true;
        self.macro_name_input
            .update(cx, |input, cx| input.clear(cx));
        window.focus(&self.macro_name_input.focus_handle(cx), cx);
        cx.notify();
    }

    /// Save the current recording under the entered name.
    pub(super) fn confirm_save_macro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.macro_name_input.read(cx).value().trim().to_string();
        self.macro_name_open = false;
        if name.is_empty() {
            self.status_message = Some(self.loc.get("status.macro_name_empty").to_string());
            self.focus_active(window, cx);
            cx.notify();
            return;
        }
        let steps = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.read(cx).recorded_macro())
            .unwrap_or_default();
        if steps.is_empty() {
            self.status_message = Some(self.loc.get("status.no_macro").to_string());
        } else {
            if let Some(existing) = self.macros.iter_mut().find(|m| m.name == name) {
                existing.steps = steps;
            } else {
                self.macros.push(crate::macros::NamedMacro {
                    name: name.clone(),
                    steps,
                });
            }
            match crate::macros::save(&self.macros) {
                Ok(()) => {
                    self.status_message =
                        Some(loc_format(self.loc.get("status.macro_saved"), &[&name]))
                }
                Err(err) => {
                    self.status_message = Some(loc_format(
                        self.loc.get("status.macro_save_failed"),
                        &[&err.to_string()],
                    ))
                }
            }
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Play the saved macro at `index`.
    pub(super) fn play_named_macro(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mac) = self.macros.get(index).cloned() else {
            return;
        };
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        view.update(cx, |v, cx| v.play_steps(&mac.steps, window, cx));
        self.status_message = Some(loc_format(
            self.loc.get("status.macro_played"),
            &[&mac.name],
        ));
        cx.notify();
    }

    /// Delete the saved macro at `index`.
    pub(super) fn delete_macro(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.macros.len() {
            let name = self.macros.remove(index).name;
            let _ = crate::macros::save(&self.macros);
            self.status_message = Some(loc_format(self.loc.get("status.macro_deleted"), &[&name]));
            cx.notify();
        }
    }

    pub(super) fn run_plugin(&mut self, plugin: &str, command: &str, cx: &mut Context<Self>) {
        let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        else {
            return;
        };
        let (text, file_name, language, selection, selection_range, selection_byte_range) = {
            let v = view.read(cx);
            let sel = if v.state.has_selection() {
                Some(v.state.selected_text())
            } else {
                None
            };
            let range = if v.state.has_selection() {
                let (s, e) = v.state.selection();
                Some((s.min(e), s.max(e)))
            } else {
                None
            };
            // `PluginContext::selection_range` is in characters, while
            // `String::replace_range` needs byte offsets.
            let byte_range = range.map(|(s, e)| (v.state.char_to_byte(s), v.state.char_to_byte(e)));
            (
                v.state.text(),
                v.state.file_name().map(|s| s.to_string()),
                v.state.language().name().to_string(),
                sel,
                range,
                byte_range,
            )
        };
        let mut plugin_error: Option<String> = None;
        let new_text = {
            let pctx = npp_plugin::PluginContext {
                text: &text,
                file_name,
                language,
                selection,
                selection_range,
            };
            if self.plugins.has_plugin(plugin) {
                match self.plugins.run(plugin, command, &pctx) {
                    Ok(npp_plugin::PluginOutput::OverwriteDocument(t)) => Some(t),
                    Ok(npp_plugin::PluginOutput::ReplaceSelection(t)) => {
                        if let Some((s, e)) = selection_byte_range {
                            let mut buf = text;
                            buf.replace_range(s..e, &t);
                            Some(buf)
                        } else {
                            Some(t)
                        }
                    }
                    Ok(npp_plugin::PluginOutput::ShowInDialog(msg)) => {
                        self.status_message = Some(loc_format(
                            self.loc.get("status.plugin_output"),
                            &[plugin, &msg],
                        ));
                        plugin_error = Some(String::new());
                        None
                    }
                    Err(err) => {
                        plugin_error = Some(err);
                        None
                    }
                }
            } else {
                // Not a built-in plugin: fall back to dynamic plugins.
                self.dynamic_plugins.run(plugin, command, &text)
            }
        };
        match new_text {
            Some(new_text) => {
                view.update(cx, |v, cx| {
                    let len = v.state.char_len();
                    v.state.replace_chars(0, len, &new_text);
                    v.reveal_cursor(cx);
                });
                self.status_message = Some(loc_format(
                    self.loc.get("status.plugin_message"),
                    &[plugin, command],
                ));
            }
            None => {
                if let Some(err) = plugin_error {
                    if !err.is_empty() {
                        self.status_message = Some(loc_format(
                            self.loc.get("status.plugin_message"),
                            &[plugin, &err],
                        ));
                    }
                } else {
                    self.status_message = Some(loc_format(
                        self.loc.get("status.plugin_not_found"),
                        &[plugin],
                    ));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn on_compare(
        &mut self,
        _: &CompareFiles,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.open_compare(cx);
    }

    pub(super) fn open_compare(&mut self, cx: &mut Context<Self>) {
        if self.tabs.len() < 2 {
            self.status_message = Some(self.loc.get("status.need_two_tabs").to_string());
            self.menu_open = None;
            cx.notify();
            return;
        }
        let a_idx = self.active;
        let b_idx = if self.split_open && self.secondary != self.active {
            self.secondary
        } else {
            (self.active + 1) % self.tabs.len()
        };
        let (a_text, a_name) = {
            let v = self.tabs[a_idx].view.read(cx);
            (
                v.state.text(),
                v.state
                    .file_name()
                    .or_else(|| self.tabs[a_idx].custom_title.clone())
                    .unwrap_or_else(|| "A".to_string()),
            )
        };
        let (b_text, b_name) = {
            let v = self.tabs[b_idx].view.read(cx);
            (
                v.state.text(),
                v.state
                    .file_name()
                    .or_else(|| self.tabs[b_idx].custom_title.clone())
                    .unwrap_or_else(|| "B".to_string()),
            )
        };
        let diff = npp_core::diff_lines(&a_text, &b_text);
        let (equal, inserted, deleted) = npp_core::diff_counts(&diff);
        self.compare_result = diff;
        self.compare_title = loc_format(
            self.loc.get("dialog.compare_title"),
            &[
                self.loc.get("dialog.compare"),
                &a_name,
                &b_name,
                &inserted.to_string(),
                &deleted.to_string(),
                &equal.to_string(),
            ],
        );
        self.compare_open = true;
        self.menu_open = None;
        cx.notify();
    }

    pub(super) fn render_compare_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let items: Vec<gpui::AnyElement> = self
            .compare_result
            .iter()
            .take(2000)
            .enumerate()
            .map(|(i, line)| {
                let (bg, prefix, num) = match line.kind {
                    npp_core::DiffKind::Equal => {
                        (rgb(theme::surface()), " ", line.a_line.map(|l| l + 1))
                    }
                    npp_core::DiffKind::Insert => (
                        rgb(theme::diff_insert_bg()),
                        "+",
                        line.b_line.map(|l| l + 1),
                    ),
                    npp_core::DiffKind::Delete => (
                        rgb(theme::diff_delete_bg()),
                        "-",
                        line.a_line.map(|l| l + 1),
                    ),
                };
                div()
                    .id(("cmp", i))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .py(px(1.0))
                    .bg(bg)
                    .child(
                        div()
                            .w(px(44.0))
                            .flex_shrink_0()
                            .text_color(rgb(theme::text_muted()))
                            .child(num.map(|n| n.to_string()).unwrap_or_default()),
                    )
                    .child(div().w(px(10.0)).flex_shrink_0().child(prefix))
                    .child(div().flex_1().child(line.text.clone()))
                    .into_any_element()
            })
            .collect();
        div()
            .key_context("Compare")
            .id("compare-backdrop")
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
                this.compare_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-0")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(780.0))
                    .max_h(px(620.0))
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
                    .child(div().text_base().child(self.compare_title.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(items),
                    )
                    .child(div().flex().justify_end().child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "cmp-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.compare_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    pub(super) fn apply_column_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.column_text_input.read(cx).value().to_string();
        let number = self.column_number.then_some(self.column_start);
        let increment = self.column_increment;
        let mut changed = 0;
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            changed = view.update(cx, |view, cx| {
                let n = view.state.insert_column(&text, number, increment);
                view.reveal_cursor(cx);
                n
            });
        }
        self.status_message = Some(loc_format(
            self.loc.get("status.column_insert"),
            &[&changed.to_string()],
        ));
        self.column_open = false;
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(super) fn render_column_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let number = self.column_number;
        let start = self.column_start;
        let increment = self.column_increment;
        div()
            .key_context("ColumnEditor")
            .id("column-backdrop")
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
                this.column_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-1")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(430.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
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
                            .child(self.loc.get("dialog.column_editor").to_string()),
                    )
                    .child(settings_row(
                        self.loc.get("column.text"),
                        div()
                            .w(px(220.0))
                            .h(px(text_input::INPUT_HEIGHT))
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .rounded_md()
                            .overflow_hidden()
                            .child(self.column_text_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("column.number"),
                        toggle_switch(
                            "col-number",
                            number,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_number = !this.column_number;
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("column.start"),
                        stepper(
                            start.to_string(),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_start -= 1;
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_start += 1;
                                cx.notify();
                            }),
                            "col-start-dec",
                            "col-start-inc",
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("column.increment"),
                        stepper(
                            increment.to_string(),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_increment -= 1;
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.column_increment += 1;
                                cx.notify();
                            }),
                            "col-inc-dec",
                            "col-inc-inc",
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .pt(px(6.0))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "col-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.column_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.insert").to_string(),
                                "col-insert",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.apply_column_editor(window, cx);
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_run_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let run_title = self.loc.get("run.title").to_string();
        let run_execute = self.loc.get("run.execute").to_string();
        let cancel = self.loc.get("dialog.cancel").to_string();
        let input = self.run_command.clone();
        div()
            .key_context("RunDialog")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x00000066))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    this.run_open = false;
                    this.focus_active(window, cx);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("run-dialog")
                    .absolute()
                    .top(px(200.0))
                    .left(px(200.0))
                    .w(px(400.0))
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .rounded_md()
                    .shadow_lg()
                    .child(
                        div()
                            .px(px(16.0))
                            .py(px(12.0))
                            .child(div().mb(px(8.0)).child(run_title))
                            .child(div().mb(px(8.0)).child(input))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(dialog_button(
                                        run_execute,
                                        "run-execute",
                                        cx.listener(|this, _: &ClickEvent, window, cx| {
                                            let cmd = this.run_command.read(cx).value().to_string();
                                            if !cmd.is_empty() {
                                                #[cfg(target_os = "windows")]
                                                let spawned = {
                                                    use std::os::windows::process::CommandExt;
                                                    let mut command =
                                                        std::process::Command::new("cmd");
                                                    command.raw_arg(format!("/C {cmd}"));
                                                    command.creation_flags(0x0800_0000);
                                                    command.spawn()
                                                };
                                                #[cfg(not(target_os = "windows"))]
                                                let spawned = std::process::Command::new("sh")
                                                    .arg("-c")
                                                    .arg(&cmd)
                                                    .spawn();
                                                match spawned {
                                                    Ok(_) => {
                                                        this.run_open = false;
                                                        this.focus_active(window, cx);
                                                    }
                                                    Err(err) => {
                                                        npp_core::logging::error(
                                                            "run",
                                                            format!("failed to run command: {err}"),
                                                        );
                                                        this.status_message = Some(loc_format(
                                                            this.loc.get("status.run_failed"),
                                                            &[&err.to_string()],
                                                        ));
                                                    }
                                                }
                                                cx.notify();
                                            }
                                        }),
                                    ))
                                    .child(dialog_button(
                                        cancel,
                                        "run-cancel",
                                        cx.listener(|this, _: &ClickEvent, window, cx| {
                                            this.run_open = false;
                                            this.focus_active(window, cx);
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .on_mouse_down(MouseButton::Left, |_ev, _window, _cx| {}),
            )
    }
}
