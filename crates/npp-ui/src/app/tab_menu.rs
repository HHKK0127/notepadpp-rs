//! Right-click context menu on the editor tabs (Notepad++ tab menu).

use gpui::ClipboardItem;

use super::*;

/// Built-in submenus of the default tab context menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SubmenuKind {
    CloseMultipleTabs,
    OpenInto,
    CopyToClipboard,
    MoveDocument,
    ApplyColor,
}

/// State of the open tab context menu.
#[derive(Clone, Copy)]
pub(super) struct TabMenu {
    pub index: usize,
    pub pos: gpui::Point<gpui::Pixels>,
    /// Index of the top-level row whose submenu is open.
    pub submenu: Option<usize>,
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
    OpenContainingFolderCmd(usize),
    OpenContainingFolderPowerShell(usize),
    OpenContainingFolderAsWorkspace(usize),
    OpenInDefaultViewer(usize),
    Rename(usize),
    MoveToRecycleBin(usize),
    Print(usize),
    ToggleReadOnly(usize),
    ToggleFileReadOnly(usize),
    CopyFullPath(usize),
    CopyFilename(usize),
    CopyDirPath(usize),
    CopyDocId(usize),
    MoveToStart(usize),
    MoveToEnd(usize),
    MoveToOtherView(usize),
    CloneToOtherView(usize),
    MoveToNewInstance(usize),
    OpenInNewInstance(usize),
    SetColor(usize, Option<u8>),
}

#[derive(Clone)]
enum MenuRow {
    Item {
        label: String,
        action: TabMenuAction,
        checked: bool,
        enabled: bool,
    },
    #[allow(dead_code)]
    Info(String),
    Submenu {
        label: String,
        rows: Vec<MenuRow>,
    },
    Separator,
}

impl MenuRow {
    fn item(label: impl Into<String>, enabled: bool, action: TabMenuAction) -> Self {
        Self::Item {
            label: label.into(),
            action,
            checked: false,
            enabled,
        }
    }

    fn checked_item(
        label: impl Into<String>,
        enabled: bool,
        action: TabMenuAction,
        checked: bool,
    ) -> Self {
        Self::Item {
            label: label.into(),
            action,
            checked,
            enabled,
        }
    }

    #[allow(dead_code)]
    fn info(label: impl Into<String>) -> Self {
        Self::Info(label.into())
    }

    fn submenu(label: impl Into<String>, rows: Vec<MenuRow>) -> Self {
        Self::Submenu {
            label: label.into(),
            rows,
        }
    }

    fn separator() -> Self {
        Self::Separator
    }

    fn height(&self) -> f32 {
        match self {
            MenuRow::Separator => 3.0,
            _ => 24.0,
        }
    }
}

