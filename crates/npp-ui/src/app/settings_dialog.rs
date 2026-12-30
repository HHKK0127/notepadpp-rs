//! Settings dialog and settings picker rendering.

use super::*;

impl NotepadApp {
    pub(super) fn render_settings_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tab_width = self.settings_draft.tab_width;
        let use_spaces = self.settings_draft.use_spaces;
        let auto_indent = self.settings_draft.auto_indent;
        let backspace_unindent = self.settings_draft.backspace_unindent;
        let hot_exit = self.settings_draft.hot_exit;
        let show_menu_bar = self.settings_draft.show_menu_bar;
        let show_status_bar = self.settings_draft.show_status_bar;
        let show_line_numbers = self.settings_draft.show_line_numbers;
        let highlight_active_line = self.settings_draft.highlight_active_line;
        let highlight_frame_width = self.settings_draft.highlight_active_line_frame_width;
        let auto_completion = self.settings_draft.auto_completion;
        let auto_completion_min = self.settings_draft.auto_completion_min_chars;
        let completion_enter = self.settings_draft.auto_completion_enter_confirm;
        let completion_ignore_numbers = self.settings_draft.auto_completion_ignore_numbers;
        let completion_tab_confirm = self.settings_draft.auto_completion_tab_confirm;
        let completion_brief = self.settings_draft.auto_completion_brief;
        let completion_func_params = self.settings_draft.auto_completion_func_params;
        let completion_source = self.settings_draft.auto_completion_source;
        let spell_check = self.settings_draft.spell_check;
        let edge_column = self.settings_draft.edge_column;
        let scroll_bl = self.settings_draft.scroll_beyond_last_line;
        let multi_line_tab = self.settings_draft.multi_line_tab;
        let show_wrap_marker = self.settings_draft.show_wrap_marker;
        let word_wrap = self.settings_draft.word_wrap;
        let font_size = self.settings_draft.font_size;
        let theme_mode = self.settings_draft.theme;
        let log_level = self.settings_draft.log_level;
        let tab_close = self.settings_draft.tab_close_button;
        let tab_pin = self.settings_draft.tab_pin_button;
        let tab_inactive = self.settings_draft.tab_buttons_on_inactive_tabs;
        let tab_only_pinned = self.settings_draft.tab_show_only_pinned_button;
        let tab_dbl = self.settings_draft.tab_double_click2_close;
        let tab_drag = self.settings_draft.tab_drag_and_drop;
        let tab_draw_top_bar = self.settings_draft.tab_draw_top_bar;
        let tab_reduce = self.settings_draft.tab_reduce;
        let multi_instance = self.settings_draft.multi_instance;
        let first_line_tab_name = self.settings_draft.use_first_line_as_tab_name;
        let tab_vertical = self.settings_draft.tab_vertical;
        let tab_hide = self.settings_draft.tab_hide;
        let tab_quit_empty = self.settings_draft.tab_quit_on_empty;
        let tab_compact_len = self.settings_draft.tab_compact_label_len;
        let default_eol = self.settings_draft.default_eol;
        let default_encoding = self.settings_draft.default_encoding;
        let default_language_name = self.settings_draft.default_language.clone();
        let detect_encoding = self.settings_draft.detect_encoding;
        let auto_close_parens = self.settings_draft.auto_close_parentheses;
        let auto_close_square = self.settings_draft.auto_close_square_brackets;
        let auto_close_braces = self.settings_draft.auto_close_braces;
        let auto_save = self.settings_draft.auto_save;
        let backup_on_save = self.settings_draft.backup_on_save;
        let backup_use_custom_dir = self.settings_draft.backup_use_custom_dir;
        let backup_verbose = self.settings_draft.backup_verbose;
        let excluded_language_selected = self
            .settings_draft
            .excluded_languages
            .contains(&self.settings_excluded_language);
        let excluded_language_label = {
            let language = Language::from_name(&self.settings_excluded_language);
            if language == Language::plain() {
                self.loc.get("lang.normal").to_string()
            } else {
                language.short_name().to_string()
            }
        };
        let auto_save_secs = self.settings_draft.auto_save_interval_secs;
        let remember_last_session = self.settings_draft.remember_last_session;
        let max_recent_files = self.settings_draft.max_recent_files;
        let open_save_dir = self.settings_draft.open_save_dir;
        let recent_in_submenu = self.settings_draft.recent_files_in_submenu;
        let check_history = self.settings_draft.check_history_files;
        let recent_custom_len = self.settings_draft.recent_file_custom_length;
        let print_paper = self.settings_draft.print_settings.paper;
        let print_font_size = self.settings_draft.print_settings.font_size;
        let print_margin = self.settings_draft.print_settings.margin_top;
        let print_line_numbers = self.settings_draft.print_settings.line_numbers;
        let print_form_feed = self.settings_draft.print_settings.form_feed_page_break;
        let show_border_edge = self.settings_draft.show_border_edge;
        let show_bookmark_margin = self.settings_draft.show_bookmark_margin;
        let show_change_history_margin = self.settings_draft.show_change_history_margin;
        let show_change_history_indicator = self.settings_draft.show_change_history_indicator;
        let line_number_dynamic_width = self.settings_draft.line_number_dynamic_width;
        let mark_all_case_sensitive = self.settings_draft.mark_all_case_sensitive;
        let mark_all_word_only = self.settings_draft.mark_all_word_only;
        let smart_highlighting = self.settings_draft.smart_highlighting;
        let smart_highlight_case_sensitive = self.settings_draft.smart_highlight_case_sensitive;
        let smart_highlight_word_only = self.settings_draft.smart_highlight_word_only;
        let smart_highlight_use_find_settings =
            self.settings_draft.smart_highlight_use_find_settings;
        let tag_match_highlight = self.settings_draft.tag_match_highlight;
        let tag_attr_highlight = self.settings_draft.tag_attr_highlight;
        let highlight_non_html_zone = self.settings_draft.highlight_non_html_zone;
        let folder_style = self.settings_draft.folder_style;
        let fill_find_with_selected = self.settings_draft.fill_find_with_selected;
        let fill_find_select_caret = self.settings_draft.fill_find_select_caret;
        let fill_find_threshold = self.settings_draft.fill_find_threshold;
        let find_monospaced_font = self.settings_draft.find_monospaced_font;
        let find_dialog_always_visible = self.settings_draft.find_dialog_always_visible;
        let find_show_once_per_found_line = self.settings_draft.find_show_once_per_found_line;
        let fif_prefer_disk = self.settings_draft.fif_prefer_disk;
        let fill_find_dir_from_active_doc = self.settings_draft.fill_find_dir_from_active_doc;
        let language_menu_compact = self.settings_draft.language_menu_compact;
        let backslash_escape_sql = self.settings_draft.backslash_escape_sql;
        let matlab_octave_mode = self.settings_draft.matlab_octave_mode;
        let vb_multiline_strings = self.settings_draft.vb_multiline_strings;
        let verilog_track_preprocessor = self.settings_draft.verilog_track_preprocessor;
        let verilog_update_preprocessor = self.settings_draft.verilog_update_preprocessor;
        let verilog_port_styling = self.settings_draft.verilog_port_styling;
        let verilog_allupper_keywords = self.settings_draft.verilog_allupper_keywords;
        let date_time_reverse = self.settings_draft.date_time_reverse_order;
        let date_time_format = self.settings_draft.date_time_format.clone();
        let delimiter_word_chars_default = self.settings_draft.delimiter_word_chars_default;
        let delimiter_left = self.settings_draft.delimiter_leftmost.clone();
        let delimiter_right = self.settings_draft.delimiter_rightmost.clone();
        let delimiter_entire = self.settings_draft.delimiter_on_entire_document;
        let large_file_restriction = self.settings_draft.large_file_restriction;
        let large_file_size_mb = self.settings_draft.large_file_size_mb;
        let large_file_deactivate_wrap = self.settings_draft.large_file_deactivate_word_wrap;
        let large_file_allow_ac = self.settings_draft.large_file_allow_autocompletion;
        let large_file_allow_brace = self.settings_draft.large_file_allow_brace_match;
        let large_file_allow_smart = self.settings_draft.large_file_allow_smart_highlight;
        let large_file_allow_link = self.settings_draft.large_file_allow_clickable_link;
        let large_file_suppress = self.settings_draft.large_file_suppress_2gb_warning;
        let clickable_link_enabled = self.settings_draft.clickable_link_enabled;
        let clickable_link_no_underline = self.settings_draft.clickable_link_no_underline;
        let clickable_link_fullbox = self.settings_draft.clickable_link_fullbox;
        let search_engine = self.settings_draft.search_engine;
        let editing_right_click_keeps = self.settings_draft.editing_right_click_keeps_selection;
        let editing_line_cut_copy = self.settings_draft.editing_line_cut_copy_without_selection;
        let editing_disable_drag = self.settings_draft.editing_disable_selected_text_drag_drop;
        let editing_multi = self.settings_draft.editing_multi_editing;
        let editing_column_multi = self.settings_draft.editing_column_to_multi_editing;
        let editing_smooth_font = self.settings_draft.editing_smooth_font;
        let editing_virtual_space = self.settings_draft.editing_virtual_space;
        let indent_language_name = self.settings_indent_language.clone();
        let indent_language_label = {
            let language = Language::from_name(&indent_language_name);
            if language == Language::plain() {
                self.loc.get("lang.normal").to_string()
            } else {
                language.short_name().to_string()
            }
        };
        let (indent_tab_width, indent_use_spaces) =
            self.settings_draft.indentation_for(&indent_language_name);

