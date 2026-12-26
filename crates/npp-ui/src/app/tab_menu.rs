//! Right-click context menu on the editor tabs (Notepad++ tab menu).

use gpui::ClipboardItem;

use super::*;

/// State of the open tab context menu.
#[derive(Clone, Copy)]
pub(super) struct TabMenu {
    pub index: usize,
    pub pos: gpui::Point<gpui::Pixels>,
}

/// An action chosen from the tab context menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TabMenuAction {
    Close(usize),
    CloseAllButThis(usize),
    CloseAllButPinned,
    CloseAllToLeft(usize),
    CloseAllToRight(usize),
    CloseAllUnchanged,
    TogglePin(usize),
    Save(usize),
    SaveAs(usize),
    Reload(usize),
    OpenContainingFolder(usize),
    Print(usize),
    CopyFullPath(usize),
    CopyFilename(usize),
    CopyDirPath(usize),
    MoveToStart(usize),
    MoveToEnd(usize),
    SetColor(usize, Option<u8>),
    CopyDocId(usize),
}

struct MenuRow {
    label: String,
    action: Option<TabMenuAction>,
    checked: bool,
    enabled: bool,
    separator: bool,
    info: bool,
}

impl MenuRow {
    fn item(label: impl Into<String>, enabled: bool, action: TabMenuAction) -> Self {
        Self {
            label: label.into(),
            action: Some(action),
            checked: false,
            enabled,
            separator: false,
            info: false,
        }
    }

    fn info_row(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            action: None,
            checked: false,
            enabled: false,
            separator: false,
            info: true,
        }
    }

    fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    fn separator() -> Self {
        Self {
            label: String::new(),
            action: None,
            checked: false,
            enabled: false,
            separator: true,
            info: false,
        }
    }
}

impl NotepadApp {
    /// Show the tab context menu for tab `index` at window position `pos`.
    pub(super) fn open_tab_menu(
        &mut self,
        index: usize,
        pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        if index >= self.tabs.len() {
            return;
        }
        // Original Notepad++ selects the right-clicked tab first.
        self.active = index;
        if self.split_open {
            self.focused_pane = Pane::Primary;
        }
        self.tab_menu = Some(TabMenu { index, pos });
        cx.notify();
    }

    /// Remember a multi-tab close request and start walking through the tabs
    /// (prompting for each tab with unsaved changes).
    pub(super) fn start_close_tabs(
        &mut self,
        ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() {
            return;
        }
        self.pending_close_queue = ids;
        self.continue_close_tabs(window, cx);
    }