const MENU_PAD: f32 = 4.0;
const MENU_WIDTH: f32 = 240.0;
const SUBMENU_WIDTH: f32 = 300.0;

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
        // Original Notepad++ selects the right-clicked tab in its own view
        // without switching the focused pane.
        self.set_focused_index(index);
        self.tab_menu_custom = npp_core::load_tab_context_menu(&Config::config_dir());
        self.tab_menu = Some(TabMenu {
            index,
            pos,
            submenu: None,
        });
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
            if let Some(tab) = self.tabs.get(i) {
                ids.push(tab.doc_id.clone());
            }
        }
        ids
    }

    fn set_active_for_action(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if self.split_open && self.focused_pane == Pane::Secondary {
            self.secondary = index;
        } else {
            self.active = index;
        }
    }

    fn run_tab_menu_action(
        &mut self,
        action: TabMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            TabMenuAction::Close(index) => {
                self.set_active_for_action(index);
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
                    .filter(|t| !t.view.read(cx).state.is_dirty())
                    .map(|t| t.doc_id.clone())
                    .collect();
                self.start_close_tabs(others, window, cx);
            }
            TabMenuAction::TogglePin(index) => {
                self.set_active_for_action(index);
                self.toggle_tab_pin_at(index, cx);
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
            TabMenuAction::OpenContainingFolderCmd(index) => {
                self.open_containing_folder_shell(index, false, cx);
            }
            TabMenuAction::OpenContainingFolderPowerShell(index) => {
                self.open_containing_folder_shell(index, true, cx);
            }
            TabMenuAction::OpenContainingFolderAsWorkspace(index) => {
                self.open_containing_folder_as_workspace(index, cx);
            }
            TabMenuAction::OpenInDefaultViewer(index) => {
                self.open_in_default_viewer(index, cx);
            }
            TabMenuAction::Rename(index) => {
                self.open_rename_dialog(index, window, cx);
            }
            TabMenuAction::MoveToRecycleBin(index) => {
                self.request_trash_tab(index, window, cx);
            }
            TabMenuAction::Print(index) => {
                self.set_active_for_action(index);
                self.print_active(cx);
            }
            TabMenuAction::ToggleReadOnly(index) => {
                self.toggle_read_only(index, cx);
            }
            TabMenuAction::ToggleFileReadOnly(index) => {
                self.toggle_file_read_only(index, cx);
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
            TabMenuAction::CopyDocId(index) => {
                if let Some(tab) = self.tabs.get(index) {
                    let id = tab.doc_id.clone();
                    self.copy_tab_text(id, cx);
                }
            }
            TabMenuAction::MoveToStart(index) => {
                if let Some(tab) = self.tabs.get(index) {
                    let target = self
                        .tabs
                        .iter()
                        .position(|t| t.pinned == tab.pinned)
                        .unwrap_or(index);
                    self.move_tab(index, target, cx);
                }
            }
            TabMenuAction::MoveToEnd(index) => {
                if let Some(tab) = self.tabs.get(index) {
                    let pinned = tab.pinned;
                    let target = self
                        .tabs
                        .iter()
                        .rposition(|t| t.pinned == pinned)
                        .unwrap_or(index);
                    self.move_tab(index, target, cx);
                }
            }
            TabMenuAction::MoveToOtherView(index) => {
                self.move_tab_to_other_view(index, cx);
            }
            TabMenuAction::CloneToOtherView(index) => {
                self.clone_tab_to_other_view(index, cx);
            }
            TabMenuAction::MoveToNewInstance(index) => {
                self.open_in_new_instance(index, true, window, cx);
            }
            TabMenuAction::OpenInNewInstance(index) => {
                self.open_in_new_instance(index, false, window, cx);
            }
            TabMenuAction::SetColor(index, color) => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.color = color;
                }
                self.save_session(cx);
                cx.notify();
            }
        }
    }

    fn copy_tab_text(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.status_message = Some(loc_format(self.loc.get("status.copied"), &[&text]));
        cx.notify();
    }

    pub(super) fn tab_path(&self, index: usize, cx: &Context<Self>) -> Option<PathBuf> {
        self.tabs.get(index).and_then(|t| {
            t.view
                .read(cx)
                .state
                .path()
                .map(std::path::Path::to_path_buf)
        })
    }

    fn tab_display_name(&self, index: usize, cx: &Context<Self>) -> String {
        self.display_tab_name(index, cx)
    }

    fn open_containing_folder(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(parent) = self
            .tab_path(index, cx)
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        else {
            self.status_message = Some(self.loc.get("status.no_folder").to_string());
            cx.notify();
            return;
        };
        #[cfg(target_os = "windows")]
        let command = std::process::Command::new("explorer").arg(&parent).spawn();
        #[cfg(not(target_os = "windows"))]
        let command = std::process::Command::new("xdg-open").arg(&parent).spawn();
        match command {
            Ok(_) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.opened"),
                    &[&parent.display().to_string()],
                ));
            }
            Err(e) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.open_folder_failed"),
                    &[&e.to_string()],
                ));
            }
        }
        cx.notify();
    }

    fn open_containing_folder_shell(
        &mut self,
        index: usize,
        power_shell: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = self
            .tab_path(index, cx)
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        else {
            self.status_message = Some(self.loc.get("status.no_folder").to_string());
            cx.notify();
            return;
        };
        #[cfg(target_os = "windows")]
        {
            let command = if power_shell {
                std::process::Command::new("powershell")
                    .arg("-NoExit")
                    .current_dir(&parent)
                    .spawn()
            } else {
                std::process::Command::new("cmd")
                    .current_dir(&parent)
                    .spawn()
            };
            match command {
                Ok(_) => {
                    self.status_message = Some(loc_format(
                        self.loc.get("status.opened_in"),
                        &[
                            &parent.display().to_string(),
                            if power_shell { "PowerShell" } else { "cmd" },
                        ],
                    ));
                }
                Err(e) => {
                    self.status_message = Some(loc_format(
                        self.loc.get("status.open_shell_failed"),
                        &[&e.to_string()],
                    ));
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (parent, power_shell);
            self.status_message = Some(self.loc.get("status.cmd_windows_only").to_string());
        }
        cx.notify();
    }

    fn open_containing_folder_as_workspace(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(parent) = self
            .tab_path(index, cx)
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        else {
            self.status_message = Some(self.loc.get("status.no_folder").to_string());
            cx.notify();
            return;
        };
        self.folder_root = Some(parent.clone());
        self.folder_open = true;
        self.folder_expanded.insert(parent.clone());
        self.status_message = Some(loc_format(
            self.loc.get("status.folder_as_workspace"),
            &[&parent.display().to_string()],
        ));
        cx.notify();
    }

    fn open_in_default_viewer(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(path) = self.tab_path(index, cx) else {
            self.status_message = Some(self.loc.get("status.no_file_on_disk").to_string());
            cx.notify();
            return;
        };
        let command = super::shell_open::open_with_default_app(&path);
        match command {
            Ok(_) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.opened"),
                    &[&path.display().to_string()],
                ));
            }
            Err(e) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.open_file_failed"),
                    &[&e.to_string()],
                ));
            }
        }
        cx.notify();
    }

    fn toggle_read_only(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(view) = self.tabs.get(index).map(|t| t.view.clone()) else {
            return;
        };
        let mut now_read_only = false;
        view.update(cx, |v, _cx| {
            now_read_only = !v.state.is_read_only();
            v.state.set_read_only(now_read_only);
        });
        let key = if now_read_only {
            "status.readonly_on"
        } else {
            "status.readonly_off"
        };
        self.status_message = Some(self.loc.get(key).to_string());
        self.save_session(cx);
        cx.notify();
    }

    fn toggle_file_read_only(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(path) = self.tab_path(index, cx) else {
            return;
        };
        match std::fs::metadata(&path) {
            Ok(meta) => {
                let current = meta.permissions().readonly();
                let mut permissions = meta.permissions();
                permissions.set_readonly(!current);
                match std::fs::set_permissions(&path, permissions) {
                    Ok(()) => {
                        let key = if current {
                            "status.file_readonly_off"
                        } else {
                            "status.file_readonly_on"
                        };
                        self.status_message = Some(loc_format(
                            self.loc.get(key),
                            &[&path.display().to_string()],
                        ));
                    }
                    Err(e) => {
                        self.status_message = Some(loc_format(
                            self.loc.get("status.file_attr_change_failed"),
                            &[&e.to_string()],
                        ));
                    }
                }
            }
            Err(e) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.file_attr_read_failed"),
                    &[&e.to_string()],
                ));
            }
        }
        cx.notify();
    }

    fn open_rename_dialog(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.tabs.get(index).map(|t| t.view.clone()) else {
            return;
        };
        let name = view
            .read(cx)
            .state
            .file_name()
            .unwrap_or_else(|| self.display_tab_name(index, cx));
        self.set_active_for_action(index);
        self.rename_index = Some(index);
        self.rename_open = true;
        self.rename_input
            .update(cx, |input, cx| input.set_value(name, cx));
        let focus = self.rename_input.focus_handle(cx);
        window.focus(&focus, cx);
        // Re-assert focus after the click that closed the context menu has
        // finished processing, otherwise the root view can reclaim it.
        window.defer(cx, move |window, cx| {
            window.focus(&focus, cx);
        });
        cx.notify();
    }

    /// Apply the rename dialog.
    pub(super) fn confirm_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.rename_index else {
            self.rename_open = false;
            return;
        };
        let new_name = self.rename_input.read(cx).value().trim().to_string();
        if new_name.is_empty() {
            self.status_message = Some(self.loc.get("status.rename_enter_name").to_string());
            cx.notify();
            return;
        }
        if new_name.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        }) {
            self.status_message = Some(self.loc.get("status.rename_no_separator").to_string());
            cx.notify();
            return;
        }
        if new_name.chars().count() > 255 {
            self.status_message = Some(loc_format(
                self.loc.get("status.rename_failed"),
                &[self.loc.get("status.rename_name_too_long")],
            ));
            cx.notify();
            return;
        }
        let duplicate = self.tabs.iter().enumerate().any(|(i, _)| {
            i != index && {
                let other = self.display_tab_name(i, cx);
                if cfg!(target_os = "windows") {
                    other.eq_ignore_ascii_case(&new_name)
                } else {
                    other == new_name
                }
            }
        });
        if duplicate {
            self.status_message = Some(loc_format(
                self.loc.get("status.rename_exists"),
                &[&new_name],
            ));
            cx.notify();
            return;
        }
        let old_path = self.tab_path(index, cx);
        if old_path.as_deref().is_none_or(|p| !p.exists()) {
            // Untitled tab or a saved tab whose file disappeared: rename its
            // display title instead of a file on disk.
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.custom_title = Some(new_name.clone());
            }
            self.save_session(cx);
            npp_core::logging::info("file", "renamed untitled tab");
            self.rename_open = false;
            self.rename_index = None;
            self.status_message = Some(loc_format(self.loc.get("status.renamed_to"), &[&new_name]));
            self.focus_active(window, cx);
            cx.notify();
            return;
        }
        let old_path = old_path.unwrap_or_default();
        let Some(parent) = old_path.parent().map(std::path::Path::to_path_buf) else {
            self.status_message = Some(self.loc.get("status.rename_no_parent").to_string());
            cx.notify();
            return;
        };
        let new_path = parent.join(&new_name);
        if new_path == old_path {
            self.rename_open = false;
            self.rename_index = None;
            self.focus_active(window, cx);
            cx.notify();
            return;
        }
        if new_path.exists() {
            // On case-insensitive filesystems a case-only rename resolves to
            // the same file; allow it instead of reporting "already exists".
            let same_file = {
                #[cfg(target_os = "windows")]
                {
                    old_path
                        .canonicalize()
                        .ok()
                        .zip(new_path.canonicalize().ok())
                        .is_some_and(|(a, b)| {
                            a.to_string_lossy()
                                .eq_ignore_ascii_case(&b.to_string_lossy())
                        })
                }
                #[cfg(not(target_os = "windows"))]
                {
                    false
                }
            };
            if !same_file {
                self.status_message = Some(loc_format(
                    self.loc.get("status.rename_exists"),
                    &[&new_path.display().to_string()],
                ));
                cx.notify();
                return;
            }
        }
        match std::fs::rename(&old_path, &new_path) {
            Ok(()) => {
                self.file_watcher.unwatch(&old_path);
                self.file_watcher.watch(&new_path);
                let (untitled_id, doc_id, dirty) = self
                    .tabs
                    .get(index)
                    .map(|tab| {
                        (
                            tab.untitled_id,
                            tab.doc_id.clone(),
                            tab.view.read(cx).state.is_dirty(),
                        )
                    })
                    .unwrap_or((0, String::new(), false));
                if self.external_change.as_deref() == Some(old_path.as_path()) {
                    self.external_change = None;
                }
                if let Some(tab) = self.tabs.get(index) {
                    let view = tab.view.clone();
                    view.update(cx, |v, _cx| v.state.set_path(new_path.clone()));
                }
                let backup_needed = dirty && (self.config.auto_save || self.config.hot_exit);
                let backup_ok = !backup_needed || self.write_tab_backup(index, cx);
                if backup_ok {
                    self.remove_backup_keys_for(Some(&old_path), untitled_id, &doc_id);
                    if !backup_needed {
                        self.remove_backup_keys_for(Some(&new_path), untitled_id, &doc_id);
                    }
                }
                let old_str = old_path.to_string_lossy().to_string();
                let mut recent_changed = false;
                for p in self.config.recent_files.iter_mut() {
                    if p.to_string_lossy() == old_str {
                        *p = new_path.clone();
                        recent_changed = true;
                    }
                }
                if recent_changed {
                    let _ = self.config.save();
                }
                self.refresh_udl(index, cx);
                self.refresh_large_file_policy(index, cx);
                self.save_session(cx);
                self.rename_open = false;
                self.rename_index = None;
                self.status_message = Some(loc_format(
                    self.loc.get("status.renamed_to"),
                    &[&new_path.display().to_string()],
                ));
                npp_core::logging::info(
                    "file",
                    format!(
                        "renamed {} to {}",
                        npp_core::logging::redact_path(&old_path),
                        npp_core::logging::redact_path(&new_path)
                    ),
                );
                self.focus_active(window, cx);
            }
            Err(e) => {
                npp_core::logging::error(
                    "file",
                    format!(
                        "rename failed for {}: {e}",
                        npp_core::logging::redact_path(&old_path)
                    ),
                );
                self.status_message = Some(loc_format(
                    self.loc.get("status.rename_failed"),
                    &[&e.to_string()],
                ));
            }
        }
        cx.notify();
    }

    pub(super) fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rename_open = false;
        self.rename_index = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn request_trash_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.view.read(cx).state.is_dirty() {
            self.pending_delete = Some(index);
            cx.notify();
            return;
        }
        self.trash_tab(index, window, cx);
    }

    pub(super) fn confirm_trash_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_delete = None;
        self.trash_tab(index, window, cx);
    }

    pub(super) fn cancel_trash_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_delete = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn trash_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.tab_path(index, cx) else {
            return;
        };
        match move_to_trash(&path) {
            Ok(()) => {
                self.file_watcher.unwatch(&path);
                self.config.recent_files.retain(|p| p != &path);
                let _ = self.config.save();
                self.status_message = Some(loc_format(
                    self.loc.get("status.moved_to_trash"),
                    &[&path.display().to_string()],
                ));
                self.close_tab(index, window, cx);
            }
            Err(e) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.trash_failed"),
                    &[&e.to_string()],
                ));
                cx.notify();
            }
        }
    }

    fn move_tab_to_other_view(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        if !self.split_open {
            self.split_open = true;
            self.secondary = index;
            if self.active == index && self.tabs.len() > 1 {
                self.active = (index + 1) % self.tabs.len();
            }
            self.focused_pane = Pane::Secondary;
        } else if self.focused_pane == Pane::Primary {
            self.secondary = index;
            if self.active == index && self.tabs.len() > 1 {
                self.active = (index + 1) % self.tabs.len();
            }
        } else {
            self.active = index;
            if self.secondary == index && self.tabs.len() > 1 {
                self.secondary = (index + 1) % self.tabs.len();
            }
        }
        self.status_message = Some(self.loc.get("status.moved_other_view").to_string());
        self.save_session(cx);
        cx.notify();
    }

    fn clone_tab_to_other_view(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let was_open = self.split_open;
        self.split_open = true;
        if was_open && self.focused_pane == Pane::Secondary {
            self.active = index;
        } else {
            self.secondary = index;
        }
        self.status_message = Some(self.loc.get("status.cloned_other_view").to_string());
        self.save_session(cx);
        cx.notify();
    }

    fn open_in_new_instance(
        &mut self,
        index: usize,
        close_here: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.tab_path(index, cx) else {
            return;
        };
        let dirty = self
            .tabs
            .get(index)
            .map(|t| t.view.read(cx).state.is_dirty())
            .unwrap_or(true);
        if dirty {
            self.status_message = Some(self.loc.get("status.save_before_new_instance").to_string());
            cx.notify();
            return;
        }
        match spawn_new_instance(Some(&path)) {
            Ok(()) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.opened_new_instance"),
                    &[&path.display().to_string()],
                ));
                if close_here {
                    self.close_tab(index, window, cx);
                } else {
                    cx.notify();
                }
            }
            Err(e) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.new_instance_failed"),
                    &[&e.to_string()],
                ));
                cx.notify();
            }
        }
    }

    /// Reload the tab from disk; asks before discarding unsaved changes.
    fn request_reload_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.view.read(cx).state.path().is_none() {
            self.status_message = Some(self.loc.get("status.no_file_to_reload").to_string());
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
        let read_only = view.read(cx).state.is_read_only();
        match EditorState::load(&path) {
            Ok(mut state) => {
                let (tab_width, use_spaces) = self.config.indentation_for(state.language().name());
                state.set_tab_width(tab_width);
                state.set_use_spaces(use_spaces);
                state.set_auto_indent(self.config.auto_indent);
                state.apply_file_variables();
                state.set_read_only(read_only);
                let wrap = state.file_variables().word_wrap;
                view.update(cx, |v, cx| {
                    v.set_reloaded_state(state, cx);
                    if let Some(wrap) = wrap {
                        v.set_word_wrap(wrap, cx);
                    }
                });
                self.refresh_large_file_policy(index, cx);
                self.file_watcher.watch(&path);
                if self.external_change.as_deref() == Some(path.as_path()) {
                    self.external_change = None;
                }
                self.status_message = Some(loc_format(
                    self.loc.get("status.reloaded"),
                    &[&path.display().to_string()],
                ));
            }
            Err(err) => {
                self.status_message = Some(loc_format(
                    self.loc.get("status.reload_failed"),
                    &[&err.to_string()],
                ));
            }
        }
        cx.notify();
    }

    fn tab_menu_top_rows(&self, index: usize, cx: &Context<Self>) -> Vec<MenuRow> {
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
        let read_only = tab.view.read(cx).state.is_read_only();
        let has_path = path.is_some();
        let path_exists = path.as_ref().is_some_and(|p| p.exists());
        let file_read_only = path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);
        vec![
            MenuRow::item(
                self.loc.get("tabmenu.close"),
                !pinned,
                TabMenuAction::Close(index),
            ),
            MenuRow::submenu(
                self.loc.get("tabmenu.close_multiple"),
                self.tab_menu_submenu_rows(SubmenuKind::CloseMultipleTabs, index, cx),
            ),
            MenuRow::item(
                if pinned {
                    self.loc.get("tabmenu.unpin")
                } else {
                    self.loc.get("tabmenu.pin")
                },
                true,
                TabMenuAction::TogglePin(index),
            ),
            MenuRow::separator(),
            MenuRow::item(
                self.loc.get("tabmenu.save"),
                dirty || !has_path,
                TabMenuAction::Save(index),
            ),
            MenuRow::item(
                self.loc.get("tabmenu.save_as"),
                true,
                TabMenuAction::SaveAs(index),
            ),
            MenuRow::submenu(
                self.loc.get("tabmenu.open_into"),
                self.tab_menu_submenu_rows(SubmenuKind::OpenInto, index, cx),
            ),
            MenuRow::item(
                self.loc.get("tabmenu.rename"),
                true,
                TabMenuAction::Rename(index),
            ),
            MenuRow::item(
                self.loc.get("tabmenu.move_to_trash"),
                path_exists,
                TabMenuAction::MoveToRecycleBin(index),
            ),
            MenuRow::item(
                self.loc.get("tabmenu.reload"),
                path_exists,
                TabMenuAction::Reload(index),
            ),
            MenuRow::item(
                self.loc.get("tabmenu.print"),
                true,
                TabMenuAction::Print(index),
            ),
            MenuRow::separator(),
            MenuRow::checked_item(
                self.loc.get("tabmenu.readonly_npp"),
                true,
                TabMenuAction::ToggleReadOnly(index),
                read_only,
            ),
            MenuRow::checked_item(
                self.loc.get("tabmenu.readonly_file"),
                path_exists,
                TabMenuAction::ToggleFileReadOnly(index),
                file_read_only,
            ),
            MenuRow::separator(),
            MenuRow::submenu(
                self.loc.get("tabmenu.copy_to_clipboard"),
                self.tab_menu_submenu_rows(SubmenuKind::CopyToClipboard, index, cx),
            ),
            MenuRow::submenu(
                self.loc.get("tabmenu.move_document"),
                self.tab_menu_submenu_rows(SubmenuKind::MoveDocument, index, cx),
            ),
            MenuRow::submenu(
                self.loc.get("tabmenu.apply_color"),
                self.tab_menu_submenu_rows(SubmenuKind::ApplyColor, index, cx),
            ),
        ]
    }

    fn tab_menu_submenu_rows(
        &self,
        kind: SubmenuKind,
        index: usize,
        cx: &Context<Self>,
    ) -> Vec<MenuRow> {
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
        let color = tab.color;
        let has_path = path.is_some();
        let path_exists = path.as_ref().is_some_and(|p| p.exists());
        let count = self.tabs.len();
        let any_unpinned = self.tabs.iter().any(|t| !t.pinned);
        let any_clean_to_close = self
            .tabs
            .iter()
            .any(|t| !t.pinned && !t.view.read(cx).state.is_dirty());

        match kind {
            SubmenuKind::CloseMultipleTabs => vec![
                MenuRow::item(
                    self.loc.get("tabmenu.close_all_but_this"),
                    count > 1,
                    TabMenuAction::CloseAllButThis(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.close_all_but_pinned"),
                    any_unpinned,
                    TabMenuAction::CloseAllButPinned,
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.close_left"),
                    index > 0,
                    TabMenuAction::CloseAllToLeft(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.close_right"),
                    index + 1 < count,
                    TabMenuAction::CloseAllToRight(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.close_unchanged"),
                    any_clean_to_close,
                    TabMenuAction::CloseAllUnchanged,
                ),
            ],
            SubmenuKind::OpenInto => {
                let explorer_label = if cfg!(target_os = "windows") {
                    self.loc.get("tabmenu.open_folder_explorer")
                } else {
                    self.loc.get("tabmenu.open_folder")
                };
                vec![
                    MenuRow::item(
                        explorer_label,
                        path_exists,
                        TabMenuAction::OpenContainingFolder(index),
                    ),
                    MenuRow::item(
                        self.loc.get("tabmenu.open_cmd"),
                        path_exists && cfg!(target_os = "windows"),
                        TabMenuAction::OpenContainingFolderCmd(index),
                    ),
                    MenuRow::item(
                        self.loc.get("tabmenu.open_powershell"),
                        path_exists && cfg!(target_os = "windows"),
                        TabMenuAction::OpenContainingFolderPowerShell(index),
                    ),
                    MenuRow::item(
                        self.loc.get("tabmenu.open_workspace"),
                        path_exists,
                        TabMenuAction::OpenContainingFolderAsWorkspace(index),
                    ),
                    MenuRow::separator(),
                    MenuRow::item(
                        self.loc.get("tabmenu.open_default_viewer"),
                        path_exists,
                        TabMenuAction::OpenInDefaultViewer(index),
                    ),
                ]
            }
            SubmenuKind::CopyToClipboard => vec![
                MenuRow::item(
                    self.loc.get("tabmenu.copy_full_path"),
                    has_path,
                    TabMenuAction::CopyFullPath(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.copy_filename"),
                    has_path,
                    TabMenuAction::CopyFilename(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.copy_dir_path"),
                    has_path,
                    TabMenuAction::CopyDirPath(index),
                ),
            ],
            SubmenuKind::MoveDocument => vec![
                MenuRow::item(
                    self.loc.get("tabmenu.move_start"),
                    index > 0,
                    TabMenuAction::MoveToStart(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.move_end"),
                    index + 1 < count,
                    TabMenuAction::MoveToEnd(index),
                ),
                MenuRow::separator(),
                MenuRow::item(
                    self.loc.get("tabmenu.move_other_view"),
                    true,
                    TabMenuAction::MoveToOtherView(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.clone_other_view"),
                    true,
                    TabMenuAction::CloneToOtherView(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.move_new_instance"),
                    path_exists && !dirty,
                    TabMenuAction::MoveToNewInstance(index),
                ),
                MenuRow::item(
                    self.loc.get("tabmenu.open_new_instance"),
                    path_exists && !dirty,
                    TabMenuAction::OpenInNewInstance(index),
                ),
            ],
            SubmenuKind::ApplyColor => {
                let template = self.loc.get("tabmenu.apply_color_n");
                let mut rows: Vec<MenuRow> = (0..5usize)
                    .map(|i| {
                        let palette_index = i as u8;
                        MenuRow::checked_item(
                            loc_format(template, &[&(i + 1).to_string()]),
                            true,
                            TabMenuAction::SetColor(index, Some(palette_index)),
                            color == Some(palette_index),
                        )
                    })
                    .collect();
                rows.push(MenuRow::item(
                    self.loc.get("tabmenu.remove_color"),
                    color.is_some(),
                    TabMenuAction::SetColor(index, None),
                ));
                rows
            }
        }
    }

    fn tab_menu_rows(&self, index: usize, cx: &Context<Self>) -> Vec<MenuRow> {
        let default_rows = self.tab_menu_top_rows(index, cx);
        if let Some(custom) = &self.tab_menu_custom {
            self.custom_tab_menu_rows(index, custom, &default_rows)
        } else {
            default_rows
        }
    }

    /// Map a Notepad++ folder name from `tabContextMenu.xml` to the
    /// localized default submenu label.
    fn localized_tab_folder(&self, folder: &str) -> String {
        let key = match folder {
            "Close Multiple Tabs" => "tabmenu.close_multiple",
            "Open into" => "tabmenu.open_into",
            "Copy to Clipboard" => "tabmenu.copy_to_clipboard",
            "Move Document" => "tabmenu.move_document",
            "Apply Color to Tab" => "tabmenu.apply_color",
            _ => return folder.to_string(),
        };
        self.loc.get(key).to_string()
    }

    fn custom_tab_menu_rows(
        &self,
        index: usize,
        items: &[npp_core::TabContextMenuItem],
        default_rows: &[MenuRow],
    ) -> Vec<MenuRow> {
        let mut lookup = std::collections::HashMap::new();
        collect_menu_lookup(default_rows, &mut lookup);
        insert_custom_extensions(index, self.loc.get("tabmenu.copy_doc_id"), &mut lookup);
        let mut top: Vec<MenuRow> = Vec::new();
        for item in items {
            if item.is_separator() {
                if let Some(folder) = item.folder.as_deref() {
                    let folder = self.localized_tab_folder(folder);
                    let found = top.iter_mut().find_map(|row| match row {
                        MenuRow::Submenu { label, rows } if label == &folder => Some(rows),
                        _ => None,
                    });
                    if let Some(rows) = found
                        && !rows.is_empty()
                        && !matches!(rows.last(), Some(MenuRow::Separator))
                    {
                        rows.push(MenuRow::Separator);
                    }
                } else if !top.is_empty() && !matches!(top.last(), Some(MenuRow::Separator)) {
                    top.push(MenuRow::Separator);
                }
                continue;
            }
            let Some(key) = xml_item_key(item) else {
                continue;
            };
            let Some(mut row) = lookup.get(key).cloned() else {
                continue;
            };
            if let Some(alias) = &item.item_name_as
                && let MenuRow::Item { label, .. } = &mut row
            {
                *label = alias.clone();
            }
            if let Some(folder) = item.folder.as_deref() {
                let folder = self.localized_tab_folder(folder);
                if let Some(MenuRow::Submenu { rows, .. }) = top
                    .iter_mut()
                    .find(|row| matches!(row, MenuRow::Submenu { label, .. } if label == &folder))
                {
                    rows.push(row);
                } else {
                    top.push(MenuRow::Submenu {
                        label: folder,
                        rows: vec![row],
                    });
                }
            } else {
                top.push(row);
            }
        }
        // Normalise separators at the edges of submenus and the top level.
        for row in &mut top {
            if let MenuRow::Submenu { rows, .. } = row {
                while matches!(rows.last(), Some(MenuRow::Separator)) {
                    rows.pop();
                }
                while matches!(rows.first(), Some(MenuRow::Separator)) {
                    rows.remove(0);
                }
            }
        }
        top.retain(|row| !matches!(row, MenuRow::Submenu { rows, .. } if rows.is_empty()));
        while matches!(top.last(), Some(MenuRow::Separator)) {
            top.pop();
        }
        if top.is_empty() {
            default_rows.to_vec()
        } else {
            top
        }
    }

    pub(super) fn render_tab_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(menu) = self.tab_menu else {
            return div().into_any_element();
        };
        let top_rows = self.tab_menu_rows(menu.index, cx);
        let viewport = window.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);

        let mut offsets: Vec<f32> = Vec::with_capacity(top_rows.len());
        let mut cursor = 5.0_f32;
        for row in &top_rows {
            offsets.push(cursor);
            cursor += row.height();
        }
        let estimated_height = cursor + 14.0;
        let max_x = (vw - MENU_WIDTH - 4.0).max(4.0);
        let max_y = (vh - estimated_height - 4.0).max(4.0);
        let menu_x = f32::from(menu.pos.x).clamp(4.0, max_x);
        let menu_y = f32::from(menu.pos.y).clamp(4.0, max_y);

        let mut submenu_offset: Option<f32> = None;
        let mut submenu_rows: Option<Vec<MenuRow>> = None;
        let mut top_children: Vec<gpui::AnyElement> = Vec::with_capacity(top_rows.len());
        for (row_index, row) in top_rows.into_iter().enumerate() {
            match row {
                MenuRow::Separator => top_children.push(
                    div()
                        .w_full()
                        .h(px(1.0))
                        .my(px(1.0))
                        .bg(rgb(theme::chrome_border()))
                        .into_any_element(),
                ),
                MenuRow::Info(label) => top_children.push(
                    div()
                        .id(("tab-menu-item", row_index))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(10.0))
                        .py(px(1.0))
                        .text_color(rgb(theme::text_muted()))
                        .child(div().w(px(12.0)))
                        .child(label)
                        .into_any_element(),
                ),
                MenuRow::Submenu { label, rows } => {
                    let is_open = menu.submenu == Some(row_index);
                    if is_open {
                        submenu_offset = Some(offsets[row_index]);
                        submenu_rows = Some(rows);
                    }
                    let mut row_el = div()
                        .id(("tab-menu-submenu", row_index))
                        .flex()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .px(px(10.0))
                        .py(px(1.0))
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                            if *hovered
                                && let Some(menu) = this.tab_menu.as_mut()
                                && menu.submenu != Some(row_index)
                            {
                                menu.submenu = Some(row_index);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            if let Some(menu) = this.tab_menu.as_mut() {
                                menu.submenu = Some(row_index);
                                cx.notify();
                            }
                        }))
                        .child(label)
                        .child("▸");
                    if is_open {
                        row_el = row_el.bg(rgb(theme::hover_bg()));
                    }
                    top_children.push(row_el.into_any_element());
                }
                MenuRow::Item {
                    label,
                    action,
                    checked,
                    enabled,
                } => top_children.push(self.render_menu_item(
                    ("tab-menu-item", row_index),
                    label,
                    checked,
                    enabled,
                    action,
                    true,
                    cx,
                )),
            }
        }

        let mut submenu_element: Option<gpui::AnyElement> = None;
        if let (Some(offset), Some(rows)) = (submenu_offset, submenu_rows) {
            let mut sub_cursor = 5.0_f32;
            let mut sub_children: Vec<gpui::AnyElement> = Vec::with_capacity(rows.len());
            for (row_index, row) in rows.into_iter().enumerate() {
                sub_cursor += row.height();
                match row {
                    MenuRow::Separator => sub_children.push(
                        div()
                            .w_full()
                            .h(px(1.0))
                            .my(px(1.0))
                            .bg(rgb(theme::chrome_border()))
                            .into_any_element(),
                    ),
                    MenuRow::Info(label) => sub_children.push(
                        div()
                            .id(("tab-submenu-item", row_index))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(10.0))
                            .py(px(1.0))
                            .text_color(rgb(theme::text_muted()))
                            .child(div().w(px(12.0)))
                            .child(label)
                            .into_any_element(),
                    ),
                    MenuRow::Submenu { label, .. } => sub_children.push(
                        div()
                            .px(px(10.0))
                            .py(px(1.0))
                            .opacity(0.4)
                            .child(label)
                            .into_any_element(),
                    ),
                    MenuRow::Item {
                        label,
                        action,
                        checked,
                        enabled,
                    } => sub_children.push(self.render_menu_item(
                        ("tab-submenu-item", row_index),
                        label,
                        checked,
                        enabled,
                        action,
                        false,
                        cx,
                    )),
                }
            }
            let sub_est_height = sub_cursor + 12.0;
            let mut sub_x = menu_x + MENU_WIDTH - 2.0;
            if sub_x + SUBMENU_WIDTH > vw - 4.0 {
                sub_x = (menu_x - SUBMENU_WIDTH + 2.0).max(4.0);
            }
            let sub_y = (menu_y + offset - 4.0).clamp(4.0, (vh - sub_est_height - 4.0).max(4.0));
            submenu_element = Some(
                div()
                    .id("tab-submenu")
                    .absolute()
                    .left(px(sub_x))
                    .top(px(sub_y))
                    .w(px(SUBMENU_WIDTH))
                    .py(px(MENU_PAD))
                    .flex()
                    .flex_col()
                    .bg(rgb(theme::panel_bg()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .rounded(px(4.0))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .on_mouse_down(MouseButton::Right, |_, _, _| {})
                    .children(sub_children)
                    .into_any_element(),
            );
        }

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
                    .left(px(menu_x))
                    .top(px(menu_y))
                    .w(px(MENU_WIDTH))
                    .py(px(MENU_PAD))
                    .flex()
                    .flex_col()
                    .bg(rgb(theme::panel_bg()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .rounded(px(4.0))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .on_mouse_down(MouseButton::Right, |_, _, _| {})
                    .children(top_children),
            )
            .children(submenu_element)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_menu_item(
        &self,
        id: impl Into<gpui::ElementId>,
        label: String,
        checked: bool,
        enabled: bool,
        action: TabMenuAction,
        clear_submenu_on_hover: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mut item = div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(1.0))
            .rounded_md()
            .child(div().w(px(12.0)).child(if checked { "✓" } else { "" }))
            .child(label);
        if enabled {
            item = item
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::hover_bg())))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.tab_menu = None;
                    this.run_tab_menu_action(action, window, cx);
                }));
        } else {
            item = item.opacity(0.4);
        }
        if clear_submenu_on_hover {
            item = item.on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                if *hovered
                    && let Some(menu) = this.tab_menu.as_mut()
                    && menu.submenu.is_some()
                {
                    menu.submenu = None;
                    cx.notify();
                }
            }));
        }
        item.into_any_element()
    }
}

