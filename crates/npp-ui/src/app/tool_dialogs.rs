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

    /// Clear the UDL editor form and leave edit mode.
    pub(super) fn clear_udl_form(&mut self, cx: &mut Context<Self>) {
        self.udl_editing_old_name = None;
        self.udl_name_input.update(cx, |i, cx| i.set_value("", cx));
        self.udl_ext_input.update(cx, |i, cx| i.set_value("", cx));
        self.udl_keywords_input
            .update(cx, |i, cx| i.set_value("", cx));
        self.udl_comment_line_input
            .update(cx, |i, cx| i.set_value("", cx));
        self.udl_comment_start_input
            .update(cx, |i, cx| i.set_value("", cx));
        self.udl_comment_end_input
            .update(cx, |i, cx| i.set_value("", cx));
        for input in [
            &self.udl_keywords2_input,
            &self.udl_keywords3_input,
            &self.udl_keywords4_input,
            &self.udl_keywords5_input,
            &self.udl_keywords6_input,
            &self.udl_keywords7_input,
            &self.udl_keywords8_input,
            &self.udl_operators1_input,
            &self.udl_operators2_input,
            &self.udl_number_prefix1_input,
            &self.udl_number_prefix2_input,
            &self.udl_number_extras1_input,
            &self.udl_number_extras2_input,
            &self.udl_number_suffix1_input,
            &self.udl_number_suffix2_input,
            &self.udl_number_range_input,
            &self.udl_decimal_separator_input,
            &self.udl_delimiters_input,
            &self.udl_keyword_prefix_input,
        ] {
            input.update(cx, |i, cx| i.set_value("", cx));
        }
        self.udl_case_ignored = true;
    }

    /// Fill the UDL editor form from an installed definition.
    fn select_udl_def(&mut self, def: &npp_core::udl::UdlDef, cx: &mut Context<Self>) {
        self.udl_editing_old_name = Some(def.name.clone());
        self.udl_name_input
            .update(cx, |i, cx| i.set_value(def.name.clone(), cx));
        self.udl_ext_input
            .update(cx, |i, cx| i.set_value(def.extensions.join(" "), cx));
        self.udl_keywords_input.update(cx, |i, cx| {
            i.set_value(def.keyword_class("Keywords1").unwrap_or_default(), cx)
        });
        self.udl_comment_line_input.update(cx, |i, cx| {
            i.set_value(def.comment_line().unwrap_or_default(), cx)
        });
        self.udl_comment_start_input.update(cx, |i, cx| {
            i.set_value(def.comment_start().unwrap_or_default(), cx)
        });
        self.udl_comment_end_input.update(cx, |i, cx| {
            i.set_value(def.comment_end().unwrap_or_default(), cx)
        });
        let vocab = npp_core::udl::UdlVocabularyForm::from_def(def);
        self.udl_keywords2_input
            .update(cx, |i, cx| i.set_value(vocab.keywords2, cx));
        self.udl_keywords3_input
            .update(cx, |i, cx| i.set_value(vocab.keywords3, cx));
        self.udl_keywords4_input
            .update(cx, |i, cx| i.set_value(vocab.keywords4, cx));
        self.udl_keywords5_input
            .update(cx, |i, cx| i.set_value(vocab.keywords5, cx));
        self.udl_keywords6_input
            .update(cx, |i, cx| i.set_value(vocab.keywords6, cx));
        self.udl_keywords7_input
            .update(cx, |i, cx| i.set_value(vocab.keywords7, cx));
        self.udl_keywords8_input
            .update(cx, |i, cx| i.set_value(vocab.keywords8, cx));
        self.udl_operators1_input
            .update(cx, |i, cx| i.set_value(vocab.operators1, cx));
        self.udl_operators2_input
            .update(cx, |i, cx| i.set_value(vocab.operators2, cx));
        self.udl_number_prefix1_input
            .update(cx, |i, cx| i.set_value(vocab.number_prefix1, cx));
        self.udl_number_prefix2_input
            .update(cx, |i, cx| i.set_value(vocab.number_prefix2, cx));
        self.udl_number_extras1_input
            .update(cx, |i, cx| i.set_value(vocab.number_extras1, cx));
        self.udl_number_extras2_input
            .update(cx, |i, cx| i.set_value(vocab.number_extras2, cx));
        self.udl_number_suffix1_input
            .update(cx, |i, cx| i.set_value(vocab.number_suffix1, cx));
        self.udl_number_suffix2_input
            .update(cx, |i, cx| i.set_value(vocab.number_suffix2, cx));
        self.udl_number_range_input
            .update(cx, |i, cx| i.set_value(vocab.number_range, cx));
        self.udl_decimal_separator_input
            .update(cx, |i, cx| i.set_value(vocab.decimal_separator, cx));
        self.udl_delimiters_input
            .update(cx, |i, cx| i.set_value(vocab.delimiters, cx));
        self.udl_keyword_prefix_input
            .update(cx, |i, cx| i.set_value(vocab.keyword_prefix, cx));
        self.udl_case_ignored = def.case_ignored;
        self.udl_status.clear();
        cx.notify();
    }

    /// Save the UDL currently described by the dialog form (update selected
    /// UDL or create a new one).
    pub(super) fn save_udl_from_form(&mut self, cx: &mut Context<Self>) {
        let name = self.udl_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.udl_status = self.loc.get("udl.need_name").to_string();
            cx.notify();
            return;
        }
        let ext_raw = self.udl_ext_input.read(cx).value().to_string();
        let extensions = npp_core::udl::parse_extensions(&ext_raw);
        if extensions.is_empty() {
            self.udl_status = self.loc.get("udl.need_extension").to_string();
            cx.notify();
            return;
        }
        let non_empty = |value: String| {
            let trimmed = value.trim().to_string();
            (!trimmed.is_empty()).then_some(trimmed)
        };
        let keywords = self.udl_keywords_input.read(cx).value().to_string();
        let comment_line = non_empty(self.udl_comment_line_input.read(cx).value().to_string());
        let comment_start = non_empty(self.udl_comment_start_input.read(cx).value().to_string());
        let comment_end = non_empty(self.udl_comment_end_input.read(cx).value().to_string());
        let vocabulary = npp_core::udl::UdlVocabularyForm {
            keywords2: self.udl_keywords2_input.read(cx).value().to_string(),
            keywords3: self.udl_keywords3_input.read(cx).value().to_string(),
            keywords4: self.udl_keywords4_input.read(cx).value().to_string(),
            keywords5: self.udl_keywords5_input.read(cx).value().to_string(),
            keywords6: self.udl_keywords6_input.read(cx).value().to_string(),
            keywords7: self.udl_keywords7_input.read(cx).value().to_string(),
            keywords8: self.udl_keywords8_input.read(cx).value().to_string(),
            operators1: self.udl_operators1_input.read(cx).value().to_string(),
            operators2: self.udl_operators2_input.read(cx).value().to_string(),
            number_prefix1: self.udl_number_prefix1_input.read(cx).value().to_string(),
            number_prefix2: self.udl_number_prefix2_input.read(cx).value().to_string(),
            number_extras1: self.udl_number_extras1_input.read(cx).value().to_string(),
            number_extras2: self.udl_number_extras2_input.read(cx).value().to_string(),
            number_suffix1: self.udl_number_suffix1_input.read(cx).value().to_string(),
            number_suffix2: self.udl_number_suffix2_input.read(cx).value().to_string(),
            number_range: self.udl_number_range_input.read(cx).value().to_string(),
            delimiters: self.udl_delimiters_input.read(cx).value().to_string(),
            decimal_separator: self
                .udl_decimal_separator_input
                .read(cx)
                .value()
                .to_string(),
            keyword_prefix: self.udl_keyword_prefix_input.read(cx).value().to_string(),
        };
        let old_name = self.udl_editing_old_name.clone();
        let mut def = old_name
            .as_deref()
            .and_then(|old| self.udl_table.all().iter().find(|d| d.name == old))
            .cloned()
            .unwrap_or_else(|| npp_core::udl::UdlDef {
                case_ignored: true,
                ..Default::default()
            });
        def.name = name;
        def.extensions = extensions;
        if def.comment_line() != comment_line {
            def.set_comment_line(comment_line);
        }
        if def.comment_start() != comment_start {
            def.set_comment_start(comment_start);
        }
        if def.comment_end() != comment_end {
            def.set_comment_end(comment_end);
        }
        def.case_ignored = self.udl_case_ignored;
        if def.keyword_class("Keywords1").as_deref() != Some(keywords.trim()) {
            def.set_keyword_class("Keywords1", &keywords);
        }
        if let Err(e) = vocabulary.apply_to(&mut def) {
            self.udl_status = loc_format(self.loc.get("udl.invalid_field"), &[&e.to_string()]);
            cx.notify();
            return;
        }
        let result = match &old_name {
            Some(old) => npp_core::udl::UdlTable::update_udl(old, &def),
            None => npp_core::udl::UdlTable::create_udl(&def),
        };
        match result {
            Ok(path) => {
                self.udl_status =
                    loc_format(self.loc.get("status.saved"), &[&path.display().to_string()]);
                self.reload_udl_table(cx);
                self.clear_udl_form(cx);
            }
            Err(e) => {
                self.udl_status = loc_format(self.loc.get("status.save_failed"), &[&e.to_string()]);
            }
        }
        cx.notify();
    }

    /// Show the import file picker and import the chosen UDL XML.
    fn start_udl_import(&mut self, cx: &mut Context<Self>) {
        let filter = self.loc.get("udl.dialog_filter").to_string();
        let dialog = rfd::FileDialog::new().add_filter(filter, &["xml"]);
        let task = super::file_dialogs::pick_file(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.import_udl_from_path(&path, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn import_udl_from_path(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        match npp_core::udl::UdlTable::import_udl_file(path) {
            Ok(imported) => {
                let names = imported
                    .iter()
                    .map(|u| u.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                self.udl_status = loc_format(self.loc.get("udl.imported"), &[&names]);
                self.reload_udl_table(cx);
            }
            Err(e) => {
                self.udl_status = loc_format(self.loc.get("udl.import_failed"), &[&e.to_string()]);
            }
        }
    }

    /// Export the selected UDL to a user-chosen XML file.
    fn start_udl_export(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.udl_editing_old_name.clone() else {
            self.udl_status = self.loc.get("udl.need_select").to_string();
            cx.notify();
            return;
        };
        let Some(def) = self
            .udl_table
            .all()
            .iter()
            .find(|d| d.name == selected)
            .cloned()
        else {
            self.udl_status = self.loc.get("udl.need_select").to_string();
            cx.notify();
            return;
        };
        let filter = self.loc.get("udl.dialog_filter").to_string();
        let default_name = npp_core::udl::UdlTable::export_file_name(&def.name);
        let dialog = rfd::FileDialog::new()
            .add_filter(filter, &["xml"])
            .set_file_name(&default_name);
        let task = super::file_dialogs::save_file(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let dest = if path.extension().is_none() {
                path.with_extension("xml")
            } else {
                path
            };
            let _ = this.update(cx, |this, cx| {
                match npp_core::udl::UdlTable::export_udl(&def, &dest) {
                    Ok(()) => {
                        this.udl_status = loc_format(
                            this.loc.get("udl.exported"),
                            &[&dest.display().to_string()],
                        );
                    }
                    Err(e) => {
                        this.udl_status =
                            loc_format(this.loc.get("udl.export_failed"), &[&e.to_string()]);
                    }
                }
                cx.notify();
            });
        })
        .detach();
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
        let selected_name = self.udl_editing_old_name.clone();
        let udls: Vec<npp_core::udl::UdlDef> = self.udl_table.all().to_vec();
        let rows: Vec<gpui::AnyElement> = udls
            .iter()
            .enumerate()
            .map(|(i, def)| {
                let name_del = def.name.clone();
                let def_select = def.clone();
                let label = if def.extensions.is_empty() {
                    def.name.clone()
                } else {
                    format!("{}  ({})", def.name, def.extensions.join(" "))
                };
                let row = div()
                    .id(("udl-row", i))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                        this.select_udl_def(&def_select, cx);
                    }))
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
                                cx.stop_propagation();
                                match npp_core::udl::UdlTable::delete_udl(&name_del) {
                                    Ok(0) => {
                                        this.udl_status =
                                            loc_format(this.loc.get("udl.no_source"), &[&name_del]);
                                    }
                                    Ok(_) => {
                                        this.udl_status =
                                            loc_format(this.loc.get("udl.deleted"), &[&name_del]);
                                        if this.udl_editing_old_name.as_deref()
                                            == Some(name_del.as_str())
                                        {
                                            this.clear_udl_form(cx);
                                        }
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
                    );
                let row = if selected_name.as_deref() == Some(def.name.as_str()) {
                    row.bg(rgb(theme::hover_bg()))
                } else {
                    row
                };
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
        let field_row = |label: String, input: gpui::Entity<TextInput>, id: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(div().w(px(140.0)).child(label))
                .child(
                    div()
                        .id(id)
                        .flex_1()
                        .h(px(text_input::INPUT_HEIGHT))
                        .border_1()
                        .border_color(rgb(theme::chrome_border()))
                        .rounded_md()
                        .overflow_hidden()
                        .child(input),
                )
        };
        let form_header = match &self.udl_editing_old_name {
            Some(old) => loc_format(self.loc.get("udl.editing"), &[old]),
            None => self.loc.get("udl.new").to_string(),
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
                    .w(px(640.0))
                    .max_h(px(720.0))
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
                            .max_h(px(130.0))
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
                            .child(form_header),
                    )
                    .child(
                        div()
                            .id("udl-form")
                            .max_h(px(340.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(110.0))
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
                                            .w(px(110.0))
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
                                            .w(px(110.0))
                                            .child(self.loc.get("udl.keywords").to_string()),
                                    )
                                    .child(input_box(self.udl_keywords_input.clone(), "udl-kw")),
                            )
                            .child(field_row(
                                self.loc.get("udl.keywords2").to_string(),
                                self.udl_keywords2_input.clone(),
                                "udl-kw2",
                            ))
                            .child(field_row(
                                self.loc.get("udl.keywords3").to_string(),
                                self.udl_keywords3_input.clone(),
                                "udl-kw3",
                            ))
                            .child(field_row(
                                self.loc.get("udl.keywords4").to_string(),
                                self.udl_keywords4_input.clone(),
                                "udl-kw4",
                            ))
                            .child(field_row(
                                self.loc.get("udl.keywords5").to_string(),
                                self.udl_keywords5_input.clone(),
                                "udl-kw5",
                            ))
                            .child(field_row(
                                self.loc.get("udl.keywords6").to_string(),
                                self.udl_keywords6_input.clone(),
                                "udl-kw6",
                            ))
                            .child(field_row(
                                self.loc.get("udl.keywords7").to_string(),
                                self.udl_keywords7_input.clone(),
                                "udl-kw7",
                            ))
                            .child(field_row(
                                self.loc.get("udl.keywords8").to_string(),
                                self.udl_keywords8_input.clone(),
                                "udl-kw8",
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child(self.loc.get("udl.help_keywords").to_string()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(110.0))
                                            .child(self.loc.get("udl.comment_line").to_string()),
                                    )
                                    .child(input_box(
                                        self.udl_comment_line_input.clone(),
                                        "udl-comment-line",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(110.0))
                                            .child(self.loc.get("udl.comment_start").to_string()),
                                    )
                                    .child(input_box(
                                        self.udl_comment_start_input.clone(),
                                        "udl-comment-start",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(110.0))
                                            .child(self.loc.get("udl.comment_end").to_string()),
                                    )
                                    .child(input_box(
                                        self.udl_comment_end_input.clone(),
                                        "udl-comment-end",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(110.0))
                                            .child(self.loc.get("udl.case_ignored").to_string()),
                                    )
                                    .child(toggle_switch(
                                        "udl-case-ignored",
                                        self.udl_case_ignored,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.udl_case_ignored = !this.udl_case_ignored;
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child(self.loc.get("udl.help_operators_numbers").to_string()),
                            )
                            .child(field_row(
                                self.loc.get("udl.operators1").to_string(),
                                self.udl_operators1_input.clone(),
                                "udl-ops1",
                            ))
                            .child(field_row(
                                self.loc.get("udl.operators2").to_string(),
                                self.udl_operators2_input.clone(),
                                "udl-ops2",
                            ))
                            .child(field_row(
                                self.loc.get("udl.number_prefix1").to_string(),
                                self.udl_number_prefix1_input.clone(),
                                "udl-num-prefix1",
                            ))
                            .child(field_row(
                                self.loc.get("udl.number_prefix2").to_string(),
                                self.udl_number_prefix2_input.clone(),
                                "udl-num-prefix2",
                            ))
                            .child(field_row(
                                self.loc.get("udl.number_extras1").to_string(),
                                self.udl_number_extras1_input.clone(),
                                "udl-num-extras1",
                            ))
                            .child(field_row(
                                self.loc.get("udl.number_extras2").to_string(),
                                self.udl_number_extras2_input.clone(),
                                "udl-num-extras2",
                            ))
                            .child(field_row(
                                self.loc.get("udl.number_suffix1").to_string(),
                                self.udl_number_suffix1_input.clone(),
                                "udl-num-suffix1",
                            ))
                            .child(field_row(
                                self.loc.get("udl.number_suffix2").to_string(),
                                self.udl_number_suffix2_input.clone(),
                                "udl-num-suffix2",
                            ))
                            .child(field_row(
                                self.loc.get("udl.number_range").to_string(),
                                self.udl_number_range_input.clone(),
                                "udl-num-range",
                            ))
                            .child(field_row(
                                self.loc.get("udl.decimal_separator").to_string(),
                                self.udl_decimal_separator_input.clone(),
                                "udl-decimal-separator",
                            ))
                            .child(field_row(
                                self.loc.get("udl.delimiters").to_string(),
                                self.udl_delimiters_input.clone(),
                                "udl-delimiters",
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child(self.loc.get("udl.help_delimiters").to_string()),
                            )
                            .child(field_row(
                                self.loc.get("udl.keyword_prefix").to_string(),
                                self.udl_keyword_prefix_input.clone(),
                                "udl-keyword-prefix",
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child(self.loc.get("udl.help_prefix").to_string()),
                            ),
                    )
                    .children((!self.udl_status.is_empty()).then(|| {
                        crate::components::Banner::new()
                            .severity(crate::components::Severity::from_message(&self.udl_status))
                            .child(self.udl_status.clone())
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .child(dialog_button(
                                        self.loc.get("udl.new_button").to_string(),
                                        "udl-new",
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.clear_udl_form(cx);
                                            this.udl_status.clear();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(dialog_button(
                                        self.loc.get("udl.import").to_string(),
                                        "udl-import",
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.start_udl_import(cx);
                                        }),
                                    ))
                                    .child(dialog_button(
                                        self.loc.get("udl.export").to_string(),
                                        "udl-export",
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.start_udl_export(cx);
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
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
