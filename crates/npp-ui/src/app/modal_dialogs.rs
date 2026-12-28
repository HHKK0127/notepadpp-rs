//! Print preview, About and confirmation dialogs.

use super::*;

impl NotepadApp {
    pub(super) fn render_print_preview(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let lines: Vec<gpui::AnyElement> = self
            .print_preview_text
            .lines()
            .map(|line| div().child(line.to_string()).into_any_element())
            .collect();
        div()
            .key_context("PrintPreview")
            .id("print-preview-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.print_preview_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-1")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(640.0))
                    .max_h(px(560.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_color(rgb(theme::text()))
                    .text_size(px(11.0))
                    .child(self.loc.get("dialog.print_preview").to_string())
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(lines),
                    )
                    .child(div().flex().justify_end().child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "print-preview-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.print_preview_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    pub(super) fn render_about_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let version = env!("CARGO_PKG_VERSION");
        let lines = [
            format!("notepadpp-rs {version}"),
            self.loc.get("about.port").to_string(),
            String::new(),
            self.loc.get("about.license").to_string(),
            self.loc.get("about.upstream").to_string(),
        ];
        div()
            .key_context("AboutPanel")
            .id("about-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.about_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-0")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(460.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .children(lines.into_iter().map(|line| div().child(line)))
                    .child(div().flex().justify_end().pt(px(6.0)).child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "about-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.about_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    pub(super) fn render_confirm_dialog(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = self.display_tab_name(index, cx);
        let dirty_count = self
            .tabs
            .iter()
            .filter(|tab| tab.view.read(cx).state.is_dirty())
            .count();
        let multiple = dirty_count > 1 || self.pending_close_queue.len() > 1;
        let mut buttons = div().flex().justify_end().gap(px(8.0));
        if multiple {
            buttons = buttons
                .child(dialog_button(
                    self.loc.get("button.save_all").to_string(),
                    "dlg-save-all",
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.save_all_pending(window, cx)
                    }),
                ))
                .child(dialog_button(
                    self.loc.get("button.dont_save_all").to_string(),
                    "dlg-discard-all",
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.discard_all_pending(window, cx)
                    }),
                ));
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .child(
                div()
                    .w(px(520.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(loc_format(
                        self.loc.get("confirm.save_changes_named"),
                        &[&name],
                    ))
                    .child(
                        buttons
                            .child(dialog_button(
                                self.loc.get("button.save").to_string(),
                                "dlg-save",
                                cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.confirm_save_and_close(index, window, cx)
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.dont_save").to_string(),
                                "dlg-discard",
                                cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.pending_close = None;
                                    this.close_tab(index, window, cx);
                                    if !this.pending_quit && !this.pending_close_queue.is_empty() {
                                        this.pending_close_queue.remove(0);
                                        this.continue_close_tabs(window, cx);
                                        return;
                                    }
                                    if this.pending_quit {
                                        let still_dirty = this
                                            .tabs
                                            .iter()
                                            .any(|tab| tab.view.read(cx).state.is_dirty());
                                        if !still_dirty {
                                            this.pending_quit = false;
                                            if let Some(ws_path) = this.pending_workspace.take() {
                                                this.do_load_workspace(ws_path, cx);
                                            } else if this.save_session_or_status(cx) {
                                                cx.quit();
                                            }
                                        } else {
                                            this.pending_close = this
                                                .tabs
                                                .iter()
                                                .position(|tab| tab.view.read(cx).state.is_dirty());
                                            cx.notify();
                                        }
                                    }
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "dlg-cancel",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.pending_close = None;
                                    this.pending_quit = false;
                                    this.pending_workspace = None;
                                    this.pending_close_queue.clear();
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_reload_confirm(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = self.display_tab_name(index, cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .child(
                div()
                    .w(px(440.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(loc_format(self.loc.get("confirm.reload_message"), &[&name]))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "reload-cancel",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.pending_reload = None;
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.reload").to_string(),
                                "reload-ok",
                                cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.pending_reload = None;
                                    this.reload_tab_from_disk(index, cx);
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_rename_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .key_context("RenameDialog")
            .id("rename-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.cancel_rename(window, cx);
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-rename")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(400.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(self.loc.get("tabmenu.rename").to_string())
                    .child(
                        div()
                            .h(px(text_input::INPUT_HEIGHT))
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .rounded_md()
                            .overflow_hidden()
                            .child(self.rename_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "rename-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.cancel_rename(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("tabmenu.rename").to_string(),
                                "rename-ok",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.confirm_rename(window, cx);
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_huge_file_confirm(
        &mut self,
        path: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let message = loc_format(self.loc.get("confirm.huge_file_message"), &[&name]);
        div()
            .id("huge-file-backdrop")
            .key_context("HugeFileConfirm")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .child(
                div()
                    .w(px(480.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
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
                            .child(self.loc.get("confirm.huge_file_title").to_string()),
                    )
                    .child(message)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "huge-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.pending_huge_file = None;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.open").to_string(),
                                "huge-open",
                                cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    if let Some(path) = this.pending_huge_file.take() {
                                        this.skip_huge_file_warning = true;
                                        this.open_path(path, cx);
                                        this.skip_huge_file_warning = false;
                                    }
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_delete_confirm(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = self.display_tab_name(index, cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .child(
                div()
                    .w(px(460.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(loc_format(self.loc.get("confirm.delete_message"), &[&name]))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "delete-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.cancel_trash_tab(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.move_to_trash").to_string(),
                                "delete-ok",
                                cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.confirm_trash_tab(index, window, cx);
                                }),
                            )),
                    ),
            )
    }
}