fn collect_menu_lookup(
    rows: &[MenuRow],
    map: &mut std::collections::HashMap<&'static str, MenuRow>,
) {
    for row in rows {
        match row {
            MenuRow::Item { action, .. } => {
                map.entry(action_key(*action))
                    .or_insert_with(|| row.clone());
            }
            MenuRow::Submenu { rows, .. } => collect_menu_lookup(rows, map),
            MenuRow::Info(_) | MenuRow::Separator => {}
        }
    }
}

/// Port-specific menu rows available to custom `tabContextMenu.xml` files via
/// `MenuItemName` even though upstream's default menu does not show them.
fn insert_custom_extensions(
    index: usize,
    copy_doc_id_label: &str,
    lookup: &mut std::collections::HashMap<&'static str, MenuRow>,
) {
    lookup.insert(
        "copy_doc_id",
        MenuRow::item(
            copy_doc_id_label.to_string(),
            true,
            TabMenuAction::CopyDocId(index),
        ),
    );
}

fn action_key(action: TabMenuAction) -> &'static str {
    match action {
        TabMenuAction::Close(_) => "close",
        TabMenuAction::CloseAllButThis(_) => "close_all_but_this",
        TabMenuAction::CloseAllButPinned => "close_all_but_pinned",
        TabMenuAction::CloseAllToLeft(_) => "close_left",
        TabMenuAction::CloseAllToRight(_) => "close_right",
        TabMenuAction::CloseAllUnchanged => "close_unchanged",
        TabMenuAction::TogglePin(_) => "pin",
        TabMenuAction::Save(_) => "save",
        TabMenuAction::SaveAs(_) => "save_as",
        TabMenuAction::Reload(_) => "reload",
        TabMenuAction::OpenContainingFolder(_) => "open_folder",
        TabMenuAction::OpenContainingFolderCmd(_) => "open_cmd",
        TabMenuAction::OpenContainingFolderPowerShell(_) => "open_powershell",
        TabMenuAction::OpenContainingFolderAsWorkspace(_) => "open_workspace",
        TabMenuAction::OpenInDefaultViewer(_) => "open_viewer",
        TabMenuAction::Rename(_) => "rename",
        TabMenuAction::MoveToRecycleBin(_) => "trash",
        TabMenuAction::Print(_) => "print",
        TabMenuAction::ToggleReadOnly(_) => "toggle_readonly",
        TabMenuAction::ToggleFileReadOnly(_) => "toggle_file_readonly",
        TabMenuAction::CopyFullPath(_) => "copy_path",
        TabMenuAction::CopyFilename(_) => "copy_filename",
        TabMenuAction::CopyDirPath(_) => "copy_dir",
        TabMenuAction::CopyDocId(_) => "copy_doc_id",
        TabMenuAction::MoveToStart(_) => "move_start",
        TabMenuAction::MoveToEnd(_) => "move_end",
        TabMenuAction::MoveToOtherView(_) => "move_other_view",
        TabMenuAction::CloneToOtherView(_) => "clone_other_view",
        TabMenuAction::MoveToNewInstance(_) => "move_new_instance",
        TabMenuAction::OpenInNewInstance(_) => "open_new_instance",
        TabMenuAction::SetColor(_, Some(0)) => "color1",
        TabMenuAction::SetColor(_, Some(1)) => "color2",
        TabMenuAction::SetColor(_, Some(2)) => "color3",
        TabMenuAction::SetColor(_, Some(3)) => "color4",
        TabMenuAction::SetColor(_, Some(4)) => "color5",
        TabMenuAction::SetColor(_, Some(_)) => "color_other",
        TabMenuAction::SetColor(_, None) => "remove_color",
    }
}

