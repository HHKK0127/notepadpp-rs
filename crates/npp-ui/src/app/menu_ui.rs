//! Menu bar command dispatch and dropdown rendering.

use super::*;

impl NotepadApp {
    pub(super) fn run_menu_command(
        &mut self,
        cmd: MenuCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_open = None;
        self.recent_submenu_open = false;
        self.lang_submenu_open = None;
        let is_fif = matches!(cmd, MenuCommand::FindInFiles);
        match cmd {
            MenuCommand::New => self.on_new_tab(&NewTab, window, cx),
            MenuCommand::Open => self.on_open_file(&OpenFile, window, cx),
            MenuCommand::Save => self.on_save_file(&SaveFile, window, cx),
            MenuCommand::SaveAs => self.on_save_file_as(&SaveFileAs, window, cx),
            MenuCommand::CloseTab => self.on_close_tab(&CloseTab, window, cx),
            MenuCommand::NextTab => self.on_next_tab(&NextTab, window, cx),
            MenuCommand::PrevTab => self.on_prev_tab(&PrevTab, window, cx),
            MenuCommand::Quit => self.request_quit(window, cx),
            MenuCommand::Undo => window.dispatch_action(Box::new(editor_view::Undo), cx),
            MenuCommand::Redo => window.dispatch_action(Box::new(editor_view::Redo), cx),
            MenuCommand::Cut => window.dispatch_action(Box::new(editor_view::Cut), cx),
            MenuCommand::Copy => window.dispatch_action(Box::new(editor_view::Copy), cx),
            MenuCommand::Paste => window.dispatch_action(Box::new(editor_view::Paste), cx),
            MenuCommand::SelectAll => {
                window.dispatch_action(Box::new(editor_view::SelectAll), cx);
            }
            MenuCommand::DuplicateLine => {
                window.dispatch_action(Box::new(editor_view::DuplicateLine), cx);
            }
            MenuCommand::DeleteLine => {
                window.dispatch_action(Box::new(editor_view::DeleteLine), cx);
            }
            MenuCommand::MoveLineUp => {
                window.dispatch_action(Box::new(editor_view::MoveLineUp), cx);
            }
            MenuCommand::MoveLineDown => {
                window.dispatch_action(Box::new(editor_view::MoveLineDown), cx);
            }
            MenuCommand::Indent => window.dispatch_action(Box::new(editor_view::Tab), cx),
            MenuCommand::Unindent => window.dispatch_action(Box::new(editor_view::Unindent), cx),
            MenuCommand::Find => self.on_open_find(&OpenFind, window, cx),
            MenuCommand::Replace => self.on_open_replace(&OpenReplace, window, cx),
            MenuCommand::FindNext => self.on_find_next(&FindNext, window, cx),
            MenuCommand::FindPrev => self.on_find_prev(&FindPrev, window, cx),
            MenuCommand::GoToLine => self.on_open_goto_line(&OpenGoToLine, window, cx),
            MenuCommand::ToggleBookmark => {
                window.dispatch_action(Box::new(editor_view::ToggleBookmark), cx)
            }
            MenuCommand::NextBookmark => {
                window.dispatch_action(Box::new(editor_view::NextBookmark), cx)
            }
            MenuCommand::PrevBookmark => {
                window.dispatch_action(Box::new(editor_view::PrevBookmark), cx)
            }
            MenuCommand::ClearBookmarks => {
                window.dispatch_action(Box::new(editor_view::ClearBookmarks), cx)
            }
            MenuCommand::NextChange => {
                window.dispatch_action(Box::new(editor_view::NextChange), cx)
            }
            MenuCommand::PrevChange => {
                window.dispatch_action(Box::new(editor_view::PrevChange), cx)
            }
            MenuCommand::ClearChangeHistory => {
                window.dispatch_action(Box::new(editor_view::ClearChangeHistory), cx)
            }
            MenuCommand::DocStatistics => {
                self.stats_open = true;
                cx.notify();
            }
            MenuCommand::MarkAll => self.do_mark_all(window, cx),
            MenuCommand::ClearMarks => self.do_clear_marks(cx),
            MenuCommand::SaveMacro => self.on_open_save_macro(window, cx),
            MenuCommand::PlayMacro(index) => self.play_named_macro(index, window, cx),
            MenuCommand::ManageMacros => {
                self.macro_manage_open = true;
                cx.notify();
            }
            MenuCommand::OpenRecent(index) => {
                if let Some(path) = self.config.recent_files.get(index).cloned() {
                    self.open_path(path, cx);
                }
            }
            MenuCommand::ClearRecent => {
                self.config.recent_files.clear();
                let _ = self.config.save();
                self.status_message = Some(self.loc.get("status.recent_cleared").to_string());
                cx.notify();
            }
            MenuCommand::RecentSubmenu => {
                self.recent_submenu_open = true;
                cx.notify();
            }
            MenuCommand::LanguageGroup(letter) => {
                self.lang_submenu_open = Some(letter);
                cx.notify();
            }
            MenuCommand::UiLanguage => {
                self.ui_lang_open = true;
                cx.notify();
            }
            MenuCommand::KeyBindings => {
                self.keys_open = true;
                self.keys_selected = None;
                cx.notify();
            }
            MenuCommand::ZoomIn => window.dispatch_action(Box::new(editor_view::ZoomIn), cx),
            MenuCommand::ZoomOut => window.dispatch_action(Box::new(editor_view::ZoomOut), cx),
            MenuCommand::ZoomReset => window.dispatch_action(Box::new(editor_view::ZoomReset), cx),
            MenuCommand::ToggleTabPin => self.toggle_tab_pin(cx),
            MenuCommand::CycleTabColor => self.cycle_tab_color(cx),
            MenuCommand::Print => self.on_print(&Print, window, cx),
            MenuCommand::PrintPreview => self.preview_print(cx),
            MenuCommand::OpenWorkspace => self.on_open_workspace(window, cx),
            MenuCommand::SaveWorkspace => self.on_save_workspace(window, cx),
            MenuCommand::Run => {
                self.run_open = true;
                window.focus(&self.run_command.focus_handle(cx), cx);
            }
            MenuCommand::ActivateTab(i) => self.activate_tab(i, window, cx),
            MenuCommand::StyleConfigurator => {
                self.style_dialog_open = true;
                self.style_lexer = None;
                self.style_selected = None;
                cx.notify();
            }
            MenuCommand::OpenFolder => {
                let dialog = rfd::FileDialog::new();
                let task = super::file_dialogs::pick_folder(cx, dialog);
                cx.spawn(async move |this, cx| {
                    let Some(dir) = task.await else {
                        return;
                    };
                    let _ = this.update(cx, |this, cx| {
                        this.folder_expanded.clear();
                        this.folder_expanded.insert(dir.clone());
                        this.folder_root = Some(dir);
                        this.folder_open = true;
                        cx.notify();
                    });
                })
                .detach();
            }
            MenuCommand::ToggleFolderPanel => {
                self.folder_open = !self.folder_open;
                cx.notify();
            }
            MenuCommand::ToggleProjectPanel(index) => self.toggle_project_panel(index, cx),
            MenuCommand::RemotePanel => {
                self.remote_open = !self.remote_open;
                if self.remote_open {
                    self.remote_status.clear();
                    self.remote_reload_connections(cx);
                } else {
                    self.remote_host_key_prompt = None;
                    self.remote_connections.clear();
                    self.remote_connections_load_failed = false;
                    self.remote_clear_master_password(cx);
                }
                cx.notify();
            }
            MenuCommand::UdlManager => {
                self.udl_manager_open = true;
                self.udl_status.clear();
                self.clear_udl_form(cx);
                self.reload_udl_table(cx);
                cx.notify();
            }
            MenuCommand::CharPanel => {
                self.char_panel_open = !self.char_panel_open;
                if self.char_panel_open {
                    let h = CLIP_HISTORY.lock().unwrap_or_else(|e| e.into_inner());
                    self.clipboard_history = h.iter().cloned().collect();
                }
                cx.notify();
            }
            MenuCommand::SearchOnInternet => self.search_on_internet(cx),
            MenuCommand::InsertDateTime => self.insert_date_time(cx),
            MenuCommand::FindInFiles => {
                self.fif_open = true;
                if !self.fif_running {
                    // Keep previous results (Notepad++ Finder accumulates
                    // them unless "Purge for every search" is enabled, which
                    // is applied when the next search starts).
                    self.fif_status.clear();
                    self.fif_generation = self.fif_generation.wrapping_add(1);
                }
                let dir = self
                    .tabs
                    .get(self.active_index())
                    .and_then(|tab| tab.view.read(cx).state.path().map(|p| p.to_path_buf()))
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .map(|d| d.to_string_lossy().to_string())
                    .unwrap_or_default();
                if self.config.fill_find_dir_from_active_doc && !dir.is_empty() {
                    self.fif_dir_input
                        .update(cx, |input, cx| input.set_value(dir, cx));
                }
                window.focus(&self.fif_pattern_input.focus_handle(cx), cx);
                cx.notify();
            }
            MenuCommand::MinimizeWindow => window.minimize_window(),
            MenuCommand::MaximizeWindow => window.zoom_window(),
            MenuCommand::CloseWindow => self.request_quit(window, cx),
            MenuCommand::FullScreen => window.toggle_fullscreen(),
            MenuCommand::DistractionFree => {
                self.zen_mode = !self.zen_mode;
            }
            MenuCommand::About => {
                self.about_open = true;
                cx.notify();
            }
            MenuCommand::ToggleWordWrap => {
                if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
                    let on = !view.read(cx).word_wrap_requested();
                    view.update(cx, |v, cx| v.set_word_wrap(on, cx));
                    self.config.word_wrap = on;
                    let _ = self.config.save();
                }
            }
            MenuCommand::ToggleLineNumbers => {
                if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
                    let on = !view.read(cx).show_line_numbers();
                    view.update(cx, |v, cx| v.set_show_line_numbers(on, cx));
                    self.config.show_line_numbers = on;
                    let _ = self.config.save();
                }
            }
            MenuCommand::ToggleMarkdownPreview => {
                if let Some(view) = self.tabs.get(self.active_index()).map(|t| t.view.clone()) {
                    let on = !view.read(cx).markdown_preview();
                    view.update(cx, |v, cx| v.set_markdown_preview(on, cx));
                    self.config.show_markdown_preview = on;
                    let _ = self.config.save();
                }
            }
            MenuCommand::ToggleShowWhitespace => {
                self.config.show_whitespace = !self.config.show_whitespace;
                let (ws, eol) = (self.config.show_whitespace, self.config.show_eol);
                let views: Vec<_> = self.tabs.iter().map(|t| t.view.clone()).collect();
                for view in views {
                    view.update(cx, |v, cx| v.set_show_whitespace(ws, eol, cx));
                }
                let _ = self.config.save();
            }
            MenuCommand::ToggleShowEol => {
                self.config.show_eol = !self.config.show_eol;
                let (ws, eol) = (self.config.show_whitespace, self.config.show_eol);
                let views: Vec<_> = self.tabs.iter().map(|t| t.view.clone()).collect();
                for view in views {
                    view.update(cx, |v, cx| v.set_show_whitespace(ws, eol, cx));
                }
                let _ = self.config.save();
            }
            MenuCommand::ToggleSplit => self.toggle_split(window, cx),
            MenuCommand::ToggleOutline => self.outline_open = !self.outline_open,
            MenuCommand::ToggleDocumentMap => self.document_map_open = !self.document_map_open,
            MenuCommand::ColumnEditor => self.on_open_column_editor(&OpenColumnEditor, window, cx),
            MenuCommand::FunctionParametersHint => {
                window.dispatch_action(Box::new(editor_view::FunctionCallTip), cx);
            }
            MenuCommand::FunctionParametersPrevHint => {
                window.dispatch_action(Box::new(editor_view::FunctionCallTipPrev), cx);
            }
            MenuCommand::FunctionParametersNextHint => {
                window.dispatch_action(Box::new(editor_view::FunctionCallTipNext), cx);
            }
            MenuCommand::MacroRecord => self.macro_toggle_recording(cx),
            MenuCommand::MacroPlay => self.macro_play(window, cx),
            MenuCommand::Compare => self.on_compare(&CompareFiles, window, cx),
            MenuCommand::Plugin(plugin, command) => self.run_plugin(&plugin, &command, cx),
            MenuCommand::Settings => self.open_settings(cx),
            MenuCommand::Eol(eol) => self.apply_eol(eol, cx),
            MenuCommand::Encoding(encoding) => self.apply_encoding(encoding, cx),
            MenuCommand::Language(language) => self.apply_language(language, cx),
            MenuCommand::Disabled => {}
            MenuCommand::Separator => {}
        }
        if !is_fif {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    /// Whether a menu command should show a check mark.
    pub(super) fn menu_checked(&self, cmd: &MenuCommand, cx: &Context<Self>) -> bool {
        match cmd {
            MenuCommand::ToggleOutline => return self.outline_open,
            MenuCommand::ToggleDocumentMap => return self.document_map_open,
            MenuCommand::ToggleSplit => return self.split_open,
            MenuCommand::CharPanel => return self.char_panel_open,
            MenuCommand::ToggleTabPin => {
                return self
                    .tabs
                    .get(self.active_index())
                    .map(|t| t.pinned)
                    .unwrap_or(false);
            }
            MenuCommand::ToggleWordWrap => {
                return self
                    .tabs
                    .get(self.active_index())
                    .map(|t| t.view.read(cx).word_wrap_requested())
                    .unwrap_or(false);
            }
            MenuCommand::ToggleLineNumbers => {
                return self
                    .tabs
                    .get(self.active_index())
                    .map(|t| t.view.read(cx).show_line_numbers())
                    .unwrap_or(false);
            }
            MenuCommand::ToggleShowWhitespace => return self.config.show_whitespace,
            MenuCommand::ToggleShowEol => return self.config.show_eol,
            MenuCommand::ToggleMarkdownPreview => {
                return self
                    .tabs
                    .get(self.active_index())
                    .map(|t| t.view.read(cx).markdown_preview())
                    .unwrap_or(false);
            }
            _ => {}
        }
        let Some(tab) = self.tabs.get(self.active_index()) else {
            return false;
        };
        let view = tab.view.read(cx);
        match cmd {
            MenuCommand::Eol(e) => view.state.eol() == *e,
            MenuCommand::Encoding(enc) => view.state.encoding() == *enc,
            MenuCommand::Language(lang) => view.state.language() == *lang,
            _ => false,
        }
    }

    pub(super) fn render_menu_dropdown(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        type Row = (MenuCommand, String, &'static str);
        let rows: Vec<Row> = match index {
            0 => {
                let mut items = vec![
                    (
                        MenuCommand::New,
                        self.loc.get("menu.new").to_string(),
                        "Ctrl+N",
                    ),
                    (
                        MenuCommand::Open,
                        self.loc.get("menu.open").to_string(),
                        "Ctrl+O",
                    ),
                    (
                        MenuCommand::Save,
                        self.loc.get("menu.save").to_string(),
                        "Ctrl+S",
                    ),
                    (
                        MenuCommand::SaveAs,
                        self.loc.get("menu.save_as").to_string(),
                        "Ctrl+Shift+S",
                    ),
                    (
                        MenuCommand::Print,
                        self.loc.get("menu.print").to_string(),
                        "Ctrl+P",
                    ),
                    (
                        MenuCommand::PrintPreview,
                        self.loc.get("menu.print_preview").to_string(),
                        "",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                    (
                        MenuCommand::OpenWorkspace,
                        self.loc.get("menu.open_workspace").to_string(),
                        "",
                    ),
                    (
                        MenuCommand::SaveWorkspace,
                        self.loc.get("menu.save_workspace").to_string(),
                        "",
                    ),
                    (
                        MenuCommand::CloseTab,
                        self.loc.get("menu.close_tab").to_string(),
                        "Ctrl+W",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                    (
                        MenuCommand::Quit,
                        self.loc.get("menu.exit").to_string(),
                        "Ctrl+Q",
                    ),
                ];
                let recent_entries: Vec<(usize, String)> = self
                    .config
                    .recent_files
                    .iter()
                    .enumerate()
                    .take(self.config.max_recent_files.min(30))
                    .filter(|(_, path)| !self.config.check_history_files || path.exists())
                    .map(|(i, path)| {
                        (
                            i,
                            format_recent_file(path, self.config.recent_file_custom_length),
                        )
                    })
                    .collect();
                if !recent_entries.is_empty() {
                    if self.config.recent_files_in_submenu {
                        items.push((
                            MenuCommand::RecentSubmenu,
                            format!("{} ▸", self.loc.get("menu.recent_files")),
                            "",
                        ));
                    } else {
                        items.push((
                            MenuCommand::Disabled,
                            self.loc.get("menu.recent_files").to_string(),
                            "",
                        ));
                        for (i, name) in recent_entries {
                            items.push((MenuCommand::OpenRecent(i), name, ""));
                        }
                        items.push((
                            MenuCommand::ClearRecent,
                            self.loc.get("menu.clear_recent").to_string(),
                            "",
                        ));
                    }
                }
                items
            }
            1 => vec![
                (
                    MenuCommand::Undo,
                    self.loc.get("menu.undo").to_string(),
                    "Ctrl+Z",
                ),
                (
                    MenuCommand::Redo,
                    self.loc.get("menu.redo").to_string(),
                    "Ctrl+Y",
                ),
                (
                    MenuCommand::Cut,
                    self.loc.get("menu.cut").to_string(),
                    "Ctrl+X",
                ),
                (
                    MenuCommand::Copy,
                    self.loc.get("menu.copy").to_string(),
                    "Ctrl+C",
                ),
                (
                    MenuCommand::Paste,
                    self.loc.get("menu.paste").to_string(),
                    "Ctrl+V",
                ),
                (
                    MenuCommand::SelectAll,
                    self.loc.get("menu.select_all").to_string(),
                    "Ctrl+A",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::DuplicateLine,
                    self.loc.get("menu.duplicate_line").to_string(),
                    "Ctrl+D",
                ),
                (
                    MenuCommand::DeleteLine,
                    self.loc.get("menu.delete_line").to_string(),
                    "Ctrl+L",
                ),
                (
                    MenuCommand::MoveLineUp,
                    self.loc.get("menu.move_line_up").to_string(),
                    "Ctrl+Shift+Up",
                ),
                (
                    MenuCommand::MoveLineDown,
                    self.loc.get("menu.move_line_down").to_string(),
                    "Ctrl+Shift+Down",
                ),
                (
                    MenuCommand::Indent,
                    self.loc.get("menu.indent").to_string(),
                    "Tab",
                ),
                (
                    MenuCommand::Unindent,
                    self.loc.get("menu.unindent").to_string(),
                    "Shift+Tab",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::Eol(Eol::Lf),
                    self.loc.get("menu.eol_lf").to_string(),
                    "",
                ),
                (
                    MenuCommand::Eol(Eol::CrLf),
                    self.loc.get("menu.eol_crlf").to_string(),
                    "",
                ),
                (
                    MenuCommand::Eol(Eol::Cr),
                    self.loc.get("menu.eol_cr").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::InsertDateTime,
                    self.loc.get("menu.insert_datetime").to_string(),
                    "",
                ),
                (
                    MenuCommand::ColumnEditor,
                    self.loc.get("menu.column_editor").to_string(),
                    "Alt+C",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::FunctionParametersHint,
                    self.loc.get("menu.function_params_hint").to_string(),
                    "Ctrl+Shift+Space",
                ),
                (
                    MenuCommand::FunctionParametersPrevHint,
                    self.loc.get("menu.function_params_prev").to_string(),
                    "Alt+Up",
                ),
                (
                    MenuCommand::FunctionParametersNextHint,
                    self.loc.get("menu.function_params_next").to_string(),
                    "Alt+Down",
                ),
            ],
            2 => vec![
                (
                    MenuCommand::Find,
                    self.loc.get("menu.find").to_string(),
                    "Ctrl+F",
                ),
                (
                    MenuCommand::Replace,
                    self.loc.get("menu.replace").to_string(),
                    "Ctrl+H",
                ),
                (
                    MenuCommand::FindNext,
                    self.loc.get("menu.find_next").to_string(),
                    "F3",
                ),
                (
                    MenuCommand::FindPrev,
                    self.loc.get("menu.find_prev").to_string(),
                    "Shift+F3",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::FindInFiles,
                    self.loc.get("menu.find_in_files").to_string(),
                    "Ctrl+Shift+F",
                ),
                (
                    MenuCommand::SearchOnInternet,
                    self.loc.get("menu.search_internet").to_string(),
                    "",
                ),
                (
                    MenuCommand::GoToLine,
                    self.loc.get("menu.goto").to_string(),
                    "Ctrl+G",
                ),
                (
                    MenuCommand::ToggleBookmark,
                    self.loc.get("menu.toggle_bookmark").to_string(),
                    "Ctrl+F2",
                ),
                (
                    MenuCommand::NextBookmark,
                    self.loc.get("menu.next_bookmark").to_string(),
                    "F2",
                ),
                (
                    MenuCommand::PrevBookmark,
                    self.loc.get("menu.prev_bookmark").to_string(),
                    "Shift+F2",
                ),
                (
                    MenuCommand::ClearBookmarks,
                    self.loc.get("menu.clear_bookmarks").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::NextChange,
                    self.loc.get("menu.next_change").to_string(),
                    "",
                ),
                (
                    MenuCommand::PrevChange,
                    self.loc.get("menu.prev_change").to_string(),
                    "",
                ),
                (
                    MenuCommand::ClearChangeHistory,
                    self.loc.get("menu.clear_change_history").to_string(),
                    "",
                ),
                (
                    MenuCommand::MarkAll,
                    self.loc.get("menu.mark_all").to_string(),
                    "",
                ),
                (
                    MenuCommand::ClearMarks,
                    self.loc.get("menu.clear_marks").to_string(),
                    "",
                ),
            ],
            3 => vec![
                (
                    MenuCommand::OpenFolder,
                    self.loc.get("menu.open_folder").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleFolderPanel,
                    self.loc.get("menu.folder_panel").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleProjectPanel(0),
                    self.loc.get("menu.project_panel_1").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleProjectPanel(1),
                    self.loc.get("menu.project_panel_2").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleProjectPanel(2),
                    self.loc.get("menu.project_panel_3").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::FullScreen,
                    self.loc.get("menu.full_screen").to_string(),
                    "F11",
                ),
                (
                    MenuCommand::DistractionFree,
                    self.loc.get("menu.distraction_free").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ToggleWordWrap,
                    self.loc.get("menu.word_wrap").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleLineNumbers,
                    self.loc.get("menu.line_numbers").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleShowWhitespace,
                    self.loc.get("menu.show_whitespace").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleShowEol,
                    self.loc.get("menu.show_eol").to_string(),
                    "",
                ),
                (
                    MenuCommand::ToggleMarkdownPreview,
                    self.loc.get("menu.markdown_preview").to_string(),
                    "Alt+P",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ToggleSplit,
                    self.loc.get("menu.split").to_string(),
                    "Ctrl+\\",
                ),
                (
                    MenuCommand::ToggleOutline,
                    self.loc.get("menu.function_list").to_string(),
                    "Ctrl+Shift+O",
                ),
                (
                    MenuCommand::ToggleDocumentMap,
                    self.loc.get("menu.document_map").to_string(),
                    "Ctrl+Shift+M",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ZoomIn,
                    self.loc.get("menu.zoom_in").to_string(),
                    "Ctrl+=",
                ),
                (
                    MenuCommand::ZoomOut,
                    self.loc.get("menu.zoom_out").to_string(),
                    "Ctrl+-",
                ),
                (
                    MenuCommand::ZoomReset,
                    self.loc.get("menu.zoom_reset").to_string(),
                    "Ctrl+0",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::ToggleTabPin,
                    self.loc.get("menu.tab_pin").to_string(),
                    "",
                ),
                (
                    MenuCommand::CycleTabColor,
                    self.loc.get("menu.tab_color").to_string(),
                    "",
                ),
            ],
            4 => {
                let mut v: Vec<Row> = vec![
                    (MenuCommand::Encoding(Encoding::Ansi), "ANSI".into(), ""),
                    (MenuCommand::Encoding(Encoding::Utf8), "UTF-8".into(), ""),
                    (
                        MenuCommand::Encoding(Encoding::Utf8Bom),
                        "UTF-8-BOM".into(),
                        "",
                    ),
                    (
                        MenuCommand::Encoding(Encoding::Utf16Be),
                        "UTF-16 BE BOM".into(),
                        "",
                    ),
                    (
                        MenuCommand::Encoding(Encoding::Utf16Le),
                        "UTF-16 LE BOM".into(),
                        "",
                    ),
                ];
                v.extend(npp_core::CODE_PAGES.iter().map(|info| {
                    (
                        MenuCommand::Encoding(Encoding::CodePage(info.code_page)),
                        info.label.to_string(),
                        "",
                    )
                }));
                v.extend(npp_core::oem::OEM_PAGES.iter().map(|page| {
                    (
                        MenuCommand::Encoding(Encoding::CodePage(page.code_page)),
                        page.label.to_string(),
                        "",
                    )
                }));
                v
            }
            5 => {
                let excluded = &self.config.excluded_languages;
                let mut v: Vec<Row> = if self.config.language_menu_compact {
                    language_groups(excluded)
                        .into_iter()
                        .map(|(letter, _)| {
                            (
                                MenuCommand::LanguageGroup(letter),
                                format!("{letter} \u{25B8}"),
                                "",
                            )
                        })
                        .collect()
                } else {
                    LanguageTable::embedded()
                        .all()
                        .iter()
                        .filter(|def| !excluded.iter().any(|name| name == &def.name))
                        .map(|def| {
                            (
                                MenuCommand::Language(Language::from_name(&def.name)),
                                def.long_name.clone(),
                                "",
                            )
                        })
                        .collect()
                };
                v.push((MenuCommand::Separator, String::new(), ""));
                v.push((
                    MenuCommand::UdlManager,
                    self.loc.get("menu.define_language").to_string(),
                    "",
                ));
                v
            }
            6 => vec![
                (
                    MenuCommand::Settings,
                    self.loc.get("menu.settings_item").to_string(),
                    "Ctrl+,",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::UiLanguage,
                    self.loc.get("menu.ui_language").to_string(),
                    "",
                ),
                (
                    MenuCommand::KeyBindings,
                    self.loc.get("menu.key_bindings").to_string(),
                    "",
                ),
                (
                    MenuCommand::StyleConfigurator,
                    self.loc.get("menu.style_configurator").to_string(),
                    "",
                ),
                (MenuCommand::Separator, String::new(), ""),
                (
                    MenuCommand::DocStatistics,
                    self.loc.get("menu.doc_statistics").to_string(),
                    "",
                ),
            ],
            9 => vec![(
                MenuCommand::Run,
                self.loc.get("menu.run_item").to_string(),
                "F5",
            )],
            10 => {
                let mut items: Vec<Row> = Vec::new();
                // Group built-in plugins by name
                let mut by_plugin: std::collections::BTreeMap<String, Vec<(String, String)>> =
                    std::collections::BTreeMap::new();
                for (plugin, command, label) in self.plugins.commands() {
                    by_plugin
                        .entry(plugin.clone())
                        .or_default()
                        .push((command, label));
                }
                for (i, (plugin, cmds)) in by_plugin.iter().enumerate() {
                    if i > 0 {
                        items.push((MenuCommand::Separator, String::new(), ""));
                    }
                    items.push((MenuCommand::Disabled, plugin.clone(), ""));
                    for (cmd, label) in cmds {
                        items.push((
                            MenuCommand::Plugin(plugin.clone(), cmd.clone()),
                            format!("  {label}"),
                            "",
                        ));
                    }
                }
                // Dynamic plugins
                let mut dyn_by_plugin: std::collections::BTreeMap<String, Vec<(String, String)>> =
                    std::collections::BTreeMap::new();
                for (plugin, command, label) in self.dynamic_plugins.commands() {
                    dyn_by_plugin
                        .entry(plugin)
                        .or_default()
                        .push((command, label));
                }
                if !by_plugin.is_empty() && !dyn_by_plugin.is_empty() {
                    items.push((MenuCommand::Separator, String::new(), ""));
                }
                for (plugin, cmds) in &dyn_by_plugin {
                    items.push((MenuCommand::Disabled, plugin.clone(), ""));
                    for (cmd, label) in cmds {
                        items.push((
                            MenuCommand::Plugin(plugin.clone(), cmd.clone()),
                            format!("  {label}"),
                            "",
                        ));
                    }
                }
                if items.is_empty() {
                    items.push((
                        MenuCommand::Disabled,
                        self.loc.get("menu.not_implemented").to_string(),
                        "",
                    ));
                }
                items
            }
            8 => {
                let mut items = vec![
                    (
                        MenuCommand::MacroRecord,
                        self.loc.get("menu.macro_record").to_string(),
                        "Ctrl+Shift+R",
                    ),
                    (
                        MenuCommand::MacroPlay,
                        self.loc.get("menu.macro_play").to_string(),
                        "Ctrl+Shift+P",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                    (
                        MenuCommand::SaveMacro,
                        self.loc.get("menu.macro_save").to_string(),
                        "",
                    ),
                ];
                for (i, mac) in self.macros.iter().enumerate() {
                    items.push((MenuCommand::PlayMacro(i), mac.name.clone(), ""));
                }
                if !self.macros.is_empty() {
                    items.push((
                        MenuCommand::ManageMacros,
                        self.loc.get("menu.macro_manage").to_string(),
                        "",
                    ));
                }
                items
            }
            11 => {
                let maximize_label = if window.is_maximized() {
                    self.loc.get("menu.restore").to_string()
                } else {
                    self.loc.get("menu.maximize").to_string()
                };
                let mut items: Vec<Row> = vec![
                    (
                        MenuCommand::MinimizeWindow,
                        self.loc.get("menu.minimize").to_string(),
                        "",
                    ),
                    (MenuCommand::MaximizeWindow, maximize_label, ""),
                    (
                        MenuCommand::CloseWindow,
                        self.loc.get("menu.close_window").to_string(),
                        "",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                    (
                        MenuCommand::NextTab,
                        self.loc.get("menu.next_tab").to_string(),
                        "Ctrl+Tab",
                    ),
                    (
                        MenuCommand::PrevTab,
                        self.loc.get("menu.prev_tab").to_string(),
                        "Ctrl+Shift+Tab",
                    ),
                    (
                        MenuCommand::CloseTab,
                        self.loc.get("menu.close_tab").to_string(),
                        "Ctrl+W",
                    ),
                    (MenuCommand::Separator, String::new(), ""),
                ];
                for (i, tab) in self.tabs.iter().enumerate() {
                    let (name, dirty) = {
                        let v = tab.view.read(cx);
                        (
                            v.state.file_name().unwrap_or_else(|| {
                                tab.custom_title.clone().unwrap_or_else(|| {
                                    format!("{} {}", self.loc.get("tab.new"), tab.untitled_id)
                                })
                            }),
                            v.state.is_dirty(),
                        )
                    };
                    let pin = if tab.pinned { "◆ " } else { "" };
                    let dot = if dirty { " ●" } else { "" };
                    items.push((MenuCommand::ActivateTab(i), format!("{pin}{name}{dot}"), ""));
                }
                items
            }
            12 => vec![
                (
                    MenuCommand::About,
                    self.loc.get("menu.about").to_string(),
                    "",
                ),
                (
                    MenuCommand::Disabled,
                    self.loc.get("menu.porting_plan").to_string(),
                    "",
                ),
            ],
            _ => vec![(
                MenuCommand::Disabled,
                self.loc.get("menu.not_implemented").to_string(),
                "",
            )],
        };
        let rows = if index == 7 {
            vec![(
                MenuCommand::Compare,
                self.loc.get("menu.compare").to_string(),
                "Alt+D",
            )]
        } else {
            rows
        };

        let recent_row_index = rows
            .iter()
            .position(|(cmd, ..)| *cmd == MenuCommand::RecentSubmenu);
        let show_recent_submenu = index == 0
            && self.config.recent_files_in_submenu
            && self.recent_submenu_open
            && recent_row_index.is_some();
        let lang_row_index = self.lang_submenu_open.and_then(|letter| {
            rows.iter()
                .position(|(cmd, ..)| *cmd == MenuCommand::LanguageGroup(letter))
        });
        let show_lang_submenu =
            index == 5 && self.config.language_menu_compact && lang_row_index.is_some();
        let file_submenu_mode = index == 0 && self.config.recent_files_in_submenu;
        let lang_submenu_mode = index == 5 && self.config.language_menu_compact;
        let items: Vec<gpui::AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(i, (cmd, label, shortcut))| {
                if *cmd == MenuCommand::Separator {
                    return div()
                        .w_full()
                        .h(px(1.0))
                        .my(px(3.0))
                        .bg(rgb(theme::chrome_border()))
                        .into_any_element();
                }
                let disabled = *cmd == MenuCommand::Disabled;
                let checked = self.menu_checked(cmd, cx);
                let fg = if disabled {
                    theme::text_muted()
                } else {
                    theme::text()
                };
                let is_parent_row = *cmd == MenuCommand::RecentSubmenu;
                let lang_group = match *cmd {
                    MenuCommand::LanguageGroup(letter) => Some(letter),
                    _ => None,
                };
                let cmd = cmd.clone();
                let label = label.clone();
                let shortcut = *shortcut;
                let row = div()
                    .id(("menu-item", index * 100 + i))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .h(px(22.0))
                    .rounded_md()
                    .text_color(rgb(fg))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if is_parent_row {
                            this.recent_submenu_open = true;
                            cx.notify();
                        } else if let Some(letter) = lang_group {
                            this.lang_submenu_open = Some(letter);
                            cx.notify();
                        } else if cmd != MenuCommand::Disabled {
                            this.run_menu_command(cmd.clone(), window, cx);
                        }
                    }))
                    .child(div().w(px(12.0)).flex_shrink_0().child(if checked {
                        "✓"
                    } else {
                        ""
                    }))
                    .child(
                        crate::components::Label::new(label)
                            .color(fg)
                            .flex_1()
                            .truncate(),
                    )
                    .children(
                        (!shortcut.is_empty())
                            .then(|| crate::components::KeybindingHint::new(shortcut)),
                    );
                if file_submenu_mode {
                    let is_parent = is_parent_row;
                    let row =
                        row.on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _w, cx| {
                            if this.recent_submenu_open != is_parent {
                                this.recent_submenu_open = is_parent;
                                cx.notify();
                            }
                        }));
                    row.into_any_element()
                } else if lang_submenu_mode {
                    let row =
                        row.on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _w, cx| {
                            if this.lang_submenu_open != lang_group {
                                this.lang_submenu_open = lang_group;
                                cx.notify();
                            }
                        }));
                    row.into_any_element()
                } else {
                    row.into_any_element()
                }
            })
            .collect();

        let labels: Vec<&str> = MENU_KEYS.iter().map(|k| self.loc.get(k)).collect();
        let menu_left = menu_x(index, &labels);
        let popup = div()
            .id("menu-dropdown")
            .w(px(240.0))
            .max_h(px(560.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(4.0))
            .rounded_md()
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .occlude()
            .children(items);
        let submenu = if show_recent_submenu {
            let mut sub_items: Vec<gpui::AnyElement> = Vec::new();
            let recent_entries: Vec<(usize, String)> = self
                .config
                .recent_files
                .iter()
                .enumerate()
                .take(self.config.max_recent_files.min(30))
                .filter(|(_, path)| !self.config.check_history_files || path.exists())
                .map(|(i, path)| {
                    (
                        i,
                        format_recent_file(path, self.config.recent_file_custom_length),
                    )
                })
                .collect();
            for (entry_i, (file_index, name)) in recent_entries.into_iter().enumerate() {
                sub_items.push(
                    div()
                        .id(("recent-file-item", entry_i))
                        .w_full()
                        .flex()
                        .items_center()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.run_menu_command(MenuCommand::OpenRecent(file_index), window, cx);
                        }))
                        .child(
                            crate::components::Label::new(name)
                                .color(theme::text())
                                .flex_1()
                                .truncate(),
                        )
                        .into_any_element(),
                );
            }
            sub_items.push(
                div()
                    .w_full()
                    .h(px(1.0))
                    .my(px(3.0))
                    .bg(rgb(theme::chrome_border()))
                    .into_any_element(),
            );
            sub_items.push(
                div()
                    .id("recent-clear-item")
                    .w_full()
                    .flex()
                    .items_center()
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.run_menu_command(MenuCommand::ClearRecent, window, cx);
                    }))
                    .child(
                        crate::components::Label::new(self.loc.get("menu.clear_recent"))
                            .color(theme::text())
                            .flex_1()
                            .truncate(),
                    )
                    .into_any_element(),
            );
            let offset = 4.0
                + rows[..recent_row_index.unwrap_or(0)]
                    .iter()
                    .map(|(cmd, ..)| {
                        if *cmd == MenuCommand::Separator {
                            7.0
                        } else {
                            22.0
                        }
                    })
                    .sum::<f32>();
            Some(
                div()
                    .id("recent-submenu")
                    .absolute()
                    .top(px(offset))
                    .left(px(244.0))
                    .min_w(px(240.0))
                    .max_h(px(420.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .p(px(4.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .occlude()
                    .children(sub_items),
            )
        } else if show_lang_submenu {
            let letter = self.lang_submenu_open.unwrap_or('A');
            let entries = language_groups(&self.config.excluded_languages)
                .into_iter()
                .find(|(group, _)| *group == letter)
                .map(|(_, entries)| entries)
                .unwrap_or_default();
            let sub_items: Vec<gpui::AnyElement> = entries
                .into_iter()
                .enumerate()
                .map(|(entry_i, (model, label))| {
                    div()
                        .id(("lang-file-item", entry_i))
                        .w_full()
                        .flex()
                        .items_center()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.run_menu_command(
                                MenuCommand::Language(Language::from_name(&model)),
                                window,
                                cx,
                            );
                        }))
                        .child(
                            crate::components::Label::new(label)
                                .color(theme::text())
                                .flex_1()
                                .truncate(),
                        )
                        .into_any_element()
                })
                .collect();
            let offset = 4.0
                + rows[..lang_row_index.unwrap_or(0)]
                    .iter()
                    .map(|(cmd, ..)| {
                        if *cmd == MenuCommand::Separator {
                            7.0
                        } else {
                            22.0
                        }
                    })
                    .sum::<f32>();
            Some(
                div()
                    .id("lang-submenu")
                    .absolute()
                    .top(px(offset))
                    .left(px(244.0))
                    .min_w(px(240.0))
                    .max_h(px(420.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .p(px(4.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .occlude()
                    .children(sub_items),
            )
        } else {
            None
        };
        div()
            .absolute()
            .top(px(28.0))
            .left(px(menu_left))
            .child(popup)
            .children(submenu)
    }
}

/// Group visible languages by the uppercase first letter of their short name,
/// matching Notepad++'s compact Language menu (`LangMenuItem::operator<`).
fn language_groups(excluded: &[String]) -> Vec<(char, Vec<(String, String)>)> {
    let mut groups: std::collections::BTreeMap<char, Vec<(String, String)>> =
        std::collections::BTreeMap::new();
    for def in LanguageTable::embedded().all() {
        if excluded.iter().any(|name| name == &def.name) {
            continue;
        }
        let label = def.short_name.clone();
        let letter = label
            .chars()
            .next()
            .and_then(|ch| ch.to_uppercase().next())
            .unwrap_or('#');
        groups
            .entry(letter)
            .or_default()
            .push((def.name.clone(), label));
    }
    groups
        .into_iter()
        .map(|(letter, mut entries)| {
            entries.sort_by_key(|a| a.1.to_lowercase());
            (letter, entries)
        })
        .collect()
}

/// Format a recent-file menu label using `custom_length`
/// (`< 0` full path, `0` file name only, `> 0` max characters).
fn format_recent_file(path: &std::path::Path, custom_length: i32) -> String {
    let full = path.display().to_string();
    if custom_length == 0 {
        return path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or(full);
    }
    if custom_length < 0 {
        return full;
    }
    let limit = custom_length as usize;
    let count = full.chars().count();
    if count <= limit {
        return full;
    }
    if limit <= 1 {
        return "…".to_string();
    }
    let skip = count - (limit - 1);
    let tail: String = full.chars().skip(skip).collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_language_menu_groups_and_sorts_by_first_letter() {
        let groups = language_groups(&[]);
        let letters: Vec<char> = groups.iter().map(|(letter, _)| *letter).collect();
        let mut sorted = letters.clone();
        sorted.sort_unstable();
        assert_eq!(letters, sorted);
        let c_group = groups
            .iter()
            .find(|(letter, _)| *letter == 'C')
            .map(|(_, entries)| entries)
            .expect("C group");
        let labels: Vec<&str> = c_group.iter().map(|(_, label)| label.as_str()).collect();
        assert!(labels.contains(&"C"));
        assert!(labels.contains(&"C++"));
        assert!(labels.contains(&"C#"));
        let lower: Vec<String> = labels.iter().map(|l| l.to_lowercase()).collect();
        let mut sorted_lower = lower.clone();
        sorted_lower.sort();
        assert_eq!(lower, sorted_lower);
        assert!(groups.iter().any(|(letter, entries)| *letter == 'N'
            && entries.iter().any(|(model, _)| model == "normal")));
    }

    #[test]
    fn compact_language_menu_omits_excluded_languages() {
        let excluded = vec!["cpp".to_string(), "php".to_string()];
        let groups = language_groups(&excluded);
        for (_, entries) in &groups {
            assert!(!entries.iter().any(|(model, _)| model == "cpp"));
            assert!(!entries.iter().any(|(model, _)| model == "php"));
        }
    }
}