        let eol_chips: Vec<gpui::AnyElement> = [Eol::Lf, Eol::CrLf, Eol::Cr]
            .iter()
            .enumerate()
            .map(|(i, &eol)| {
                toggle_chip(
                    self.loc.get(match eol {
                        Eol::Lf => "menu.eol_lf",
                        Eol::CrLf => "menu.eol_crlf",
                        Eol::Cr => "menu.eol_cr",
                    }),
                    ("set-eol", i),
                    eol == default_eol,
                    cx.listener(move |this, _: &ClickEvent, _w, cx| {
                        this.settings_draft.default_eol = eol;
                        cx.notify();
                    }),
                )
                .into_any_element()
            })
            .collect();
        let language_label = {
            let language = Language::from_name(&default_language_name);
            if language == Language::plain() {
                self.loc.get("lang.normal").to_string()
            } else {
                language.short_name().to_string()
            }
        };

        div()
            .id("settings-backdrop")
            .key_context("Settings")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.settings_open = false;
                this.cancel_settings(window, cx);
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-5")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(620.0))
                    .h(relative(0.88))
                    .max_h(px(660.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(16.0))
                            .pt(px(16.0))
                            .pb(px(8.0))
                            .text_base()
                            .child(self.loc.get("dialog.settings").to_string()),
                    )
                    .child(
                        div()
                            .id("settings-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .px(px(16.0))
                            .pb(px(8.0))
                            .child(settings_section(self.loc.get("section.general")))
                            .child(settings_row(
                                self.loc.get("settings.hot_exit"),
                                toggle_switch(
                                    "set-hot-exit",
                                    hot_exit,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.hot_exit =
                                            !this.settings_draft.hot_exit;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.show_menu_bar"),
                                toggle_switch(
                                    "set-menu-bar",
                                    show_menu_bar,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_menu_bar =
                                            !this.settings_draft.show_menu_bar;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.show_status_bar"),
                                toggle_switch(
                                    "set-status-bar",
                                    show_status_bar,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_status_bar =
                                            !this.settings_draft.show_status_bar;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.editing")))
                            .child(settings_row(
                                self.loc.get("settings.editing_right_click"),
                                toggle_switch(
                                    "set-edit-right-click",
                                    editing_right_click_keeps,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.editing_right_click_keeps_selection =
                                            !this
                                                .settings_draft
                                                .editing_right_click_keeps_selection;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.editing_line_cut_copy"),
                                toggle_switch(
                                    "set-edit-line-cut",
                                    editing_line_cut_copy,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft
                                            .editing_line_cut_copy_without_selection = !this
                                            .settings_draft
                                            .editing_line_cut_copy_without_selection;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.editing_disable_drag"),
                                toggle_switch(
                                    "set-edit-disable-drag",
                                    editing_disable_drag,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft
                                            .editing_disable_selected_text_drag_drop = !this
                                            .settings_draft
                                            .editing_disable_selected_text_drag_drop;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.editing_multi"),
                                toggle_switch(
                                    "set-edit-multi",
                                    editing_multi,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.editing_multi_editing =
                                            !this.settings_draft.editing_multi_editing;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.editing_column_multi"),
                                toggle_switch(
                                    "set-edit-column-multi",
                                    editing_column_multi,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.editing_column_to_multi_editing =
                                            !this.settings_draft.editing_column_to_multi_editing;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.editing_smooth_font"),
                                toggle_switch(
                                    "set-edit-smooth",
                                    editing_smooth_font,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.editing_smooth_font =
                                            !this.settings_draft.editing_smooth_font;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.editing_virtual_space"),
                                toggle_switch(
                                    "set-edit-virtual",
                                    editing_virtual_space,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.editing_virtual_space =
                                            !this.settings_draft.editing_virtual_space;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.indentation")))
                            .child(settings_row(
                                self.loc.get("settings.tab_width"),
                                stepper(
                                    tab_width.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_width =
                                            this.settings_draft.tab_width.saturating_sub(1).max(1);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_width =
                                            (this.settings_draft.tab_width + 1).min(16);
                                        cx.notify();
                                    }),
                                    "set-tab-dec",
                                    "set-tab-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.use_spaces"),
                                toggle_switch(
                                    "set-spaces",
                                    use_spaces,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.use_spaces =
                                            !this.settings_draft.use_spaces;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_indent"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        (npp_core::config::AutoIndentMode::None, "autoindent.none"),
                                        (
                                            npp_core::config::AutoIndentMode::Basic,
                                            "autoindent.basic",
                                        ),
                                        (
                                            npp_core::config::AutoIndentMode::Advanced,
                                            "autoindent.advanced",
                                        ),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (mode, key))| {
                                        toggle_chip(
                                            self.loc.get(key).to_string(),
                                            ("set-autoindent-mode", i),
                                            auto_indent == mode,
                                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                this.settings_draft.auto_indent = mode;
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.backspace_unindent"),
                                toggle_switch(
                                    "set-bs-unindent",
                                    backspace_unindent,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.backspace_unindent =
                                            !this.settings_draft.backspace_unindent;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(
                                self.loc.get("section.indentation_language"),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.indent_language"),
                                picker_button(
                                    indent_language_label,
                                    "set-indent-lang-pick",
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_picker = SettingsPicker::IndentLanguage;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.indent_tab_width"),
                                stepper(
                                    indent_tab_width.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let language = this.settings_indent_language.clone();
                                        let (default_tab, default_spaces) =
                                            this.settings_draft.indentation_for(&language);
                                        let mut indent = match this
                                            .settings_draft
                                            .language_indents
                                            .get(&language)
                                            .copied()
                                        {
                                            Some(indent) if !indent.inherit_global => indent,
                                            _ => npp_core::config::LanguageIndent {
                                                tab_width: default_tab,
                                                use_spaces: default_spaces,
                                                inherit_global: false,
                                            },
                                        };
                                        indent.tab_width =
                                            indent.tab_width.saturating_sub(1).max(1);
                                        this.settings_draft
                                            .language_indents
                                            .insert(language, indent);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let language = this.settings_indent_language.clone();
                                        let (default_tab, default_spaces) =
                                            this.settings_draft.indentation_for(&language);
                                        let mut indent = match this
                                            .settings_draft
                                            .language_indents
                                            .get(&language)
                                            .copied()
                                        {
                                            Some(indent) if !indent.inherit_global => indent,
                                            _ => npp_core::config::LanguageIndent {
                                                tab_width: default_tab,
                                                use_spaces: default_spaces,
                                                inherit_global: false,
                                            },
                                        };
                                        indent.tab_width = (indent.tab_width + 1).min(16);
                                        this.settings_draft
                                            .language_indents
                                            .insert(language, indent);
                                        cx.notify();
                                    }),
                                    "set-indent-tab-dec",
                                    "set-indent-tab-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.indent_use_spaces"),
                                toggle_switch(
                                    "set-indent-spaces",
                                    indent_use_spaces,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let language = this.settings_indent_language.clone();
                                        let (default_tab, default_spaces) =
                                            this.settings_draft.indentation_for(&language);
                                        let mut indent = match this
                                            .settings_draft
                                            .language_indents
                                            .get(&language)
                                            .copied()
                                        {
                                            Some(indent) if !indent.inherit_global => indent,
                                            _ => npp_core::config::LanguageIndent {
                                                tab_width: default_tab,
                                                use_spaces: default_spaces,
                                                inherit_global: false,
                                            },
                                        };
                                        indent.use_spaces = !indent.use_spaces;
                                        this.settings_draft
                                            .language_indents
                                            .insert(language, indent);
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.indent_reset"),
                                panel_button(
                                    self.loc.get("button.reset").to_string(),
                                    "set-indent-reset",
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let language = this.settings_indent_language.clone();
                                        let has_model_default = npp_core::LanguageTable::embedded()
                                            .by_name(&language)
                                            .is_some_and(|def| def.tab_width.is_some());
                                        if has_model_default {
                                            this.settings_draft.language_indents.insert(
                                                language,
                                                npp_core::config::LanguageIndent {
                                                    tab_width: 0,
                                                    use_spaces: false,
                                                    inherit_global: true,
                                                },
                                            );
                                        } else {
                                            this.settings_draft.language_indents.remove(&language);
                                        }
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.display")))
                            .child(settings_row(
                                self.loc.get("settings.show_line_numbers"),
                                toggle_switch(
                                    "set-linenum",
                                    show_line_numbers,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_line_numbers =
                                            !this.settings_draft.show_line_numbers;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("menu.show_whitespace"),
                                toggle_switch(
                                    "set-ws",
                                    self.settings_draft.show_whitespace,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_whitespace =
                                            !this.settings_draft.show_whitespace;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("menu.show_eol"),
                                toggle_switch(
                                    "set-eol-sym",
                                    self.settings_draft.show_eol,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_eol =
                                            !this.settings_draft.show_eol;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.word_wrap"),
                                toggle_switch(
                                    "set-wrap",
                                    word_wrap,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.word_wrap =
                                            !this.settings_draft.word_wrap;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.highlight_active_line"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        (
                                            npp_core::config::HighlightActiveLineMode::None,
                                            "highlight.none",
                                        ),
                                        (
                                            npp_core::config::HighlightActiveLineMode::Frame,
                                            "highlight.frame",
                                        ),
                                        (
                                            npp_core::config::HighlightActiveLineMode::Highlight,
                                            "highlight.highlight",
                                        ),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (mode, key))| {
                                        toggle_chip(
                                            self.loc.get(key).to_string(),
                                            ("set-active-line-mode", i),
                                            highlight_active_line == mode,
                                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                this.settings_draft.highlight_active_line = mode;
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.highlight_frame_width"),
                                stepper(
                                    highlight_frame_width.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.highlight_active_line_frame_width =
                                            this.settings_draft
                                                .highlight_active_line_frame_width
                                                .saturating_sub(1)
                                                .clamp(1, 6);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.highlight_active_line_frame_width =
                                            (this.settings_draft.highlight_active_line_frame_width
                                                + 1)
                                            .clamp(1, 6);
                                        cx.notify();
                                    }),
                                    "set-active-frame-dec",
                                    "set-active-frame-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion"),
                                toggle_switch(
                                    "set-autocomplete",
                                    auto_completion,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion =
                                            !this.settings_draft.auto_completion;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.font_family"),
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .w(px(200.0))
                                            .h(px(text_input::INPUT_HEIGHT))
                                            .border_1()
                                            .border_color(rgb(theme::chrome_border()))
                                            .rounded_md()
                                            .overflow_hidden()
                                            .child(self.settings_font_input.clone()),
                                    )
                                    .child(panel_button(
                                        "▾".to_string(),
                                        "set-font-pick",
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.settings_picker = SettingsPicker::Font;
                                            cx.notify();
                                        }),
                                    )),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.font_size"),
                                stepper(
                                    format!("{font_size:.0}"),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.font_size =
                                            (this.settings_draft.font_size - 1.0).max(6.0);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.font_size =
                                            (this.settings_draft.font_size + 1.0).min(48.0);
                                        cx.notify();
                                    }),
                                    "set-font-dec",
                                    "set-font-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.theme"),
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(toggle_chip(
                                        self.loc.get("theme.light").to_string(),
                                        "set-theme-light",
                                        theme_mode == ThemeMode::Light,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.settings_draft.theme = ThemeMode::Light;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(toggle_chip(
                                        self.loc.get("theme.dark").to_string(),
                                        "set-theme-dark",
                                        theme_mode == ThemeMode::Dark,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.settings_draft.theme = ThemeMode::Dark;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(toggle_chip(
                                        self.loc.get("theme.system").to_string(),
                                        "set-theme-system",
                                        theme_mode == ThemeMode::System,
                                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                                            this.settings_draft.theme = ThemeMode::System;
                                            cx.notify();
                                        }),
                                    )),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.edge_column"),
                                stepper(
                                    edge_column.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.edge_column = this
                                            .settings_draft
                                            .edge_column
                                            .saturating_sub(5)
                                            .min(1000);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.edge_column =
                                            (this.settings_draft.edge_column + 5).min(1000);
                                        cx.notify();
                                    }),
                                    "set-edge-dec",
                                    "set-edge-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.scroll_beyond_last_line"),
                                toggle_switch(
                                    "set-scroll-bl",
                                    scroll_bl,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.scroll_beyond_last_line =
                                            !this.settings_draft.scroll_beyond_last_line;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.multi_line_tab"),
                                toggle_switch(
                                    "set-mlt-line-tab",
                                    multi_line_tab,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.multi_line_tab =
                                            !this.settings_draft.multi_line_tab;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.show_wrap_marker"),
                                toggle_switch(
                                    "set-wrap-marker",
                                    show_wrap_marker,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_wrap_marker =
                                            !this.settings_draft.show_wrap_marker;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.margins_edge")))
                            .child(settings_row(
                                self.loc.get("settings.border_edge"),
                                toggle_switch(
                                    "set-border-edge",
                                    show_border_edge,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_border_edge =
                                            !this.settings_draft.show_border_edge;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.bookmark_margin"),
                                toggle_switch(
                                    "set-bookmark-margin",
                                    show_bookmark_margin,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_bookmark_margin =
                                            !this.settings_draft.show_bookmark_margin;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.change_margin"),
                                toggle_switch(
                                    "set-change-margin",
                                    show_change_history_margin,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_change_history_margin =
                                            !this.settings_draft.show_change_history_margin;
                                        if !this.settings_draft.show_change_history_margin {
                                            this.settings_draft.show_change_history_indicator =
                                                false;
                                        }
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.change_indicator"),
                                toggle_switch(
                                    "set-change-indicator",
                                    show_change_history_indicator,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.show_change_history_indicator =
                                            !this.settings_draft.show_change_history_indicator;
                                        if this.settings_draft.show_change_history_indicator {
                                            this.settings_draft.show_change_history_margin = true;
                                        }
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.line_number_dynamic"),
                                toggle_switch(
                                    "set-linenum-dynamic",
                                    line_number_dynamic_width,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.line_number_dynamic_width =
                                            !this.settings_draft.line_number_dynamic_width;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.folder_style"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        (npp_core::config::FolderStyle::Box, "folder.box"),
                                        (npp_core::config::FolderStyle::Simple, "folder.simple"),
                                        (npp_core::config::FolderStyle::Arrow, "folder.arrow"),
                                        (npp_core::config::FolderStyle::Circle, "folder.circle"),
                                        (npp_core::config::FolderStyle::None, "folder.none"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(
                                        |(i, (style, key))| {
                                            toggle_chip(
                                                self.loc.get(key).to_string(),
                                                ("set-folder-style", i),
                                                folder_style == style,
                                                cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                    this.settings_draft.folder_style = style;
                                                    cx.notify();
                                                }),
                                            )
                                        },
                                    ),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.highlighting")))
                            .child(settings_row(
                                self.loc.get("settings.mark_all_case"),
                                toggle_switch(
                                    "set-markall-case",
                                    mark_all_case_sensitive,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.mark_all_case_sensitive =
                                            !this.settings_draft.mark_all_case_sensitive;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.mark_all_word"),
                                toggle_switch(
                                    "set-markall-word",
                                    mark_all_word_only,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.mark_all_word_only =
                                            !this.settings_draft.mark_all_word_only;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.smart_highlighting"),
                                toggle_switch(
                                    "set-smart-highlight",
                                    smart_highlighting,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.smart_highlighting =
                                            !this.settings_draft.smart_highlighting;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.smart_case"),
                                toggle_switch(
                                    "set-smart-case",
                                    smart_highlight_case_sensitive,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.smart_highlight_case_sensitive =
                                            !this.settings_draft.smart_highlight_case_sensitive;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.smart_word"),
                                toggle_switch(
                                    "set-smart-word",
                                    smart_highlight_word_only,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.smart_highlight_word_only =
                                            !this.settings_draft.smart_highlight_word_only;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.smart_find"),
                                toggle_switch(
                                    "set-smart-find",
                                    smart_highlight_use_find_settings,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.smart_highlight_use_find_settings =
                                            !this.settings_draft.smart_highlight_use_find_settings;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tag_match_highlight"),
                                toggle_switch(
                                    "set-tag-match",
                                    tag_match_highlight,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tag_match_highlight =
                                            !this.settings_draft.tag_match_highlight;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tag_attr_highlight"),
                                toggle_switch(
                                    "set-tag-attr",
                                    tag_attr_highlight,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tag_attr_highlight =
                                            !this.settings_draft.tag_attr_highlight;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tag_non_html_zone"),
                                toggle_switch(
                                    "set-tag-nonhtml",
                                    highlight_non_html_zone,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.highlight_non_html_zone =
                                            !this.settings_draft.highlight_non_html_zone;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.searching")))
                            .child(settings_row(
                                self.loc.get("settings.fill_find_selected"),
                                toggle_switch(
                                    "set-fill-find-sel",
                                    fill_find_with_selected,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.fill_find_with_selected =
                                            !this.settings_draft.fill_find_with_selected;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.fill_find_caret"),
                                toggle_switch(
                                    "set-fill-find-caret",
                                    fill_find_select_caret,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.fill_find_select_caret =
                                            !this.settings_draft.fill_find_select_caret;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.fill_find_threshold"),
                                stepper(
                                    fill_find_threshold.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.fill_find_threshold = this
                                            .settings_draft
                                            .fill_find_threshold
                                            .saturating_sub(100)
                                            .clamp(1, 16383);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.fill_find_threshold =
                                            (this.settings_draft.fill_find_threshold + 100)
                                                .clamp(1, 16383);
                                        cx.notify();
                                    }),
                                    "set-fill-find-threshold-dec",
                                    "set-fill-find-threshold-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.find_monospaced"),
                                toggle_switch(
                                    "set-find-mono",
                                    find_monospaced_font,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.find_monospaced_font =
                                            !this.settings_draft.find_monospaced_font;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.find_always_visible"),
                                toggle_switch(
                                    "set-find-always",
                                    find_dialog_always_visible,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.find_dialog_always_visible =
                                            !this.settings_draft.find_dialog_always_visible;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.find_once_per_line"),
                                toggle_switch(
                                    "set-find-once",
                                    find_show_once_per_found_line,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.find_show_once_per_found_line =
                                            !this.settings_draft.find_show_once_per_found_line;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.fif_prefer_disk"),
                                toggle_switch(
                                    "set-fif-disk",
                                    fif_prefer_disk,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.fif_prefer_disk =
                                            !this.settings_draft.fif_prefer_disk;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.fill_dir_active_doc"),
                                toggle_switch(
                                    "set-fif-dir-active",
                                    fill_find_dir_from_active_doc,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.fill_find_dir_from_active_doc =
                                            !this.settings_draft.fill_find_dir_from_active_doc;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.language")))
                            .child(settings_row(
                                self.loc.get("settings.language_menu_compact"),
                                toggle_switch(
                                    "set-lang-compact",
                                    language_menu_compact,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.language_menu_compact =
                                            !this.settings_draft.language_menu_compact;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.backslash_sql"),
                                toggle_switch(
                                    "set-sql-backslash",
                                    backslash_escape_sql,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.backslash_escape_sql =
                                            !this.settings_draft.backslash_escape_sql;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.matlab_octave_mode"),
                                toggle_switch(
                                    "set-matlab-octave",
                                    matlab_octave_mode,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.matlab_octave_mode =
                                            !this.settings_draft.matlab_octave_mode;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.vb_multiline_strings"),
                                toggle_switch(
                                    "set-vb-multiline",
                                    vb_multiline_strings,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.vb_multiline_strings =
                                            !this.settings_draft.vb_multiline_strings;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.verilog_track_preprocessor"),
                                toggle_switch(
                                    "set-verilog-track-pp",
                                    verilog_track_preprocessor,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.verilog_track_preprocessor =
                                            !this.settings_draft.verilog_track_preprocessor;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.verilog_update_preprocessor"),
                                toggle_switch(
                                    "set-verilog-update-pp",
                                    verilog_update_preprocessor,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.verilog_update_preprocessor =
                                            !this.settings_draft.verilog_update_preprocessor;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.verilog_port_styling"),
                                toggle_switch(
                                    "set-verilog-port-styling",
                                    verilog_port_styling,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.verilog_port_styling =
                                            !this.settings_draft.verilog_port_styling;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.verilog_allupper_keywords"),
                                toggle_switch(
                                    "set-verilog-allupper",
                                    verilog_allupper_keywords,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.verilog_allupper_keywords =
                                            !this.settings_draft.verilog_allupper_keywords;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.excluded_language"),
                                picker_button(
                                    excluded_language_label,
                                    "set-excluded-lang-pick",
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_picker = SettingsPicker::ExcludeLanguage;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.hide_excluded_language"),
                                toggle_switch(
                                    "set-excluded-lang-toggle",
                                    excluded_language_selected,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let language = this.settings_excluded_language.clone();
                                        if let Some(index) = this
                                            .settings_draft
                                            .excluded_languages
                                            .iter()
                                            .position(|item| item == &language)
                                        {
                                            this.settings_draft.excluded_languages.remove(index);
                                        } else {
                                            this.settings_draft.excluded_languages.push(language);
                                        }
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.date_time")))
                            .child(settings_row(
                                self.loc.get("settings.date_time_reverse"),
                                toggle_switch(
                                    "set-date-reverse",
                                    date_time_reverse,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.date_time_reverse_order =
                                            !this.settings_draft.date_time_reverse_order;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.date_time_format"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        ("yyyy-MM-dd HH:mm:ss", "datefmt.iso"),
                                        ("dd/MM/yyyy HH:mm:ss", "datefmt.dmy"),
                                        ("MMM d, yyyy HH:mm:ss", "datefmt.us"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (fmt, key))| {
                                        toggle_chip(
                                            self.loc.get(key).to_string(),
                                            ("set-date-format", i),
                                            date_time_format == fmt,
                                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                this.settings_draft.date_time_format =
                                                    fmt.to_string();
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.delimiter")))
                            .child(settings_row(
                                self.loc.get("settings.delimiter_default_chars"),
                                toggle_switch(
                                    "set-delim-word-default",
                                    delimiter_word_chars_default,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.delimiter_word_chars_default =
                                            !this.settings_draft.delimiter_word_chars_default;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.delimiter_chars_added"),
                                div()
                                    .w(px(280.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.settings_delimiter_chars_input.clone()),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.delimiter_pair"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        ("(", ")", "delim.parens"),
                                        ("[", "]", "delim.brackets"),
                                        ("{", "}", "delim.braces"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(
                                        |(i, (left, right, key))| {
                                            let selected =
                                                delimiter_left == left && delimiter_right == right;
                                            toggle_chip(
                                                self.loc.get(key).to_string(),
                                                ("set-delim-pair", i),
                                                selected,
                                                cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                    this.settings_draft.delimiter_leftmost =
                                                        left.to_string();
                                                    this.settings_draft.delimiter_rightmost =
                                                        right.to_string();
                                                    cx.notify();
                                                }),
                                            )
                                        },
                                    ),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.delimiter_entire_doc"),
                                toggle_switch(
                                    "set-delim-entire",
                                    delimiter_entire,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.delimiter_on_entire_document =
                                            !this.settings_draft.delimiter_on_entire_document;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.performance")))
                            .child(settings_row(
                                self.loc.get("settings.large_file_restriction"),
                                toggle_switch(
                                    "set-large-file",
                                    large_file_restriction,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_restriction =
                                            !this.settings_draft.large_file_restriction;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.large_file_size"),
                                stepper(
                                    large_file_size_mb.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_size_mb = this
                                            .settings_draft
                                            .large_file_size_mb
                                            .saturating_sub(50)
                                            .clamp(1, 4096);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_size_mb =
                                            (this.settings_draft.large_file_size_mb + 50)
                                                .clamp(1, 4096);
                                        cx.notify();
                                    }),
                                    "set-large-file-dec",
                                    "set-large-file-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.large_file_deactivate_wrap"),
                                toggle_switch(
                                    "set-large-wrap",
                                    large_file_deactivate_wrap,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_deactivate_word_wrap =
                                            !this.settings_draft.large_file_deactivate_word_wrap;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.large_file_allow_ac"),
                                toggle_switch(
                                    "set-large-ac",
                                    large_file_allow_ac,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_allow_autocompletion =
                                            !this.settings_draft.large_file_allow_autocompletion;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.large_file_allow_brace"),
                                toggle_switch(
                                    "set-large-brace",
                                    large_file_allow_brace,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_allow_brace_match =
                                            !this.settings_draft.large_file_allow_brace_match;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.large_file_allow_smart"),
                                toggle_switch(
                                    "set-large-smart",
                                    large_file_allow_smart,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_allow_smart_highlight =
                                            !this.settings_draft.large_file_allow_smart_highlight;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.large_file_allow_link"),
                                toggle_switch(
                                    "set-large-link",
                                    large_file_allow_link,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_allow_clickable_link =
                                            !this.settings_draft.large_file_allow_clickable_link;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.large_file_suppress_2gb"),
                                toggle_switch(
                                    "set-large-suppress",
                                    large_file_suppress,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.large_file_suppress_2gb_warning =
                                            !this.settings_draft.large_file_suppress_2gb_warning;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.cloud_link")))
                            .child(settings_row(
                                self.loc.get("settings.clickable_link"),
                                toggle_switch(
                                    "set-link-enable",
                                    clickable_link_enabled,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.clickable_link_enabled =
                                            !this.settings_draft.clickable_link_enabled;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.clickable_link_no_underline"),
                                toggle_switch(
                                    "set-link-no-underline",
                                    clickable_link_no_underline,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.clickable_link_no_underline =
                                            !this.settings_draft.clickable_link_no_underline;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.clickable_link_fullbox"),
                                toggle_switch(
                                    "set-link-fullbox",
                                    clickable_link_fullbox,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.clickable_link_fullbox =
                                            !this.settings_draft.clickable_link_fullbox;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.cloud_path"),
                                div()
                                    .w(px(280.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.settings_cloud_path_input.clone()),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.uri_schemes"),
                                div()
                                    .w(px(280.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.settings_uri_schemes_input.clone()),
                            ))
                            .child(settings_section(self.loc.get("section.search_engine")))
                            .child(settings_row(
                                self.loc.get("settings.search_engine"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        (
                                            npp_core::config::SearchEngineChoice::DuckDuckGo,
                                            "engine.duckduckgo",
                                        ),
                                        (
                                            npp_core::config::SearchEngineChoice::Google,
                                            "engine.google",
                                        ),
                                        (npp_core::config::SearchEngineChoice::Bing, "engine.bing"),
                                        (
                                            npp_core::config::SearchEngineChoice::Yahoo,
                                            "engine.yahoo",
                                        ),
                                        (
                                            npp_core::config::SearchEngineChoice::StackOverflow,
                                            "engine.stackoverflow",
                                        ),
                                        (
                                            npp_core::config::SearchEngineChoice::Custom,
                                            "engine.custom",
                                        ),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(
                                        |(i, (engine, key))| {
                                            toggle_chip(
                                                self.loc.get(key).to_string(),
                                                ("set-search-engine", i),
                                                search_engine == engine,
                                                cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                    this.settings_draft.search_engine = engine;
                                                    cx.notify();
                                                }),
                                            )
                                        },
                                    ),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.search_engine_custom"),
                                div()
                                    .w(px(280.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.settings_search_custom_input.clone()),
                            ))
                            .child(settings_section(self.loc.get("section.tabbar")))
                            .child(settings_row(
                                self.loc.get("settings.tab_close_button"),
                                toggle_switch(
                                    "set-tab-close-btn",
                                    tab_close,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_close_button =
                                            !this.settings_draft.tab_close_button;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_pin_button"),
                                toggle_switch(
                                    "set-tab-pin-btn",
                                    tab_pin,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_pin_button =
                                            !this.settings_draft.tab_pin_button;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_buttons_on_inactive"),
                                toggle_switch(
                                    "set-tab-inactive-btns",
                                    tab_inactive,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_buttons_on_inactive_tabs =
                                            !this.settings_draft.tab_buttons_on_inactive_tabs;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_show_only_pinned"),
                                toggle_switch(
                                    "set-tab-only-pinned",
                                    tab_only_pinned,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_show_only_pinned_button =
                                            !this.settings_draft.tab_show_only_pinned_button;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_double_click"),
                                toggle_switch(
                                    "set-tab-dblclk",
                                    tab_dbl,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_double_click2_close =
                                            !this.settings_draft.tab_double_click2_close;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_drag_drop"),
                                toggle_switch(
                                    "set-tab-drag",
                                    tab_drag,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_drag_and_drop =
                                            !this.settings_draft.tab_drag_and_drop;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_draw_top_bar"),
                                toggle_switch(
                                    "set-tab-topbar",
                                    tab_draw_top_bar,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_draw_top_bar =
                                            !this.settings_draft.tab_draw_top_bar;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_reduce"),
                                toggle_switch(
                                    "set-tab-reduce",
                                    tab_reduce,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_reduce =
                                            !this.settings_draft.tab_reduce;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.first_line_tab_name"),
                                toggle_switch(
                                    "set-first-line-tab",
                                    first_line_tab_name,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.use_first_line_as_tab_name =
                                            !this.settings_draft.use_first_line_as_tab_name;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_vertical"),
                                toggle_switch(
                                    "set-tab-vertical",
                                    tab_vertical,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_vertical =
                                            !this.settings_draft.tab_vertical;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_hide"),
                                toggle_switch(
                                    "set-tab-hide",
                                    tab_hide,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_hide =
                                            !this.settings_draft.tab_hide;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_quit_on_empty"),
                                toggle_switch(
                                    "set-tab-quit-empty",
                                    tab_quit_empty,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_quit_on_empty =
                                            !this.settings_draft.tab_quit_on_empty;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.tab_compact_label_len"),
                                stepper(
                                    tab_compact_len.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_compact_label_len = this
                                            .settings_draft
                                            .tab_compact_label_len
                                            .saturating_sub(8);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.tab_compact_label_len =
                                            (this.settings_draft.tab_compact_label_len + 8)
                                                .min(256);
                                        cx.notify();
                                    }),
                                    "set-tab-len-dec",
                                    "set-tab-len-inc",
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.new_docs")))
                            .child(settings_row(
                                self.loc.get("settings.default_eol"),
                                div().flex().items_center().gap(px(4.0)).children(eol_chips),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.default_encoding"),
                                picker_button(
                                    default_encoding.label().to_string(),
                                    "set-enc-pick",
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_picker = SettingsPicker::Encoding;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.default_language"),
                                picker_button(
                                    language_label,
                                    "set-lang-pick",
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_picker = SettingsPicker::Language;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.recent_files")))
                            .child(settings_row(
                                self.loc.get("settings.recent_in_submenu"),
                                toggle_switch(
                                    "set-recent-submenu",
                                    recent_in_submenu,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.recent_files_in_submenu =
                                            !this.settings_draft.recent_files_in_submenu;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.check_history"),
                                toggle_switch(
                                    "set-check-history",
                                    check_history,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.check_history_files =
                                            !this.settings_draft.check_history_files;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.recent_display"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        (-1i32, "recent.full_path"),
                                        (0, "recent.file_name"),
                                        (1, "recent.custom"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (mode, key))| {
                                        let selected = match mode {
                                            -1 => recent_custom_len < 0,
                                            0 => recent_custom_len == 0,
                                            _ => recent_custom_len > 0,
                                        };
                                        toggle_chip(
                                            self.loc.get(key).to_string(),
                                            ("set-recent-mode", i),
                                            selected,
                                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                this.settings_draft.recent_file_custom_length =
                                                    if mode < 0 {
                                                        -1
                                                    } else if mode == 0 {
                                                        0
                                                    } else if this
                                                        .settings_draft
                                                        .recent_file_custom_length
                                                        <= 0
                                                    {
                                                        40
                                                    } else {
                                                        this.settings_draft
                                                            .recent_file_custom_length
                                                    };
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.recent_custom_len"),
                                stepper(
                                    if recent_custom_len > 0 {
                                        recent_custom_len.to_string()
                                    } else {
                                        "-".to_string()
                                    },
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let current = this.settings_draft.recent_file_custom_length;
                                        this.settings_draft.recent_file_custom_length =
                                            if current <= 0 {
                                                40
                                            } else {
                                                (current - 5).max(1)
                                            };
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let current = this.settings_draft.recent_file_custom_length;
                                        this.settings_draft.recent_file_custom_length =
                                            if current < 0 {
                                                0
                                            } else if current == 0 {
                                                40
                                            } else {
                                                (current + 5).min(259)
                                            };
                                        cx.notify();
                                    }),
                                    "set-recent-len-dec",
                                    "set-recent-len-inc",
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.print")))
                            .child(settings_row(
                                self.loc.get("print.paper"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    npp_core::pdf::PaperSize::all().iter().enumerate().map(
                                        |(i, paper)| {
                                            let paper = *paper;
                                            toggle_chip(
                                                paper.label().to_string(),
                                                ("set-print-paper", i),
                                                print_paper == paper,
                                                cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                    this.settings_draft.print_settings.paper =
                                                        paper;
                                                    cx.notify();
                                                }),
                                            )
                                        },
                                    ),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("print.font_size"),
                                stepper(
                                    print_font_size.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let ps = &mut this.settings_draft.print_settings;
                                        ps.font_size = (ps.font_size - 1).max(6);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let ps = &mut this.settings_draft.print_settings;
                                        ps.font_size = (ps.font_size + 1).min(24);
                                        cx.notify();
                                    }),
                                    "set-pref-print-font-dec",
                                    "set-pref-print-font-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("print.margin"),
                                stepper(
                                    print_margin.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let ps = &mut this.settings_draft.print_settings;
                                        let m = (ps.margin_top - 5).max(10);
                                        ps.margin_top = m;
                                        ps.margin_bottom = m;
                                        ps.margin_left = m;
                                        ps.margin_right = m;
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let ps = &mut this.settings_draft.print_settings;
                                        let m = (ps.margin_top + 5).min(150);
                                        ps.margin_top = m;
                                        ps.margin_bottom = m;
                                        ps.margin_left = m;
                                        ps.margin_right = m;
                                        cx.notify();
                                    }),
                                    "set-pref-print-margin-dec",
                                    "set-pref-print-margin-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("print.line_numbers"),
                                toggle_switch(
                                    "set-pref-print-linenumbers",
                                    print_line_numbers,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let ps = &mut this.settings_draft.print_settings;
                                        ps.line_numbers = !ps.line_numbers;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("print.form_feed"),
                                toggle_switch(
                                    "set-pref-print-formfeed",
                                    print_form_feed,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        let ps = &mut this.settings_draft.print_settings;
                                        ps.form_feed_page_break = !ps.form_feed_page_break;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_section(self.loc.get("section.misc")))
                            .child(settings_row(
                                self.loc.get("settings.detect_encoding"),
                                toggle_switch(
                                    "set-detect",
                                    detect_encoding,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.detect_encoding =
                                            !this.settings_draft.detect_encoding;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion_source"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        (
                                            npp_core::config::AutoCompletionSource::Function,
                                            "auto.source.function",
                                        ),
                                        (
                                            npp_core::config::AutoCompletionSource::Word,
                                            "auto.source.word",
                                        ),
                                        (
                                            npp_core::config::AutoCompletionSource::Both,
                                            "auto.source.both",
                                        ),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(
                                        |(i, (source, key))| {
                                            toggle_chip(
                                                self.loc.get(key).to_string(),
                                                ("set-ac-source", i),
                                                completion_source == source,
                                                cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                    this.settings_draft.auto_completion_source =
                                                        source;
                                                    cx.notify();
                                                }),
                                            )
                                        },
                                    ),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion_enter_confirm"),
                                toggle_switch(
                                    "set-ac-enter",
                                    completion_enter,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion_enter_confirm =
                                            !this.settings_draft.auto_completion_enter_confirm;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion_ignore_numbers"),
                                toggle_switch(
                                    "set-ac-ignore-numbers",
                                    completion_ignore_numbers,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion_ignore_numbers =
                                            !this.settings_draft.auto_completion_ignore_numbers;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion_tab_confirm"),
                                toggle_switch(
                                    "set-ac-tab-confirm",
                                    completion_tab_confirm,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion_tab_confirm =
                                            !this.settings_draft.auto_completion_tab_confirm;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion_brief"),
                                toggle_switch(
                                    "set-ac-brief",
                                    completion_brief,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion_brief =
                                            !this.settings_draft.auto_completion_brief;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion_func_params"),
                                toggle_switch(
                                    "set-ac-func-params",
                                    completion_func_params,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion_func_params =
                                            !this.settings_draft.auto_completion_func_params;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_completion_min_chars"),
                                stepper(
                                    auto_completion_min.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion_min_chars = this
                                            .settings_draft
                                            .auto_completion_min_chars
                                            .saturating_sub(1)
                                            .max(1);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_completion_min_chars =
                                            (this.settings_draft.auto_completion_min_chars + 1)
                                                .min(9);
                                        cx.notify();
                                    }),
                                    "set-ac-min-dec",
                                    "set-ac-min-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_close_parens"),
                                toggle_switch(
                                    "set-autoclose-parens",
                                    auto_close_parens,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_close_parentheses =
                                            !this.settings_draft.auto_close_parentheses;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_close_square"),
                                toggle_switch(
                                    "set-autoclose-square",
                                    auto_close_square,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_close_square_brackets =
                                            !this.settings_draft.auto_close_square_brackets;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_close_braces"),
                                toggle_switch(
                                    "set-autoclose-braces",
                                    auto_close_braces,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_close_braces =
                                            !this.settings_draft.auto_close_braces;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.backup_on_save"),
                                toggle_switch(
                                    "set-backup-save",
                                    backup_on_save,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.backup_on_save =
                                            !this.settings_draft.backup_on_save;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.backup_verbose"),
                                toggle_switch(
                                    "set-backup-verbose",
                                    backup_verbose,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.backup_verbose =
                                            !this.settings_draft.backup_verbose;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.backup_use_custom_dir"),
                                toggle_switch(
                                    "set-backup-custom-dir",
                                    backup_use_custom_dir,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.backup_use_custom_dir =
                                            !this.settings_draft.backup_use_custom_dir;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.backup_dir"),
                                div()
                                    .w(px(280.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.settings_backup_dir_input.clone()),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_save"),
                                toggle_switch(
                                    "set-autosave",
                                    auto_save,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_save =
                                            !this.settings_draft.auto_save;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.spell_check"),
                                toggle_switch(
                                    "set-spellcheck",
                                    spell_check,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.spell_check =
                                            !this.settings_draft.spell_check;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_close"),
                                toggle_switch(
                                    "set-autoclose",
                                    self.settings_draft.auto_close_brackets,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_close_brackets =
                                            !this.settings_draft.auto_close_brackets;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.auto_save_interval"),
                                stepper(
                                    auto_save_secs.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_save_interval_secs = this
                                            .settings_draft
                                            .auto_save_interval_secs
                                            .saturating_sub(5)
                                            .max(5);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.auto_save_interval_secs =
                                            (this.settings_draft.auto_save_interval_secs + 5)
                                                .min(3600);
                                        cx.notify();
                                    }),
                                    "set-autosave-dec",
                                    "set-autosave-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.remember_session"),
                                toggle_switch(
                                    "set-session",
                                    remember_last_session,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.remember_last_session =
                                            !this.settings_draft.remember_last_session;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.max_recent"),
                                stepper(
                                    max_recent_files.to_string(),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.max_recent_files =
                                            this.settings_draft.max_recent_files.saturating_sub(1);
                                        cx.notify();
                                    }),
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.max_recent_files =
                                            (this.settings_draft.max_recent_files + 1).min(30);
                                        cx.notify();
                                    }),
                                    "set-recent-dec",
                                    "set-recent-inc",
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.multi_instance"),
                                toggle_switch(
                                    "set-multi-instance",
                                    multi_instance,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.multi_instance =
                                            !this.settings_draft.multi_instance;
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.open_save_dir"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        (
                                            npp_core::config::OpenSaveDirMode::FollowCurrent,
                                            "opensave.follow_current",
                                        ),
                                        (
                                            npp_core::config::OpenSaveDirMode::RememberLast,
                                            "opensave.remember_last",
                                        ),
                                        (
                                            npp_core::config::OpenSaveDirMode::UserDefined,
                                            "opensave.user_defined",
                                        ),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (mode, key))| {
                                        toggle_chip(
                                            self.loc.get(key).to_string(),
                                            ("set-opensave-mode", i),
                                            open_save_dir == mode,
                                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                this.settings_draft.open_save_dir = mode;
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.default_dir"),
                                div()
                                    .w(px(240.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.settings_dir_input.clone()),
                            ))
                            .child(settings_section(self.loc.get("section.logging")))
                            .child(settings_row(
                                self.loc.get("settings.log_enabled"),
                                toggle_switch(
                                    "set-log-enabled",
                                    log_level != npp_core::LogLevel::Off,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| {
                                        this.settings_draft.log_level =
                                            if this.settings_draft.log_level
                                                == npp_core::LogLevel::Off
                                            {
                                                npp_core::LogLevel::Info
                                            } else {
                                                npp_core::LogLevel::Off
                                            };
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(settings_row(
                                self.loc.get("settings.log_level"),
                                div().flex().items_center().gap(px(4.0)).children(
                                    [
                                        npp_core::LogLevel::Off,
                                        npp_core::LogLevel::Error,
                                        npp_core::LogLevel::Info,
                                        npp_core::LogLevel::Debug,
                                    ]
                                    .iter()
                                    .enumerate()
                                    .map(|(i, &level)| {
                                        toggle_chip(
                                            self.loc.get(level.label_key()).to_string(),
                                            ("set-loglevel", i),
                                            log_level == level,
                                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                                this.settings_draft.log_level = level;
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .px(px(16.0))
                            .py(px(12.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.reset").to_string(),
                                "set-reset",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.reset_settings(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "set-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.cancel_settings(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.apply").to_string(),
                                "set-apply",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.apply_settings(window, cx);
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_settings_picker(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (title, items): (String, Vec<gpui::AnyElement>) = match self.settings_picker {
            SettingsPicker::Encoding => {
                let current = self.settings_draft.default_encoding;
                let mut options = vec![
                    Encoding::Ansi,
                    Encoding::Utf8,
                    Encoding::Utf8Bom,
                    Encoding::Utf16Be,
                    Encoding::Utf16Le,
                ];
                options.extend(
                    npp_core::CODE_PAGES
                        .iter()
                        .map(|info| Encoding::CodePage(info.code_page)),
                );
                options.extend(
                    npp_core::oem::OEM_PAGES
                        .iter()
                        .map(|page| Encoding::CodePage(page.code_page)),
                );
                let items = options
                    .iter()
                    .enumerate()
                    .map(|(i, &encoding)| {
                        menu_item(
                            encoding.label().to_string(),
                            encoding == current,
                            ("set-enc-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.settings_draft.default_encoding = encoding;
                                this.settings_picker = SettingsPicker::None;
                                cx.notify();
                            }),
                        )
                        .into_any_element()
                    })
                    .collect();
                (self.loc.get("settings.default_encoding").to_string(), items)
            }
            SettingsPicker::Language => {
                let current = Language::from_name(&self.settings_draft.default_language);
                let table = LanguageTable::embedded();
                let items = table
                    .all()
                    .iter()
                    .enumerate()
                    .map(|(i, def)| {
                        let language = Language::from_name(&def.name);
                        menu_item(
                            def.short_name.clone(),
                            language == current,
                            ("set-lang-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.settings_draft.default_language = language.name().to_string();
                                this.settings_picker = SettingsPicker::None;
                                cx.notify();
                            }),
                        )
                        .w(px(180.0))
                        .into_any_element()
                    })
                    .collect();
                (self.loc.get("settings.default_language").to_string(), items)
            }
            SettingsPicker::IndentLanguage => {
                let current = Language::from_name(&self.settings_indent_language);
                let table = LanguageTable::embedded();
                let items = table
                    .all()
                    .iter()
                    .enumerate()
                    .map(|(i, def)| {
                        let language = Language::from_name(&def.name);
                        menu_item(
                            def.short_name.clone(),
                            language == current,
                            ("set-indent-lang-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.settings_indent_language = language.name().to_string();
                                this.settings_picker = SettingsPicker::None;
                                cx.notify();
                            }),
                        )
                        .w(px(180.0))
                        .into_any_element()
                    })
                    .collect();
                (self.loc.get("picker.indent_language").to_string(), items)
            }
            SettingsPicker::ExcludeLanguage => {
                let current = Language::from_name(&self.settings_excluded_language);
                let table = LanguageTable::embedded();
                let items = table
                    .all()
                    .iter()
                    .enumerate()
                    .map(|(i, def)| {
                        let language = Language::from_name(&def.name);
                        menu_item(
                            def.short_name.clone(),
                            language == current,
                            ("set-excluded-lang-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.settings_excluded_language = language.name().to_string();
                                this.settings_picker = SettingsPicker::None;
                                cx.notify();
                            }),
                        )
                        .w(px(180.0))
                        .into_any_element()
                    })
                    .collect();
                (self.loc.get("picker.exclude_language").to_string(), items)
            }
            SettingsPicker::Font => {
                let current = self.settings_font_input.read(cx).value().to_string();
                let families = crate::fonts::available_families();
                let items = families
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let family = name.clone();
                        let selected = family.eq_ignore_ascii_case(&current);
                        let family_for_input = family.clone();
                        let family_for_draft = family.clone();
                        let row = menu_item(
                            family.clone(),
                            selected,
                            ("set-font-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.settings_font_input.update(cx, |input, cx| {
                                    input.set_value(family_for_input.clone(), cx);
                                });
                                this.settings_draft.font_name = family_for_draft.clone();
                                this.settings_picker = SettingsPicker::None;
                                cx.notify();
                            }),
                        );
                        // Preview each family name in its own typeface.
                        row.w_full()
                            .font(gpui::Font {
                                family: gpui::SharedString::from(name.clone()),
                                ..gpui::Font::default()
                            })
                            .into_any_element()
                    })
                    .collect();
                (self.loc.get("settings.font_family").to_string(), items)
            }
            SettingsPicker::None => (String::new(), Vec::new()),
        };

        let picker_width = match self.settings_picker {
            SettingsPicker::Language
            | SettingsPicker::IndentLanguage
            | SettingsPicker::ExcludeLanguage => 780.0,
            SettingsPicker::Font => 420.0,
            _ => 320.0,
        };
        div()
            .id("settings-picker-backdrop")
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
                this.settings_picker = SettingsPicker::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-6")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(picker_width))
                    .h(relative(0.72))
                    .max_h(px(520.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(10.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(theme::text_muted()))
                            .child(title),
                    )
                    .child(
                        div()
                            .id("settings-picker-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(if self.settings_picker == SettingsPicker::Font {
                                div()
                                    .flex()
                                    .flex_col()
                                    .w_full()
                                    .children(items)
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(2.0))
                                    .w_full()
                                    .children(items)
                                    .into_any_element()
                            }),
                    ),
            )
    }
}
