//! Settings, theme and EOL/encoding/language actions.

use super::*;

impl NotepadApp {
    // ---- settings dialog -------------------------------------------------

    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_draft = self.config.clone();
        self.settings_indent_language = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.read(cx).state.language().name().to_string())
            .unwrap_or_else(|| self.settings_draft.default_language.clone());
        self.settings_excluded_language = self.settings_draft.default_language.clone();
        let font = self.settings_draft.font_name.clone();
        self.settings_font_input
            .update(cx, |input, cx| input.set_value(font, cx));
        let dir = self.settings_draft.default_dir.clone();
        self.settings_dir_input
            .update(cx, |input, cx| input.set_value(dir, cx));
        let backup_dir = self.settings_draft.backup_dir.clone();
        self.settings_backup_dir_input
            .update(cx, |input, cx| input.set_value(backup_dir, cx));
        let delim = self.settings_draft.delimiter_word_chars_added.clone();
        self.settings_delimiter_chars_input
            .update(cx, |input, cx| input.set_value(delim, cx));
        let schemes = self.settings_draft.uri_customized_schemes.clone();
        self.settings_uri_schemes_input
            .update(cx, |input, cx| input.set_value(schemes, cx));
        let cloud = self.settings_draft.cloud_path.clone();
        self.settings_cloud_path_input
            .update(cx, |input, cx| input.set_value(cloud, cx));
        let search = self.settings_draft.search_engine_custom.clone();
        self.settings_search_custom_input
            .update(cx, |input, cx| input.set_value(search, cx));
        self.settings_picker = SettingsPicker::None;
        self.settings_category = SettingsCategory::General;
        self.settings_open = true;
        self.status_menu = None;
        cx.notify();
    }

    pub(super) fn cancel_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.settings_picker = SettingsPicker::None;
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(super) fn reset_settings(&mut self, cx: &mut Context<Self>) {
        // Reset only fields editable in the dialog; keep session/history/
        // UI language/keybindings that the dialog does not expose.
        let draft = Config {
            lang: self.config.lang.clone(),
            recent_files: self.config.recent_files.clone(),
            recent_workspaces: self.config.recent_workspaces.clone(),
            project_panel_workspaces: self.config.project_panel_workspaces.clone(),
            fif_project_panels: self.config.fif_project_panels,
            keybindings: self.config.keybindings.clone(),
            find_history: self.config.find_history.clone(),
            replace_history: self.config.replace_history.clone(),
            last_used_dir: self.config.last_used_dir.clone(),
            show_markdown_preview: self.config.show_markdown_preview,
            style_theme: self.config.style_theme.clone(),
            ..Config::default()
        };
        self.settings_draft = draft;
        let font = self.settings_draft.font_name.clone();
        self.settings_font_input
            .update(cx, |input, cx| input.set_value(font, cx));
        self.settings_dir_input
            .update(cx, |input, cx| input.set_value(String::new(), cx));
        for (input, value) in [
            (&self.settings_backup_dir_input, String::new()),
            (&self.settings_delimiter_chars_input, String::new()),
            (
                &self.settings_uri_schemes_input,
                npp_core::config::Config::default().uri_customized_schemes,
            ),
            (&self.settings_cloud_path_input, String::new()),
            (&self.settings_search_custom_input, String::new()),
        ] {
            input.update(cx, |input, cx| input.set_value(value, cx));
        }
        cx.notify();
    }

    pub(super) fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_draft.font_name = self.settings_font_input.read(cx).value().to_string();
        self.settings_draft.default_dir = self.settings_dir_input.read(cx).value().to_string();
        self.settings_draft.backup_dir =
            self.settings_backup_dir_input.read(cx).value().to_string();
        self.settings_draft.delimiter_word_chars_added = self
            .settings_delimiter_chars_input
            .read(cx)
            .value()
            .to_string();
        self.settings_draft.uri_customized_schemes =
            self.settings_uri_schemes_input.read(cx).value().to_string();
        self.settings_draft.cloud_path =
            self.settings_cloud_path_input.read(cx).value().to_string();
        self.settings_draft.search_engine_custom = self
            .settings_search_custom_input
            .read(cx)
            .value()
            .to_string();
        let cloud_changed = self.settings_draft.cloud_path.trim() != self.config.cloud_path.trim();
        if let Err(err) = npp_core::Config::set_cloud_choice(&self.settings_draft.cloud_path) {
            npp_core::logging::error("settings", format!("failed to update cloud choice: {err}"));
            self.status_message = Some(loc_format(
                self.loc.get("status.cloud_path_error"),
                &[&err.to_string()],
            ));
            cx.notify();
            return;
        }
        self.config = self.settings_draft.clone();
        self.config.style_theme = npp_core::set_active_theme(&self.config.style_theme).to_string();
        self.backups = npp_core::BackupManager::new_default();
        npp_core::lexer::set_sql_backslash_escape(self.config.backslash_escape_sql);
        npp_core::lexer::set_matlab_octave_mode(self.config.matlab_octave_mode);
        npp_core::lexer::set_vb_multiline_strings(self.config.vb_multiline_strings);
        npp_core::lexer::set_pascal_smart_highlighting(self.config.pascal_smart_highlighting);
        npp_core::lexer::set_haskell_allow_hash(self.config.haskell_allow_hash);
        npp_core::lexer::set_haskell_allow_quotes(self.config.haskell_allow_quotes);
        npp_core::lexer::set_haskell_allow_questionmark(self.config.haskell_allow_questionmark);
        npp_core::lexer::set_haskell_highlight_safe(self.config.haskell_highlight_safe);
        npp_core::lexer::set_haskell_cpp(self.config.haskell_cpp);
        npp_core::lexer::set_verilog_track_preprocessor(self.config.verilog_track_preprocessor);
        npp_core::lexer::set_verilog_update_preprocessor(self.config.verilog_update_preprocessor);
        npp_core::lexer::set_verilog_port_styling(self.config.verilog_port_styling);
        npp_core::lexer::set_verilog_allupper_keywords(self.config.verilog_allupper_keywords);
        apply_text_rendering_mode(self.config.editing_smooth_font, cx);
        let max_recent = self.config.max_recent_files.min(30);
        self.config.recent_files.truncate(max_recent);
        self.config.recent_workspaces.truncate(max_recent);
        let saved = self.config.save();
        npp_core::logging::set_level(self.config.log_level);
        if let Err(err) = &saved {
            npp_core::logging::error("settings", format!("failed to save settings: {err}"));
        } else {
            npp_core::logging::info(
                "settings",
                format!("settings applied (log_level={:?})", self.config.log_level),
            );
        }
        // Keep the Notepad++-compatible per-language indentation file in sync.
        let langs_saved = self.config.save_langs_xml();
        if let Err(err) = &langs_saved {
            npp_core::logging::error("settings", format!("failed to save langs.xml: {err}"));
        }
        self.sync_theme(cx);
        let find_mono = self.config.find_monospaced_font;
        for input in [
            self.find_input.clone(),
            self.replace_input.clone(),
            self.fif_pattern_input.clone(),
            self.fif_replace_input.clone(),
            self.fif_dir_input.clone(),
            self.fif_filter_input.clone(),
        ] {
            input.update(cx, |input, cx| input.set_monospace(find_mono, cx));
        }
        self.apply_config_to_all_tabs(cx);
        self.start_autosave(cx);
        self.notify_theme_dependents(cx);
        self.settings_open = false;
        self.settings_picker = SettingsPicker::None;
        self.status_message = Some(match saved {
            Ok(()) => match langs_saved {
                Ok(()) => {
                    if cloud_changed {
                        self.loc.get("settings.saved_cloud_restart").to_string()
                    } else {
                        self.loc.get("settings.saved").to_string()
                    }
                }
                Err(err) => loc_format(
                    self.loc.get("settings.langs_not_saved"),
                    &[&err.to_string()],
                ),
            },
            Err(err) => loc_format(
                self.loc.get("settings.applied_not_saved_detail"),
                &[&err.to_string()],
            ),
        });
        self.focus_active(window, cx);
        cx.refresh_windows();
        cx.notify();
    }

    /// Resolve the configured theme against the current OS appearance.
    pub(super) fn sync_theme(&self, cx: &Context<Self>) {
        theme::apply(self.config.theme, system_is_dark(cx));
    }

    /// Re-render child entities that read the global palette directly.
    pub(super) fn notify_theme_dependents(&mut self, cx: &mut Context<Self>) {
        let inputs = [
            self.find_input.clone(),
            self.replace_input.clone(),
            self.goto_input.clone(),
            self.settings_font_input.clone(),
            self.settings_dir_input.clone(),
            self.settings_backup_dir_input.clone(),
            self.settings_delimiter_chars_input.clone(),
            self.settings_uri_schemes_input.clone(),
            self.settings_cloud_path_input.clone(),
            self.settings_search_custom_input.clone(),
            self.column_text_input.clone(),
            self.macro_name_input.clone(),
            self.run_command.clone(),
            self.fif_pattern_input.clone(),
            self.fif_replace_input.clone(),
            self.fif_dir_input.clone(),
            self.fif_filter_input.clone(),
            self.keys_input.clone(),
            self.style_color_input.clone(),
            self.print_header_left_input.clone(),
            self.print_header_middle_input.clone(),
            self.print_header_right_input.clone(),
            self.print_header_font_input.clone(),
            self.print_footer_font_input.clone(),
            self.print_footer_left_input.clone(),
            self.print_footer_middle_input.clone(),
            self.print_footer_right_input.clone(),
            self.print_page_from_input.clone(),
            self.print_page_to_input.clone(),
        ];
        for input in inputs {
            input.update(cx, |_, cx| cx.notify());
        }
    }

    /// Re-apply the theme when the OS switches between light and dark while
    /// the `System` theme is selected.
    pub(super) fn observe_system_appearance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sub = cx.observe_window_appearance(window, |this, _window, cx| {
            if this.config.theme == ThemeMode::System {
                this.sync_theme(cx);
                cx.refresh_windows();
                cx.notify();
            }
        });
        self.subscriptions.push(sub);
    }

    pub(super) fn apply_config_to_all_tabs(&mut self, cx: &mut Context<Self>) {
        let auto_indent = self.config.auto_indent;
        let show_line_numbers = self.config.show_line_numbers;
        let show_markdown_preview = self.config.show_markdown_preview;
        let show_wrap_marker = self.config.show_wrap_marker;
        let completion_brief = self.config.auto_completion_brief;
        let auto_completion_func_params = self.config.auto_completion_func_params;
        let delimiter_left = self.config.delimiter_leftmost.clone();
        let delimiter_right = self.config.delimiter_rightmost.clone();
        let delimiter_entire = self.config.delimiter_on_entire_document;
        let link_enabled = self.config.clickable_link_enabled;
        let link_no_underline = self.config.clickable_link_no_underline;
        let link_fullbox = self.config.clickable_link_fullbox;
        let link_schemes: Vec<String> = self
            .config
            .uri_customized_schemes
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let word_wrap = self.config.word_wrap;
        let font_name = self.config.font_name.clone();
        let font_size = self.config.font_size;
        let highlight_active_line = self.config.highlight_active_line;
        let highlight_frame_width = self.config.highlight_active_line_frame_width as usize;
        let editing_multi = self.config.editing_multi_editing;
        let editing_line_cut_copy = self.config.editing_line_cut_copy_without_selection;
        let editing_disable_drag = self.config.editing_disable_selected_text_drag_drop;
        let editing_right_click = self.config.editing_right_click_keeps_selection;
        let editing_column_multi = self.config.editing_column_to_multi_editing;
        let editing_virtual_space = self.config.editing_virtual_space;
        let show_border_edge = self.config.show_border_edge;
        let show_bookmark_margin = self.config.show_bookmark_margin;
        let show_change_history_margin = self.config.show_change_history_margin;
        let show_change_history_indicator = self.config.show_change_history_indicator;
        let line_number_dynamic_width = self.config.line_number_dynamic_width;
        let folder_style = self.config.folder_style;
        let tag_match_highlight = self.config.tag_match_highlight;
        let tag_attr_highlight = self.config.tag_attr_highlight;
        let smart_highlighting = self.config.smart_highlighting;
        let smart_highlight_case_sensitive = self.config.smart_highlight_case_sensitive;
        let smart_highlight_word_only = self.config.smart_highlight_word_only;
        let smart_use_find = self.config.smart_highlight_use_find_settings;
        let find_match_case = self.match_case;
        let find_whole_word = self.whole_word;
        let auto_completion = self.config.auto_completion;
        let auto_completion_min_chars = self.config.auto_completion_min_chars;
        let completion_enter_confirm = self.config.auto_completion_enter_confirm;
        let completion_tab_confirm = self.config.auto_completion_tab_confirm;
        let completion_ignore_numbers = self.config.auto_completion_ignore_numbers;
        let completion_source = self.config.auto_completion_source;
        let auto_close_parens = self.config.auto_close_parentheses;
        let auto_close_square = self.config.auto_close_square_brackets;
        let auto_close_braces = self.config.auto_close_braces;
        let backspace_unindent = self.config.backspace_unindent;
        let spell_check = self.config.spell_check;
        for tab in &self.tabs {
            let language_name = tab.view.read(cx).state.language().name().to_string();
            let file_size = tab
                .view
                .read(cx)
                .state
                .path()
                .and_then(|path| std::fs::metadata(path).ok())
                .map(|meta| meta.len())
                .unwrap_or(0);
            let large_file_policy = self.config.large_file_policy_for(file_size);
            let (tab_width, use_spaces) = self.config.indentation_for(&language_name);
            tab.view.update(cx, |view, cx| {
                view.state.set_tab_width(tab_width);
                view.state.set_use_spaces(use_spaces);
                view.state.set_auto_indent(auto_indent);
                view.state.set_backspace_unindent(backspace_unindent);
                view.set_show_line_numbers(show_line_numbers, cx);
                view.set_line_number_dynamic_width(line_number_dynamic_width, cx);
                view.set_folder_style(folder_style, cx);
                view.set_tag_highlight_options(tag_match_highlight, tag_attr_highlight, cx);
                view.set_word_wrap(word_wrap, cx);
                view.set_font(&font_name, font_size, cx);
                view.set_highlight_active_line(highlight_active_line, cx);
                view.set_highlight_active_line_frame_width(highlight_frame_width, cx);
                view.set_editing_options(
                    editing_multi,
                    editing_line_cut_copy,
                    editing_disable_drag,
                    editing_right_click,
                    editing_column_multi,
                    cx,
                );
                view.set_virtual_space(editing_virtual_space, cx);
                view.set_margin_options(
                    show_border_edge,
                    show_bookmark_margin,
                    show_change_history_margin,
                    show_change_history_indicator,
                    cx,
                );
                view.set_smart_highlight_options(
                    smart_highlighting,
                    smart_highlight_case_sensitive,
                    smart_highlight_word_only,
                    smart_use_find,
                    find_match_case,
                    find_whole_word,
                    cx,
                );
                view.invalidate_lex_cache(cx);
                view.set_markdown_preview(show_markdown_preview, cx);
                view.set_show_wrap_marker(show_wrap_marker, cx);
                view.set_delimiter_options(&delimiter_left, &delimiter_right, delimiter_entire, cx);
                view.set_link_options(
                    link_enabled,
                    link_no_underline,
                    link_fullbox,
                    link_schemes.clone(),
                    cx,
                );
                view.set_auto_completion(auto_completion, cx);
                view.set_completion_brief(completion_brief, cx);
                view.set_auto_completion_func_params(auto_completion_func_params, cx);
                view.set_auto_completion_min_chars(auto_completion_min_chars, cx);
                view.set_completion_enter_confirm(completion_enter_confirm, cx);
                view.set_completion_tab_confirm(completion_tab_confirm, cx);
                view.set_auto_completion_ignore_numbers(completion_ignore_numbers, cx);
                view.set_completion_source(completion_source, cx);
                view.set_spell_check(spell_check, cx);
                view.set_show_whitespace(self.config.show_whitespace, self.config.show_eol, cx);
                view.set_auto_close(self.config.auto_close_brackets);
                view.set_auto_close_pairs(auto_close_parens, auto_close_square, auto_close_braces);
                view.set_scroll_beyond_last_line(self.config.scroll_beyond_last_line);
                view.set_edge_column(self.config.edge_column, cx);
                view.set_large_file_policy(large_file_policy, cx);
            });
        }
    }

    /// Re-evaluate the large-file policy for tab `index` from its on-disk size.
    pub(super) fn refresh_large_file_policy(&mut self, index: usize, cx: &mut Context<Self>) {
        self.refresh_large_file_policy_with_size(index, 0, cx);
    }

    /// Re-evaluate the large-file policy using the larger of the on-disk size
    /// and `extra_bytes` (e.g. restored backup text held in memory).
    pub(super) fn refresh_large_file_policy_with_size(
        &mut self,
        index: usize,
        extra_bytes: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.tabs.get(index).map(|tab| tab.view.clone()) else {
            return;
        };
        let size = view
            .read(cx)
            .state
            .path()
            .and_then(|path| std::fs::metadata(path).ok())
            .map(|meta| meta.len())
            .unwrap_or(0)
            .max(extra_bytes);
        let policy = self.config.large_file_policy_for(size);
        view.update(cx, |view, cx| view.set_large_file_policy(policy, cx));
    }

    /// Recompute smart highlighting after Find dialog options change.
    pub(super) fn sync_smart_highlight_options(&mut self, cx: &mut Context<Self>) {
        let enabled = self.config.smart_highlighting;
        let case_sensitive = self.config.smart_highlight_case_sensitive;
        let whole_word = self.config.smart_highlight_word_only;
        let use_find = self.config.smart_highlight_use_find_settings;
        let find_match_case = self.match_case;
        let find_whole_word = self.whole_word;
        for tab in &self.tabs {
            tab.view.update(cx, |view, cx| {
                view.set_smart_highlight_options(
                    enabled,
                    case_sensitive,
                    whole_word,
                    use_find,
                    find_match_case,
                    find_whole_word,
                    cx,
                );
            });
        }
    }

    pub(super) fn on_open_settings(
        &mut self,
        _: &OpenSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.open_settings(cx);
    }

    pub(super) fn on_toggle_split(
        &mut self,
        _: &ToggleSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.toggle_split(window, cx);
    }

    pub(super) fn apply_eol(&mut self, eol: Eol, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            if view.read(cx).state.is_read_only() {
                self.status_message = Some(self.loc.get("status.read_only").to_string());
                self.status_menu = None;
                cx.notify();
                return;
            }
            view.update(cx, |view, cx| {
                view.state.set_eol(eol);
                view.reveal_cursor(cx);
            });
            let label = match eol {
                Eol::Lf => self.loc.get("menu.eol_lf"),
                Eol::CrLf => self.loc.get("menu.eol_crlf"),
                Eol::Cr => self.loc.get("menu.eol_cr"),
            };
            self.status_message = Some(loc_format(self.loc.get("status.eol_set"), &[label]));
        }
        self.status_menu = None;
        cx.notify();
    }

    pub(super) fn apply_encoding(&mut self, encoding: Encoding, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            if view.read(cx).state.is_read_only() {
                self.status_message = Some(self.loc.get("status.read_only").to_string());
                self.status_menu = None;
                cx.notify();
                return;
            }
            view.update(cx, |view, cx| {
                view.state.set_encoding(encoding);
                cx.notify();
            });
            self.status_message = Some(loc_format(
                self.loc.get("status.encoding_set"),
                &[encoding.label()],
            ));
        }
        self.status_menu = None;
        cx.notify();
    }

    pub(super) fn apply_language(&mut self, language: Language, cx: &mut Context<Self>) {
        if let Some(view) = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.view.clone())
        {
            let (tab_width, use_spaces) = self.config.indentation_for(language.name());
            view.update(cx, |view, cx| {
                view.state.set_language(language);
                view.state.set_tab_width(tab_width);
                view.state.set_use_spaces(use_spaces);
                view.reset_parameter_hint_state(cx);
                cx.notify();
            });
            let label = if language == Language::plain() {
                self.loc.get("lang.normal")
            } else {
                language.short_name()
            };
            self.status_message = Some(loc_format(self.loc.get("status.language_set"), &[label]));
        }
        self.status_menu = None;
        cx.notify();
    }
}

/// Map Notepad++'s smoothFont option to GPUI's text rendering mode.
pub(super) fn text_rendering_mode(smooth_font: bool) -> gpui::TextRenderingMode {
    if smooth_font {
        gpui::TextRenderingMode::Subpixel
    } else {
        gpui::TextRenderingMode::PlatformDefault
    }
}

/// Apply the smooth-font preference to GPUI's text renderer.
pub(super) fn apply_text_rendering_mode(smooth_font: bool, cx: &mut gpui::App) {
    cx.set_text_rendering_mode(text_rendering_mode(smooth_font));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_font_maps_to_subpixel_rendering() {
        assert_eq!(text_rendering_mode(true), gpui::TextRenderingMode::Subpixel);
        assert_eq!(
            text_rendering_mode(false),
            gpui::TextRenderingMode::PlatformDefault
        );
    }
}