fn xml_item_key(item: &npp_core::TabContextMenuItem) -> Option<&'static str> {
    if let Some(id) = item.id.as_deref()
        && id != "0"
    {
        return match id {
            "44048" => Some("pin"),
            _ => None,
        };
    }
    let name = item.menu_item.as_deref()?.trim();
    Some(match name {
        "Close" => "close",
        "Close All but Active Document" | "Close All BUT This" => "close_all_but_this",
        "Close All but Pinned Documents" => "close_all_but_pinned",
        "Close All to the Left" => "close_left",
        "Close All to the Right" => "close_right",
        "Close All Unchanged" => "close_unchanged",
        "Save" => "save",
        "Save As..." => "save_as",
        "Explorer" | "Open Containing Folder" | "Open Containing Folder in Explorer" => {
            "open_folder"
        }
        "cmd" => "open_cmd",
        "PowerShell" => "open_powershell",
        "Folder as Workspace" => "open_workspace",
        "Open in Default Viewer" => "open_viewer",
        "Rename" | "Rename..." => "rename",
        "Move to Recycle Bin" => "trash",
        "Reload" | "Reload from Disk" => "reload",
        "Print" | "Print..." => "print",
        "Read-Only in Notepad++" | "Read-Only on Current Document" => "toggle_readonly",
        "Read-Only Attribute in Windows" => "toggle_file_readonly",
        "Copy Full File Path" | "Copy Current Full File Path" => "copy_path",
        "Copy Filename" | "Copy Current Filename" => "copy_filename",
        "Copy Current Dir. Path" => "copy_dir",
        "Copy Document ID" => "copy_doc_id",
        "Move to Start" => "move_start",
        "Move to End" => "move_end",
        "Move to Other View" => "move_other_view",
        "Clone to Other View" => "clone_other_view",
        "Move to New Instance" => "move_new_instance",
        "Open in New Instance" => "open_new_instance",
        "Apply Color 1" => "color1",
        "Apply Color 2" => "color2",
        "Apply Color 3" => "color3",
        "Apply Color 4" => "color4",
        "Apply Color 5" => "color5",
        "Remove Color" => "remove_color",
        _ => return None,
    })
}

