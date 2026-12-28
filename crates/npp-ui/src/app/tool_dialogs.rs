//! UDL manager, document statistics and UI language dialogs.

use super::*;

impl NotepadApp {
    /// Reload the UDL table from disk and re-apply it to every tab.
    pub(super) fn reload_udl_table(&mut self, cx: &mut Context<Self>) {
        self.udl_table = npp_core::udl::UdlTable::load();
        let views: Vec<gpui::Entity<EditorView>> =
            self.tabs.iter().map(|t| t.view.clone()).collect();
        for view in views {
            let udl = self.udl_for_view(&view, cx);
            view.update(cx, |v, cx| v.set_udl(udl, cx));
        }
    }

    /// Save the UDL currently described by the dialog form.
    pub(super) fn save_udl_from_form(&mut self, cx: &mut Context<Self>) {
        let name = self.udl_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.udl_status = self.loc.get("udl.need_name").to_string();
            cx.notify();
            return;
        }
        let ext_raw = self.udl_ext_input.read(cx).value().to_string();
        let extensions: Vec<String> = ext_raw
            .split_whitespace()
            .map(|s| s.trim_start_matches('.').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let keywords = self.udl_keywords_input.read(cx).value().to_string();
        let mut def = npp_core::udl::UdlDef {
            name,
            extensions,
            keywords: Vec::new(),
            comment_line: None,
            comment_start: None,
            comment_end: None,
            styles: Vec::new(),
            case_ignored: true,
        };
        if !keywords.trim().is_empty() {
            def.keywords
                .push(("Keywords1".to_string(), keywords.trim().to_string()));
        }
        match npp_core::udl::UdlTable::save_udl(&def) {
            Ok(path) => {
                self.udl_status =
                    loc_format(self.loc.get("status.saved"), &[&path.display().to_string()]);
                self.reload_udl_table(cx);
                // Clear the form.
                self.udl_name_input.update(cx, |i, cx| i.set_value("", cx));
                self.udl_ext_input.update(cx, |i, cx| i.set_value("", cx));
                self.udl_keywords_input
                    .update(cx, |i, cx| i.set_value("", cx));
            }
            Err(e) => {
                self.udl_status = loc_format(self.loc.get("status.save_failed"), &[&e.to_string()]);
            }
        }
        cx.notify();
    }