    /// Close queued tabs until one with unsaved changes needs confirmation.
    pub(super) fn continue_close_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while !self.pending_close_queue.is_empty() {
            let id = self.pending_close_queue[0].clone();
            let Some(index) = self.tabs.iter().position(|t| t.doc_id == id) else {
                self.pending_close_queue.remove(0);
                continue;
            };
            if self.tabs[index].pinned {
                self.pending_close_queue.remove(0);
                continue;
            }
            if self.tabs[index].view.read(cx).state.is_dirty() {
                self.pending_close = Some(index);
                cx.notify();
                return;
            }
            self.pending_close = None;
            self.close_tab(index, window, cx);
            self.pending_close_queue.remove(0);
        }
        self.pending_close = None;
        cx.notify();
    }

    fn close_targets<I: Iterator<Item = usize>>(&self, indices: I) -> Vec<String> {
        let mut ids = Vec::new();
        for i in indices {
            if let Some(tab) = self.tabs.get(i)
                && !tab.pinned
            {
                ids.push(tab.doc_id.clone());
            }
        }
        ids
    }

    fn run_tab_menu_action(
        &mut self,
        action: TabMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            TabMenuAction::Close(index) => {
                self.request_close_tab(index, window, cx);
            }
            TabMenuAction::CloseAllButThis(index) => {
                let others = self.close_targets((0..self.tabs.len()).filter(|&i| i != index));
                self.start_close_tabs(others, window, cx);
            }
            TabMenuAction::CloseAllButPinned => {
                let others: Vec<String> = self
                    .tabs
                    .iter()
                    .filter(|t| !t.pinned)
                    .map(|t| t.doc_id.clone())
                    .collect();
                self.start_close_tabs(others, window, cx);
            }
            TabMenuAction::CloseAllToLeft(index) => {
                let others = self.close_targets((0..index.min(self.tabs.len())).rev());
                self.start_close_tabs(others, window, cx);
            }
            TabMenuAction::CloseAllToRight(index) => {
                let others = self.close_targets((index + 1..self.tabs.len()).rev());
                self.start_close_tabs(others, window, cx);
            }
            TabMenuAction::CloseAllUnchanged => {
                let others: Vec<String> = self
                    .tabs
                    .iter()
                    .filter(|t| !t.pinned && !t.view.read(cx).state.is_dirty())
                    .map(|t| t.doc_id.clone())
                    .collect();
                self.start_close_tabs(others, window, cx);
            }
            TabMenuAction::TogglePin(index) => {
                self.active = index;
                if self.split_open {
                    self.focused_pane = Pane::Primary;
                }
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.pinned = !tab.pinned;
                    let pinned = tab.pinned;
                    self.status_message = Some(if pinned {
                        "Tab pinned".to_string()
                    } else {
                        "Tab unpinned".to_string()
                    });
                }
                cx.notify();
            }
            TabMenuAction::Save(index) => {
                self.save_tab(index, false, cx);
            }
            TabMenuAction::SaveAs(index) => {
                self.save_tab(index, true, cx);
            }
            TabMenuAction::Reload(index) => {
                self.request_reload_tab(index, cx);
            }
            TabMenuAction::OpenContainingFolder(index) => {
                self.open_containing_folder(index, cx);
            }
            TabMenuAction::Print(index) => {
                self.active = index;
                if self.split_open {
                    self.focused_pane = Pane::Primary;
                }
                self.print_active(cx);
            }
            TabMenuAction::CopyFullPath(index) => {
                if let Some(path) = self.tab_path(index, cx) {
                    self.copy_tab_text(path.to_string_lossy().to_string(), cx);
                }
            }
            TabMenuAction::CopyFilename(index) => {
                let name = self.tab_display_name(index, cx);
                self.copy_tab_text(name, cx);
            }
            TabMenuAction::CopyDirPath(index) => {
                if let Some(parent) = self
                    .tab_path(index, cx)
                    .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                {
                    self.copy_tab_text(parent.to_string_lossy().to_string(), cx);
                }
            }
            TabMenuAction::MoveToStart(index) => {
                self.move_tab(index, 0, cx);
                self.save_session(cx);
            }
            TabMenuAction::MoveToEnd(index) => {
                let last = self.tabs.len().saturating_sub(1);
                self.move_tab(index, last, cx);
                self.save_session(cx);
            }
            TabMenuAction::SetColor(index, color) => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.color = color;
                }
                cx.notify();
            }
            TabMenuAction::CopyDocId(index) => {
                if let Some(tab) = self.tabs.get(index) {
                    let id = tab.doc_id.clone();
                    self.copy_tab_text(id, cx);
                }
            }
        }
    }

    fn copy_tab_text(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.status_message = Some(format!("Copied: {text}"));
        cx.notify();
    }

    fn tab_path(&self, index: usize, cx: &Context<Self>) -> Option<PathBuf> {
        self.tabs.get(index).and_then(|t| {
            t.view
                .read(cx)
                .state
                .path()
                .map(std::path::Path::to_path_buf)
        })
    }

    fn tab_display_name(&self, index: usize, cx: &Context<Self>) -> String {
        self.tabs
            .get(index)
            .map(|tab| {
                let v = tab.view.read(cx);
                v.state
                    .file_name()
                    .unwrap_or_else(|| format!("new {}", tab.untitled_id))
            })
            .unwrap_or_default()
    }

    fn open_containing_folder(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(parent) = self
            .tab_path(index, cx)
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        else {
            self.status_message = Some("No folder for this tab".to_string());
            cx.notify();
            return;
        };
        #[cfg(target_os = "windows")]
        let command = std::process::Command::new("explorer").arg(&parent).spawn();
        #[cfg(not(target_os = "windows"))]
        let command = std::process::Command::new("xdg-open").arg(&parent).spawn();
        match command {
            Ok(_) => {
                self.status_message = Some(format!("Opened {}", parent.display()));
            }
            Err(e) => {
                self.status_message = Some(format!("Failed to open folder: {e}"));
            }
        }
        cx.notify();
    }

    /// Reload the tab from disk; asks before discarding unsaved changes.
    fn request_reload_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.view.read(cx).state.path().is_none() {
            self.status_message = Some("No file on disk to reload".to_string());
            cx.notify();
            return;
        }
        if tab.view.read(cx).state.is_dirty() {
            self.pending_reload = Some(index);
            cx.notify();
        } else {
            self.reload_tab_from_disk(index, cx);
        }
    }

    pub(super) fn reload_tab_from_disk(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(view) = self.tabs.get(index).map(|t| t.view.clone()) else {
            return;
        };
        let Some(path) = view.read(cx).state.path().map(std::path::Path::to_path_buf) else {
            return;
        };
        match EditorState::load(&path) {
            Ok(mut state) => {
                state.set_tab_width(self.config.tab_width);
                state.set_use_spaces(self.config.use_spaces);
                state.set_auto_indent(self.config.auto_indent);
                state.apply_file_variables();
                let wrap = state.file_variables().word_wrap;
                view.update(cx, |v, cx| {
                    v.set_reloaded_state(state, cx);
                    if let Some(wrap) = wrap {
                        v.set_word_wrap(wrap, cx);
                    }
                });
                self.file_watcher.watch(&path);
                if self.external_change.as_deref() == Some(path.as_path()) {
                    self.external_change = None;
                }
                self.status_message = Some(format!("Reloaded {}", path.display()));
            }
            Err(err) => {
                self.status_message = Some(format!("Reload failed: {err}"));
            }
        }
        cx.notify();
    }

    fn tab_menu_rows(&self, index: usize, cx: &Context<Self>) -> Vec<MenuRow> {
        let Some(tab) = self.tabs.get(index) else {
            return Vec::new();
        };
        let path = tab
            .view
            .read(cx)
            .state
            .path()
            .map(std::path::Path::to_path_buf);
        let dirty = tab.view.read(cx).state.is_dirty();
        let pinned = tab.pinned;
        let color = tab.color;
        let has_path = path.is_some();
        let path_exists = path.as_ref().is_some_and(|p| p.exists());
        let count = self.tabs.len();
        let any_clean_to_close = self
            .tabs
            .iter()
            .any(|t| !t.pinned && !t.view.read(cx).state.is_dirty());

        let mut rows = vec![
            MenuRow::item("Close", !pinned, TabMenuAction::Close(index)),
            MenuRow::item(
                "Close All BUT This",
                count > 1,
                TabMenuAction::CloseAllButThis(index),
            ),
            MenuRow::item(
                "Close All BUT Pinned",
                self.tabs.iter().any(|t| !t.pinned),
                TabMenuAction::CloseAllButPinned,
            ),
            MenuRow::item(
                "Close All to the Left",
                index > 0,
                TabMenuAction::CloseAllToLeft(index),
            ),
            MenuRow::item(
                "Close All to the Right",
                index + 1 < count,
                TabMenuAction::CloseAllToRight(index),
            ),
            MenuRow::item(
                "Close All Unchanged",
                any_clean_to_close,
                TabMenuAction::CloseAllUnchanged,
            ),
            MenuRow::item(
                if pinned { "Unpin Tab" } else { "Pin Tab" },
                true,
                TabMenuAction::TogglePin(index),
            ),
            MenuRow::separator(),
            MenuRow::item("Save", dirty || !has_path, TabMenuAction::Save(index)),
            MenuRow::item("Save As...", true, TabMenuAction::SaveAs(index)),
            MenuRow::item("Reload", path_exists, TabMenuAction::Reload(index)),
            MenuRow::item(
                "Open Containing Folder",
                path_exists,
                TabMenuAction::OpenContainingFolder(index),
            ),
            MenuRow::item("Print", true, TabMenuAction::Print(index)),
            MenuRow::separator(),
            MenuRow::item(
                "Copy Full File Path",
                has_path,
                TabMenuAction::CopyFullPath(index),
            ),
            MenuRow::item(
                "Copy Filename",
                has_path,
                TabMenuAction::CopyFilename(index),
            ),
            MenuRow::item(
                "Copy Current Dir. Path",
                has_path,
                TabMenuAction::CopyDirPath(index),
            ),
            MenuRow::separator(),
            MenuRow::item(
                "Move to Start",
                index > 0,
                TabMenuAction::MoveToStart(index),
            ),
            MenuRow::item(
                "Move to End",
                index + 1 < count,
                TabMenuAction::MoveToEnd(index),
            ),
            MenuRow::separator(),
        ];
        for i in 0..5usize {
            let palette_index = i as u8;
            rows.push(
                MenuRow::item(
                    format!("Apply Color {}", i + 1),
                    true,
                    TabMenuAction::SetColor(index, Some(palette_index)),
                )
                .checked(color == Some(palette_index)),
            );
        }
        rows.push(MenuRow::item(
            "Remove Color",
            color.is_some(),
            TabMenuAction::SetColor(index, None),
        ));
        rows.push(MenuRow::separator());
        rows.push(MenuRow::info_row(format!("ID: {}", tab.doc_id)));
        rows.push(MenuRow::item(
            "Copy Document ID",
            true,
            TabMenuAction::CopyDocId(index),
        ));
        rows
    }

    pub(super) fn render_tab_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(menu) = self.tab_menu else {
            return div().into_any_element();
        };
        let rows_data = self.tab_menu_rows(menu.index, cx);
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        let mut item_count = 0usize;
        let mut sep_count = 0usize;
        for (row_index, row) in rows_data.into_iter().enumerate() {
            if row.separator {
                sep_count += 1;
                rows.push(
                    div()
                        .w_full()
                        .h(px(1.0))
                        .my(px(1.0))
                        .bg(rgb(theme::chrome_border()))
                        .into_any_element(),
                );
                continue;
            }
            item_count += 1;
            if row.info {
                rows.push(
                    div()
                        .id(("tab-menu-item", row_index))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(10.0))
                        .py(px(1.0))
                        .text_color(rgb(theme::text_muted()))
                        .child(div().w(px(12.0)))
                        .child(row.label)
                        .into_any_element(),
                );
                continue;
            }
            let action = row.action;
            let mut item = div()
                .id(("tab-menu-item", row_index))
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(1.0))
                .rounded_md()
                .child(div().w(px(12.0)).child(if row.checked { "✓" } else { "" }))
                .child(row.label);
            if row.enabled {
                item = item
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())));
                if let Some(action) = action {
                    item = item.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.tab_menu = None;
                        this.run_tab_menu_action(action, window, cx);
                    }));
                }
            } else {
                item = item.opacity(0.4);
            }
            rows.push(item.into_any_element());
        }

        let viewport = window.viewport_size();
        let width = 232.0_f32;
        let max_height = (f32::from(viewport.height) - 8.0).max(120.0);
        let height = ((item_count as f32) * 26.0 + (sep_count as f32) * 7.0 + 12.0).min(max_height);
        let max_x = (f32::from(viewport.width) - width - 4.0).max(4.0);
        let max_y = (f32::from(viewport.height) - height - 4.0).max(4.0);
        let x = f32::from(menu.pos.x).clamp(4.0, max_x);
        let y = f32::from(menu.pos.y).clamp(4.0, max_y);

        div()
            .id("tab-menu-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.tab_menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .id("tab-menu")
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(width))
                    .max_h(px(max_height))
                    .py(px(4.0))
                    .flex()
                    .flex_col()
                    .bg(rgb(theme::panel_bg()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .rounded(px(4.0))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .on_mouse_down(MouseButton::Right, |_, _, _| {})
                    .child(
                        div()
                            .id("tab-menu-scroll")
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .children(rows),
                    ),
            )
            .into_any_element()
    }
}