fn spawn_new_instance(path: Option<&std::path::Path>) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut command = std::process::Command::new(exe);
    command.arg("--new-instance");
    if let Some(path) = path {
        command.arg(path);
    }
    command.spawn().map(|_| ())
}

#[cfg(not(target_os = "windows"))]
fn move_to_trash(path: &std::path::Path) -> std::io::Result<()> {
    let status = std::process::Command::new("gio")
        .args(["trash", "--"])
        .arg(path)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "gio trash exited with {status}"
        )))
    }
}

#[cfg(target_os = "windows")]
fn move_to_trash(path: &std::path::Path) -> std::io::Result<()> {
    let escaped = path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{escaped}', 'OnlyErrorDialogs', 'SendToRecycleBin')"
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "powershell recycle exited with {status}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_copy_document_id_maps_to_extension_key() {
        let items = npp_core::parse_tab_context_menu(
            r#"<TabContextMenu><Item MenuEntryName="Edit" MenuItemName="Copy Document ID"/></TabContextMenu>"#,
        )
        .unwrap();
        assert_eq!(xml_item_key(&items[0]), Some("copy_doc_id"));
        let unknown = npp_core::parse_tab_context_menu(
            r#"<TabContextMenu><Item MenuItemName="No Such Command"/></TabContextMenu>"#,
        )
        .unwrap();
        assert_eq!(xml_item_key(&unknown[0]), None);
    }

    #[test]
    fn custom_extensions_expose_copy_document_id_row() {
        let mut lookup = std::collections::HashMap::new();
        insert_custom_extensions(3, "Copy Document ID", &mut lookup);
        match lookup.get("copy_doc_id").expect("copy_doc_id row") {
            MenuRow::Item {
                label,
                action,
                enabled,
                ..
            } => {
                assert_eq!(label, "Copy Document ID");
                assert!(matches!(action, TabMenuAction::CopyDocId(3)));
                assert!(*enabled);
            }
            _ => panic!("expected item row"),
        }
    }
}