    pub(super) fn render_stats_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let stats = self
            .tabs
            .get(self.active_index())
            .map(|tab| {
                let v = tab.view.read(cx);
                let state = &v.state;
                let (sel_start, sel_end) = state.selection();
                [
                    ("stats.lines", state.line_count()),
                    ("stats.words", state.word_count()),
                    ("stats.chars", state.char_len()),
                    ("stats.paragraphs", state.paragraph_count()),
                    ("stats.selection", sel_end.saturating_sub(sel_start)),
                ]
            })
            .unwrap_or([("stats.lines", 0); 5]);
        let rows: Vec<gpui::AnyElement> = stats
            .iter()
            .map(|(key, value)| {
                div()
                    .flex()
                    .justify_between()
                    .gap(px(24.0))
                    .px(px(4.0))
                    .child(self.loc.get(key).to_string())
                    .child(
                        div()
                            .text_color(rgb(theme::text_muted()))
                            .child(format!("{value}")),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .id("stats-backdrop")
            .key_context("DocStatistics")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.stats_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-5")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(320.0))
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
                            .child(self.loc.get("dialog.doc_statistics").to_string()),
                    )
                    .children(rows)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "stats-close",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.stats_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_udl_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let udls: Vec<(String, String)> = self
            .udl_table
            .all()
            .iter()
            .map(|d| (d.name.clone(), d.extensions.join(" ")))
            .collect();
        let rows: Vec<gpui::AnyElement> = udls
            .iter()
            .enumerate()
            .map(|(i, (name, ext))| {
                let name_del = name.clone();
                let label = if ext.is_empty() {
                    name.clone()
                } else {
                    format!("{name}  ({ext})")
                };
                div()
                    .id(("udl-row", i))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .child(div().flex_1().min_w_0().child(label))
                    .child(
                        div()
                            .id(("udl-del", i))
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::danger_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                match npp_core::udl::UdlTable::delete_udl(&name_del) {
                                    Ok(0) => {
                                        this.udl_status =
                                            loc_format(this.loc.get("udl.no_source"), &[&name_del]);
                                    }
                                    Ok(_) => {
                                        this.udl_status =
                                            loc_format(this.loc.get("udl.deleted"), &[&name_del]);
                                        this.reload_udl_table(cx);
                                    }
                                    Err(e) => {
                                        this.udl_status = loc_format(
                                            this.loc.get("udl.delete_failed"),
                                            &[&e.to_string()],
                                        )
                                    }
                                }
                                cx.notify();
                            }))
                            .child(self.loc.get("button.delete").to_string()),
                    )
                    .into_any_element()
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
            .key_context("UdlManager")
            .id("udl-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.udl_manager_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-4")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(480.0))
                    .max_h(px(560.0))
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
                            .child(self.loc.get("dialog.define_language").to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_muted()))
                            .child(self.loc.get("udl.installed").to_string()),
                    )
                    .child(
                        div()
                            .id("udl-list")
                            .max_h(px(160.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .children(rows),
                    )
                    .child(
                        crate::components::Divider::horizontal()
                            .color(crate::components::DividerColor::Border),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_muted()))
                            .child(self.loc.get("udl.new").to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(70.0))
                                    .child(self.loc.get("udl.name").to_string()),
                            )
                            .child(input_box(self.udl_name_input.clone(), "udl-name")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(70.0))
                                    .child(self.loc.get("udl.extensions").to_string()),
                            )
                            .child(input_box(self.udl_ext_input.clone(), "udl-ext")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(70.0))
                                    .child(self.loc.get("udl.keywords").to_string()),
                            )
                            .child(input_box(self.udl_keywords_input.clone(), "udl-kw")),
                    )
                    .children((!self.udl_status.is_empty()).then(|| {
                        crate::components::Banner::new()
                            .severity(crate::components::Severity::from_message(&self.udl_status))
                            .child(self.udl_status.clone())
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.save").to_string(),
                                "udl-save",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.save_udl_from_form(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "udl-close",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.udl_manager_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_ui_lang_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let langs = npp_core::available_languages();
        let current = self.config.lang.clone();
        let rows: Vec<gpui::AnyElement> = langs
            .iter()
            .enumerate()
            .map(|(i, (name, _path))| {
                let label = if name.is_empty() {
                    "English".to_string()
                } else if name == "ja" {
                    "日本語 (ja)".to_string()
                } else {
                    name.clone()
                };
                let selected = *name == current;
                let name = name.clone();
                let row = div()
                    .id(("uilang", i))
                    .w_full()
                    .px(px(8.0))
                    .py(px(3.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.set_ui_language(&name, window, cx);
                    }))
                    .child(label);
                let row = if selected {
                    row.bg(rgb(theme::hover_bg()))
                } else {
                    row
                };
                row.into_any_element()
            })
            .collect();
        div()
            .key_context("UiLangPanel")
            .id("ui-lang-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.ui_lang_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-3")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(360.0))
                    .max_h(px(420.0))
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
                    .child(self.loc.get("dialog.ui_language").to_string())
                    .children(rows)
                    .child(div().flex().justify_end().child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "uilang-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.ui_lang_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }

    /// Switch the UI language and persist the choice.
    pub(super) fn set_ui_language(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.lang = name.to_string();
        let _ = self.config.save();
        npp_core::logging::info("ui", format!("UI language set to {:?}", name));
        self.loc = npp_core::Localization::load_named(name);
        self.refresh_localized_placeholders(cx);
        let loc = self.loc.clone();
        for tab in &self.tabs {
            let view = tab.view.clone();
            let loc = loc.clone();
            view.update(cx, |v, cx| v.set_localization(loc, cx));
        }
        self.ui_lang_open = false;
        let label = match name {
            "" => "English",
            "ja" => "日本語 (ja)",
            other => other,
        };
        self.status_message = Some(loc_format(self.loc.get("status.ui_language"), &[label]));
        self.focus_active(window, cx);
        cx.notify();
    }
}
