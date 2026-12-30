//! Project Panel 1/2/3 (upstream `WinControls/ProjectPanel`).
//!
//! Each panel holds one project workspace XML tree. The panel toolbar has the
//! upstream Workspace / Edit dropdown buttons, and project files can be
//! searched/replaced through Find in Files by enabling the panel chips.

use std::collections::BTreeSet;

use super::*;
use npp_core::project::{ProjectEntry, ProjectWorkspace, project_folder_from_directory};

/// Selection inside one project panel tree.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum ProjectSelection {
    Project(usize),
    Entry { project: usize, path: Vec<usize> },
}

/// State of one of the three Project Panels.
#[derive(Clone, Default)]
pub(super) struct ProjectPanelState {
    pub(super) workspace: ProjectWorkspace,
    pub(super) path: Option<PathBuf>,
    pub(super) dirty: bool,
    pub(super) loaded: bool,
    pub(super) load_failed: bool,
    pub(super) revision: u64,
    pub(super) expanded: BTreeSet<String>,
    pub(super) selection: Option<ProjectSelection>,
    pub(super) status: String,
}

impl ProjectPanelState {
    pub(super) fn from_config_path(path: &str) -> Self {
        Self {
            path: (!path.trim().is_empty()).then(|| PathBuf::from(path)),
            ..Self::default()
        }
    }
}

/// Rename / Modify File Path dialog state.
#[derive(Clone)]
pub(super) enum ProjectDialog {
    Rename {
        panel: usize,
        selection: ProjectSelection,
    },
    ModifyPath {
        panel: usize,
        selection: ProjectSelection,
    },
}

/// Open context menu on a Project Panel row (or the workspace background).
#[derive(Clone)]
pub(super) struct ProjectMenu {
    pub(super) panel: usize,
    pub(super) selection: Option<ProjectSelection>,
    pub(super) pos: gpui::Point<gpui::Pixels>,
}

/// Action requested from the dirty-workspace confirmation prompt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ProjectWorkspaceAction {
    New,
    Open,
}

impl ProjectWorkspaceAction {
    fn title_key(self) -> &'static str {
        match self {
            Self::New => "project.new_workspace",
            Self::Open => "project.open_workspace",
        }
    }
}

/// Pending Yes / No / Cancel prompt before New / Open replaces a dirty
/// workspace (upstream `ProjectPanelNewDoSaveDirtyWsOrNot` /
/// `ProjectPanelOpenDoSaveDirtyWsOrNot`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct ProjectDirtyPrompt {
    pub(super) panel: usize,
    pub(super) action: ProjectWorkspaceAction,
}

/// Answer chosen in the dirty-workspace prompt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ProjectDirtyChoice {
    Save,
    Discard,
    Cancel,
}

/// What to do after a dirty-workspace prompt answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ProjectDirtyStep {
    /// Continue with the requested workspace action.
    Run {
        action: ProjectWorkspaceAction,
        discard: bool,
    },
    /// Save to the current path, then run the action if the save succeeds.
    SaveExisting(ProjectWorkspaceAction),
    /// Ask for a path, save, then run the action if the save succeeds.
    SaveAs(ProjectWorkspaceAction),
    /// Cancel or refuse the action (save failure / load_failed).
    Abort,
}

/// Pure decision table for the dirty-workspace prompt answer.
fn plan_project_dirty_choice(
    action: ProjectWorkspaceAction,
    choice: ProjectDirtyChoice,
    has_path: bool,
    load_failed: bool,
) -> ProjectDirtyStep {
    match choice {
        ProjectDirtyChoice::Cancel => ProjectDirtyStep::Abort,
        ProjectDirtyChoice::Discard => ProjectDirtyStep::Run {
            action,
            discard: true,
        },
        ProjectDirtyChoice::Save => {
            if load_failed {
                ProjectDirtyStep::Abort
            } else if has_path {
                ProjectDirtyStep::SaveExisting(action)
            } else {
                ProjectDirtyStep::SaveAs(action)
            }
        }
    }
}

/// Whether the dirty-workspace prompt may accept Yes / No / Cancel right now.
fn project_dirty_prompt_accepts_input(inflight: bool) -> bool {
    !inflight
}

/// Node kind used to pick the Edit dropdown menu (upstream `getMenuHandler`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ProjectNodeKind {
    Project,
    Folder,
    File,
}

/// Resolve the selected tree item to the menu variant it should show.
fn selection_node_kind(
    workspace: &ProjectWorkspace,
    selection: &Option<ProjectSelection>,
) -> Option<ProjectNodeKind> {
    match selection {
        None => None,
        Some(ProjectSelection::Project(project)) => workspace
            .projects
            .get(*project)
            .map(|_| ProjectNodeKind::Project),
        Some(ProjectSelection::Entry { project, path }) => match workspace.entry(*project, path)? {
            ProjectEntry::Folder(_) => Some(ProjectNodeKind::Folder),
            ProjectEntry::File(_) => Some(ProjectNodeKind::File),
        },
    }
}

/// Static description of one Project Panel menu row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ProjectMenuEntry {
    Item {
        label_key: &'static str,
        action: ProjectMenuAction,
    },
    Separator,
}

fn workspace_menu_entries() -> Vec<ProjectMenuEntry> {
    vec![
        ProjectMenuEntry::Item {
            label_key: "project.new_workspace",
            action: ProjectMenuAction::NewWorkspace,
        },
        ProjectMenuEntry::Item {
            label_key: "project.open_workspace",
            action: ProjectMenuAction::OpenWorkspace,
        },
        ProjectMenuEntry::Item {
            label_key: "project.reload_workspace",
            action: ProjectMenuAction::ReloadWorkspace,
        },
        ProjectMenuEntry::Item {
            label_key: "project.save_workspace",
            action: ProjectMenuAction::SaveWorkspace,
        },
        ProjectMenuEntry::Item {
            label_key: "project.save_as_workspace",
            action: ProjectMenuAction::SaveAsWorkspace,
        },
        ProjectMenuEntry::Item {
            label_key: "project.save_copy_as",
            action: ProjectMenuAction::SaveCopyAsWorkspace,
        },
        ProjectMenuEntry::Separator,
        ProjectMenuEntry::Item {
            label_key: "project.add_new_project",
            action: ProjectMenuAction::AddProject,
        },
        ProjectMenuEntry::Separator,
        ProjectMenuEntry::Item {
            label_key: "project.find_in_projects",
            action: ProjectMenuAction::FindInProjects,
        },
    ]
}

fn edit_menu_entries(kind: ProjectNodeKind) -> Vec<ProjectMenuEntry> {
    match kind {
        ProjectNodeKind::File => vec![
            ProjectMenuEntry::Item {
                label_key: "project.move_up",
                action: ProjectMenuAction::MoveUp,
            },
            ProjectMenuEntry::Item {
                label_key: "project.move_down",
                action: ProjectMenuAction::MoveDown,
            },
            ProjectMenuEntry::Separator,
            ProjectMenuEntry::Item {
                label_key: "project.rename",
                action: ProjectMenuAction::Rename,
            },
            ProjectMenuEntry::Item {
                label_key: "project.remove",
                action: ProjectMenuAction::Remove,
            },
            ProjectMenuEntry::Item {
                label_key: "project.modify_file_path",
                action: ProjectMenuAction::ModifyPath,
            },
        ],
        ProjectNodeKind::Project | ProjectNodeKind::Folder => vec![
            ProjectMenuEntry::Item {
                label_key: "project.move_up",
                action: ProjectMenuAction::MoveUp,
            },
            ProjectMenuEntry::Item {
                label_key: "project.move_down",
                action: ProjectMenuAction::MoveDown,
            },
            ProjectMenuEntry::Separator,
            ProjectMenuEntry::Item {
                label_key: "project.rename",
                action: ProjectMenuAction::Rename,
            },
            ProjectMenuEntry::Item {
                label_key: "project.add_folder_menu",
                action: ProjectMenuAction::AddFolder,
            },
            ProjectMenuEntry::Item {
                label_key: "project.add_files_menu",
                action: ProjectMenuAction::AddFiles,
            },
            ProjectMenuEntry::Item {
                label_key: "project.add_dir_menu",
                action: ProjectMenuAction::AddDir,
            },
            ProjectMenuEntry::Item {
                label_key: "project.remove",
                action: ProjectMenuAction::Remove,
            },
        ],
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ProjectMenuAction {
    NewWorkspace,
    OpenWorkspace,
    ReloadWorkspace,
    SaveWorkspace,
    SaveAsWorkspace,
    SaveCopyAsWorkspace,
    AddProject,
    FindInProjects,
    Rename,
    MoveUp,
    MoveDown,
    AddFolder,
    AddFiles,
    AddDir,
    Remove,
    ModifyPath,
}

struct ProjectMenuRow {
    label: String,
    action: Option<ProjectMenuAction>,
    enabled: bool,
}

impl ProjectMenuRow {
    fn item(label: impl Into<String>, action: ProjectMenuAction, enabled: bool) -> Self {
        Self {
            label: label.into(),
            action: Some(action),
            enabled,
        }
    }

    fn separator() -> Self {
        Self {
            label: String::new(),
            action: None,
            enabled: false,
        }
    }
}

#[derive(Clone)]
struct ProjectDrag {
    panel: usize,
    project: usize,
    path: Vec<usize>,
    label: String,
}

struct ProjectDragPreview {
    label: String,
}

impl Render for ProjectDragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(3.0))
            .rounded_md()
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::accent()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(self.label.clone())
    }
}

fn project_key(project: usize) -> String {
    format!("p{project}")
}

fn folder_key(project: usize, path: &[usize]) -> String {
    let joined = path
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("/");
    format!("p{project}/{joined}")
}

fn container_key(project: usize, parent: &[usize]) -> String {
    if parent.is_empty() {
        project_key(project)
    } else {
        folder_key(project, parent)
    }
}

/// Expansion keys needed to reveal `parent` (project root plus each ancestor).
fn expansion_keys_for_ancestors(project: usize, parent: &[usize]) -> Vec<String> {
    let mut keys = Vec::with_capacity(parent.len() + 1);
    keys.push(project_key(project));
    for depth in 1..=parent.len() {
        keys.push(folder_key(project, &parent[..depth]));
    }
    keys
}

fn project_target(
    workspace: &ProjectWorkspace,
    selection: &Option<ProjectSelection>,
) -> Option<(usize, Vec<usize>)> {
    match selection {
        None => None,
        Some(ProjectSelection::Project(project)) => workspace
            .projects
            .get(*project)
            .map(|_| (*project, Vec::new())),
        Some(ProjectSelection::Entry { project, path }) => match workspace.entry(*project, path)? {
            ProjectEntry::Folder(_) => Some((*project, path.clone())),
            ProjectEntry::File(_) => {
                Some((*project, path[..path.len().saturating_sub(1)].to_vec()))
            }
        },
    }
}

struct ProjectRow {
    key: String,
    label: String,
    depth: usize,
    marker: &'static str,
    marker_color: Option<u32>,
    selected: bool,
    selection: ProjectSelection,
    file: Option<PathBuf>,
    missing: bool,
    toggle_key: Option<String>,
    can_drop: bool,
    drag_target: Option<(usize, Vec<usize>)>,
}

fn collect_project_rows(
    workspace: &ProjectWorkspace,
    expanded: &BTreeSet<String>,
    selection: &Option<ProjectSelection>,
    rows: &mut Vec<ProjectRow>,
) {
    for (project_index, project) in workspace.projects.iter().enumerate() {
        let key = project_key(project_index);
        let is_expanded = expanded.contains(&key);
        rows.push(ProjectRow {
            key: key.clone(),
            label: project.name.clone(),
            depth: 0,
            marker: if is_expanded { "▾" } else { "▸" },
            marker_color: None,
            selected: selection.as_ref() == Some(&ProjectSelection::Project(project_index)),
            selection: ProjectSelection::Project(project_index),
            file: None,
            missing: false,
            toggle_key: Some(key.clone()),
            can_drop: true,
            drag_target: None,
        });
        if is_expanded {
            collect_entry_rows(
                &project.entries,
                project_index,
                &mut Vec::new(),
                1,
                expanded,
                selection,
                rows,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_entry_rows(
    entries: &[ProjectEntry],
    project: usize,
    parent_path: &mut Vec<usize>,
    depth: usize,
    expanded: &BTreeSet<String>,
    selection: &Option<ProjectSelection>,
    rows: &mut Vec<ProjectRow>,
) {
    for (index, entry) in entries.iter().enumerate() {
        parent_path.push(index);
        let path = parent_path.clone();
        let selected = selection.as_ref()
            == Some(&ProjectSelection::Entry {
                project,
                path: path.clone(),
            });
        match entry {
            ProjectEntry::Folder(folder) => {
                let key = folder_key(project, &path);
                let is_expanded = expanded.contains(&key);
                rows.push(ProjectRow {
                    key: key.clone(),
                    label: folder.name.clone(),
                    depth,
                    marker: if is_expanded { "▾" } else { "▸" },
                    marker_color: None,
                    selected,
                    selection: ProjectSelection::Entry {
                        project,
                        path: path.clone(),
                    },
                    file: None,
                    missing: false,
                    toggle_key: Some(key.clone()),
                    can_drop: true,
                    drag_target: Some((project, path)),
                });
                if is_expanded {
                    collect_entry_rows(
                        &folder.entries,
                        project,
                        parent_path,
                        depth + 1,
                        expanded,
                        selection,
                        rows,
                    );
                }
            }
            ProjectEntry::File(file) => {
                let missing = file.is_missing();
                rows.push(ProjectRow {
                    key: folder_key(project, &path),
                    label: entry.label(),
                    depth,
                    marker: if missing { "⚠" } else { "·" },
                    marker_color: missing.then(theme::spell_error),
                    selected,
                    selection: ProjectSelection::Entry {
                        project,
                        path: path.clone(),
                    },
                    file: Some(file.path.clone()),
                    missing,
                    toggle_key: None,
                    can_drop: false,
                    drag_target: Some((project, path)),
                });
            }
        }
        parent_path.pop();
    }
}

fn unique_child_name(
    workspace: &ProjectWorkspace,
    project: usize,
    parent: &[usize],
    prefix: &str,
) -> String {
    let entries = workspace.container_entries(project, parent).unwrap_or(&[]);
    let mut n = entries.len() + 1;
    loop {
        let candidate = format!("{prefix} {n}");
        let exists = entries.iter().any(|entry| match entry {
            ProjectEntry::Folder(folder) => folder.name == candidate,
            ProjectEntry::File(_) => false,
        });
        if !exists {
            return candidate;
        }
        n += 1;
    }
}

/// Validate a rename value before mutating the workspace (upstream label
/// editing rejects empty labels; file labels must stay a single path
/// component).
fn valid_project_name(value: &str, is_file: bool) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 255 {
        return false;
    }
    if trimmed.chars().any(char::is_control) {
        return false;
    }
    if is_file && (trimmed == "." || trimmed == ".." || trimmed.contains(['/', '\\'])) {
        return false;
    }
    true
}

fn remap_expanded_entry_swap(
    expanded: &mut BTreeSet<String>,
    project: usize,
    parent: &[usize],
    a: usize,
    b: usize,
) {
    let prefix = format!("{}/", container_key(project, parent));
    let mut remapped = Vec::new();
    for key in expanded.iter() {
        let Some(rest) = key.strip_prefix(&prefix) else {
            continue;
        };
        let mut parts: Vec<&str> = rest.split('/').collect();
        let Ok(index) = parts[0].parse::<usize>() else {
            continue;
        };
        let mapped = if index == a {
            b
        } else if index == b {
            a
        } else {
            index
        };
        if mapped != index {
            parts[0] = ""; // placeholder replaced below
            let mut new_key = format!("{prefix}{mapped}");
            for part in &parts[1..] {
                new_key.push('/');
                new_key.push_str(part);
            }
            remapped.push((key.clone(), new_key));
        }
    }
    for (old, _) in &remapped {
        expanded.remove(old);
    }
    for (_, new) in remapped {
        expanded.insert(new);
    }
}

fn remap_expanded_project_swap(expanded: &mut BTreeSet<String>, a: usize, b: usize) {
    let mut remapped = Vec::new();
    for key in expanded.iter() {
        let Some(rest) = key.strip_prefix('p') else {
            continue;
        };
        let (number, tail) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        let Ok(index) = number.parse::<usize>() else {
            continue;
        };
        let mapped = if index == a {
            b
        } else if index == b {
            a
        } else {
            index
        };
        if mapped != index {
            remapped.push((key.clone(), format!("p{mapped}{tail}")));
        }
    }
    for (old, _) in &remapped {
        expanded.remove(old);
    }
    for (_, new) in remapped {
        expanded.insert(new);
    }
}

fn save_project_panel_config(app: &mut NotepadApp, cx: &mut Context<NotepadApp>) {
    app.config.project_panel_workspaces = std::array::from_fn(|index| {
        app.project_panels[index]
            .path
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let _ = app.config.save();
    cx.notify();
}

impl NotepadApp {
    pub(super) fn any_project_panel_open(&self) -> bool {
        self.project_panels_open.iter().any(|open| *open)
    }

    pub(super) fn toggle_project_panel(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.project_panels.len() {
            return;
        }
        if self.project_panels_open[index] && self.active_project_panel == index {
            self.project_panels_open[index] = false;
            if let Some(next) =
                (0..self.project_panels.len()).find(|panel| self.project_panels_open[*panel])
            {
                self.active_project_panel = next;
                self.ensure_project_panel_loaded(next, cx);
            }
        } else {
            self.project_panels_open[index] = true;
            self.active_project_panel = index;
            self.ensure_project_panel_loaded(index, cx);
        }
        cx.notify();
    }

    pub(super) fn ensure_project_panel_loaded(&mut self, index: usize, _cx: &mut Context<Self>) {
        if self.project_panels[index].loaded {
            return;
        }
        self.project_panels[index].loaded = true;
        let Some(path) = self.project_panels[index].path.clone() else {
            return;
        };
        match ProjectWorkspace::load(&path) {
            Ok(workspace) => {
                let message = loc_format(
                    self.loc.get("project.loaded"),
                    &[&path.display().to_string()],
                );
                let state = &mut self.project_panels[index];
                state.workspace = workspace;
                state.load_failed = false;
                state.status = message;
            }
            Err(err) => {
                let message = loc_format(self.loc.get("project.load_failed"), &[&err.to_string()]);
                let state = &mut self.project_panels[index];
                state.workspace = ProjectWorkspace::default();
                state.load_failed = true;
                state.status = message;
            }
        }
    }

    pub(super) fn project_panel_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        if self.project_panels[index].dirty {
            self.open_project_dirty_prompt(index, ProjectWorkspaceAction::New, window, cx);
            return;
        }
        self.reset_project_panel(index, cx);
    }

    pub(super) fn project_panel_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        if self.project_panels[index].dirty {
            self.open_project_dirty_prompt(index, ProjectWorkspaceAction::Open, window, cx);
            return;
        }
        self.pick_project_panel_file(index, false, cx);
    }

    fn reset_project_panel(&mut self, index: usize, cx: &mut Context<Self>) {
        let status = self.loc.get("project.new_status").to_string();
        let state = &mut self.project_panels[index];
        state.workspace = ProjectWorkspace::default();
        state.path = None;
        state.dirty = false;
        state.loaded = true;
        state.load_failed = false;
        state.revision = state.revision.wrapping_add(1);
        state.expanded.clear();
        state.selection = None;
        state.status = status;
        save_project_panel_config(self, cx);
    }

    fn open_project_dirty_prompt(
        &mut self,
        panel: usize,
        action: ProjectWorkspaceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_menu = None;
        self.project_dirty_prompt = Some(ProjectDirtyPrompt { panel, action });
        // Move keyboard focus away from the editor so typing cannot edit the
        // document behind the modal dirty-workspace prompt.
        window.focus(&self.project_panel_focus, cx);
        cx.notify();
    }

    fn run_project_workspace_action(
        &mut self,
        panel: usize,
        action: ProjectWorkspaceAction,
        discard: bool,
        cx: &mut Context<Self>,
    ) {
        match action {
            ProjectWorkspaceAction::New => self.reset_project_panel(panel, cx),
            ProjectWorkspaceAction::Open => self.pick_project_panel_file(panel, discard, cx),
        }
    }

    fn pick_project_panel_file(
        &mut self,
        index: usize,
        discard_unsaved: bool,
        cx: &mut Context<Self>,
    ) {
        let dialog =
            rfd::FileDialog::new().add_filter(self.loc.get("project.dialog_filter"), &["xml"]);
        let task = super::file_dialogs::pick_file(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.load_project_panel_file(index, path, discard_unsaved, cx);
            });
        })
        .detach();
    }

    fn load_project_panel_file(
        &mut self,
        index: usize,
        path: PathBuf,
        discard_unsaved: bool,
        cx: &mut Context<Self>,
    ) {
        if self.project_panels[index].dirty && !discard_unsaved {
            self.project_panels[index].status = self.loc.get("project.unsaved_block").to_string();
            cx.notify();
            return;
        }
        match ProjectWorkspace::load(&path) {
            Ok(workspace) => {
                let status = loc_format(
                    self.loc.get("project.loaded"),
                    &[&path.display().to_string()],
                );
                let state = &mut self.project_panels[index];
                state.workspace = workspace;
                state.path = Some(path.clone());
                state.dirty = false;
                state.loaded = true;
                state.load_failed = false;
                state.revision = state.revision.wrapping_add(1);
                state.expanded.clear();
                state.selection = None;
                state.status = status;
                npp_core::logging::info(
                    "project",
                    format!("loaded {}", npp_core::logging::redact_path(&path)),
                );
                save_project_panel_config(self, cx);
            }
            Err(err) => {
                self.project_panels[index].status =
                    loc_format(self.loc.get("project.load_failed"), &[&err.to_string()]);
                cx.notify();
            }
        }
    }

    pub(super) fn project_panel_save(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        if self.project_panels[index].load_failed {
            self.project_panels[index].status = self.loc.get("project.save_blocked").to_string();
            cx.notify();
            return;
        }
        let Some(path) = self.project_panels[index].path.clone() else {
            self.project_panel_save_as(cx);
            return;
        };
        self.save_project_panel_to(index, path, cx);
    }

    pub(super) fn project_panel_save_as(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let default_name = self.project_panels[index]
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project.xml".to_string());
        let dialog = rfd::FileDialog::new()
            .add_filter(self.loc.get("project.dialog_filter"), &["xml"])
            .set_file_name(default_name);
        let task = super::file_dialogs::save_file(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.save_project_panel_to(index, path, cx);
            });
        })
        .detach();
    }

    /// Save a copy of the workspace XML to a different path without changing
    /// the active workspace path or dirty state (upstream Save a Copy As).
    pub(super) fn project_panel_save_copy_as(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        if self.project_panels[index].load_failed {
            self.project_panels[index].status = self.loc.get("project.save_blocked").to_string();
            cx.notify();
            return;
        }
        let default_name = self.project_panels[index]
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project.xml".to_string());
        let dialog = rfd::FileDialog::new()
            .add_filter(self.loc.get("project.dialog_filter"), &["xml"])
            .set_file_name(default_name);
        let task = super::file_dialogs::save_file(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let result = this.project_panels[index].workspace.save_copy(&path);
                let status = match result {
                    Ok(()) => {
                        npp_core::logging::info(
                            "project",
                            format!("saved copy {}", npp_core::logging::redact_path(&path)),
                        );
                        loc_format(
                            this.loc.get("project.copy_saved"),
                            &[&path.display().to_string()],
                        )
                    }
                    Err(err) => {
                        loc_format(this.loc.get("project.copy_failed"), &[&err.to_string()])
                    }
                };
                this.project_panels[index].status = status;
                cx.notify();
            });
        })
        .detach();
    }

    fn save_project_panel_to(&mut self, index: usize, path: PathBuf, cx: &mut Context<Self>) {
        let result = self.project_panels[index].workspace.save(&path);
        match result {
            Ok(()) => {
                let status = loc_format(
                    self.loc.get("project.saved"),
                    &[&path.display().to_string()],
                );
                let state = &mut self.project_panels[index];
                state.path = Some(path.clone());
                state.dirty = false;
                state.loaded = true;
                state.load_failed = false;
                state.status = status;
                npp_core::logging::info(
                    "project",
                    format!("saved {}", npp_core::logging::redact_path(&path)),
                );
                save_project_panel_config(self, cx);
            }
            Err(err) => {
                self.project_panels[index].status =
                    loc_format(self.loc.get("project.save_failed"), &[&err.to_string()]);
                cx.notify();
            }
        }
    }

    pub(super) fn project_panel_reload(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        if let Some(path) = self.project_panels[index].path.clone() {
            match ProjectWorkspace::load(&path) {
                Ok(workspace) => {
                    let status = loc_format(
                        self.loc.get("project.loaded"),
                        &[&path.display().to_string()],
                    );
                    let state = &mut self.project_panels[index];
                    state.workspace = workspace;
                    state.dirty = false;
                    state.loaded = true;
                    state.load_failed = false;
                    state.revision = state.revision.wrapping_add(1);
                    state.expanded.clear();
                    state.selection = None;
                    state.status = status;
                }
                Err(err) => {
                    let status =
                        loc_format(self.loc.get("project.load_failed"), &[&err.to_string()]);
                    self.project_panels[index].status = status;
                }
            }
        } else {
            let status = self.loc.get("project.new_status").to_string();
            let state = &mut self.project_panels[index];
            state.workspace = ProjectWorkspace::default();
            state.dirty = false;
            state.loaded = true;
            state.load_failed = false;
            state.revision = state.revision.wrapping_add(1);
            state.expanded.clear();
            state.selection = None;
            state.status = status;
            save_project_panel_config(self, cx);
        }
        cx.notify();
    }

    pub(super) fn project_panel_add_project(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let status = self.loc.get("project.added_project").to_string();
        let loc = self.loc.clone();
        let state = &mut self.project_panels[index];
        let mut n = state.workspace.projects.len() + 1;
        loop {
            let name = loc_format(loc.get("project.default_name"), &[&n.to_string()]);
            if !state.workspace.projects.iter().any(|p| p.name == name) {
                let project = state.workspace.add_project(name);
                state.expanded.insert(project_key(project));
                state.selection = Some(ProjectSelection::Project(project));
                state.dirty = true;
                state.revision = state.revision.wrapping_add(1);
                state.status = status;
                break;
            }
            n += 1;
        }
        cx.notify();
    }

    pub(super) fn project_panel_add_folder(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let Some((project, parent)) = project_target(
            &self.project_panels[index].workspace,
            &self.project_panels[index].selection,
        ) else {
            self.project_panels[index].status = self.loc.get("project.select_target").to_string();
            cx.notify();
            return;
        };
        let name = unique_child_name(
            &self.project_panels[index].workspace,
            project,
            &parent,
            self.loc.get("project.default_folder"),
        );
        let status = self.loc.get("project.added_folder").to_string();
        let state = &mut self.project_panels[index];
        let Some(path) = state.workspace.add_folder(project, &parent, name) else {
            state.status = self.loc.get("project.select_target").to_string();
            cx.notify();
            return;
        };
        state.expanded.insert(container_key(project, &parent));
        state.selection = Some(ProjectSelection::Entry { project, path });
        state.dirty = true;
        state.revision = state.revision.wrapping_add(1);
        state.status = status;
        cx.notify();
    }

    pub(super) fn project_panel_add_files(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let Some((project, parent)) = project_target(
            &self.project_panels[index].workspace,
            &self.project_panels[index].selection,
        ) else {
            self.project_panels[index].status = self.loc.get("project.select_target").to_string();
            cx.notify();
            return;
        };
        let revision = self.project_panels[index].revision;
        let dialog = rfd::FileDialog::new();
        let task = super::file_dialogs::pick_files(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(files) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.project_panels[index].revision != revision {
                    let status = this.loc.get("project.changed_during_add").to_string();
                    this.project_panels[index].status = status;
                    cx.notify();
                    return;
                }
                let state = &mut this.project_panels[index];
                let mut added = 0usize;
                for file in files {
                    if state.workspace.add_file(project, &parent, file).is_some() {
                        added += 1;
                    }
                }
                if added > 0 {
                    state.expanded.insert(container_key(project, &parent));
                    state.dirty = true;
                    state.revision = state.revision.wrapping_add(1);
                }
                state.status =
                    loc_format(this.loc.get("project.files_added"), &[&added.to_string()]);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn project_panel_add_directory(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let Some((project, parent)) = project_target(
            &self.project_panels[index].workspace,
            &self.project_panels[index].selection,
        ) else {
            self.project_panels[index].status = self.loc.get("project.select_target").to_string();
            cx.notify();
            return;
        };
        let revision = self.project_panels[index].revision;
        let dialog = rfd::FileDialog::new();
        let task = super::file_dialogs::pick_folder(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(dir) = task.await else {
                return;
            };
            let (name, folder) = cx
                .background_executor()
                .spawn(async move {
                    let name = dir
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| dir.display().to_string());
                    let folder = project_folder_from_directory(name.clone(), &dir);
                    (name, folder)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.project_panels[index].revision != revision {
                    let status = this.loc.get("project.changed_during_add").to_string();
                    this.project_panels[index].status = status;
                    cx.notify();
                    return;
                }
                let status = loc_format(this.loc.get("project.folder_added"), &[&name]);
                let state = &mut this.project_panels[index];
                if let Some(new_path) = state.workspace.add_folder_entry(project, &parent, folder) {
                    state.expanded.insert(container_key(project, &parent));
                    state.expanded.insert(folder_key(project, &new_path));
                    state.selection = Some(ProjectSelection::Entry {
                        project,
                        path: new_path,
                    });
                    state.dirty = true;
                    state.revision = state.revision.wrapping_add(1);
                    state.status = status;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn on_project_move_up(
        &mut self,
        _: &ProjectMoveUp,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.project_panel_move_selected_up(cx);
    }

    pub(super) fn on_project_move_down(
        &mut self,
        _: &ProjectMoveDown,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.project_panel_move_selected_down(cx);
    }

    pub(super) fn on_project_rename(
        &mut self,
        _: &ProjectRename,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.project_panel_rename_selected(window, cx);
    }

    pub(super) fn on_project_remove(
        &mut self,
        _: &ProjectRemove,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_dialog_open() {
            return;
        }
        self.project_panel_remove_selected(cx);
    }

    pub(super) fn project_panel_remove_selected(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let state = &mut self.project_panels[index];
        let Some(selection) = state.selection.take() else {
            state.status = self.loc.get("project.need_selection").to_string();
            cx.notify();
            return;
        };
        match selection {
            ProjectSelection::Project(project) => {
                state.workspace.remove_project(project);
            }
            ProjectSelection::Entry { project, path } => {
                state.workspace.remove_entry(project, &path);
            }
        }
        state.expanded.clear();
        state.dirty = true;
        state.revision = state.revision.wrapping_add(1);
        state.status = self.loc.get("project.removed").to_string();
        cx.notify();
    }

    fn project_panel_set_status(
        &mut self,
        index: usize,
        key_or_message: String,
        cx: &mut Context<Self>,
    ) {
        self.project_panels[index].status = key_or_message;
        cx.notify();
    }

    /// Open the rename dialog for the selected project/folder/file.
    pub(super) fn project_panel_rename_selected(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let Some(selection) = self.project_panels[index].selection.clone() else {
            let status = self.loc.get("project.select_edit_target").to_string();
            self.project_panel_set_status(index, status, cx);
            return;
        };
        let current = match &selection {
            ProjectSelection::Project(project) => self.project_panels[index]
                .workspace
                .projects
                .get(*project)
                .map(|project| project.name.clone()),
            ProjectSelection::Entry { project, path } => self.project_panels[index]
                .workspace
                .entry(*project, path)
                .map(ProjectEntry::label),
        };
        let Some(current) = current else {
            let status = self.loc.get("project.select_edit_target").to_string();
            self.project_panel_set_status(index, status, cx);
            return;
        };
        self.project_menu = None;
        self.project_input
            .update(cx, |input, cx| input.set_value(current, cx));
        self.project_dialog = Some(ProjectDialog::Rename {
            panel: index,
            selection,
        });
        let focus = self.project_input.focus_handle(cx);
        window.focus(&focus, cx);
        window.defer(cx, move |window, cx| {
            window.focus(&focus, cx);
        });
        cx.notify();
    }

    /// Open the Modify File Path dialog for the selected file.
    pub(super) fn project_panel_modify_selected_path(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let Some(selection) = self.project_panels[index].selection.clone() else {
            let status = self.loc.get("project.select_edit_target").to_string();
            self.project_panel_set_status(index, status, cx);
            return;
        };
        let ProjectSelection::Entry { project, path } = &selection else {
            let status = self.loc.get("project.modify_path_file_only").to_string();
            self.project_panel_set_status(index, status, cx);
            return;
        };
        let Some(ProjectEntry::File(file)) =
            self.project_panels[index].workspace.entry(*project, path)
        else {
            let status = self.loc.get("project.modify_path_file_only").to_string();
            self.project_panel_set_status(index, status, cx);
            return;
        };
        let current = file.path.to_string_lossy().into_owned();
        self.project_menu = None;
        self.project_input
            .update(cx, |input, cx| input.set_value(current, cx));
        self.project_dialog = Some(ProjectDialog::ModifyPath {
            panel: index,
            selection,
        });
        let focus = self.project_input.focus_handle(cx);
        window.focus(&focus, cx);
        window.defer(cx, move |window, cx| {
            window.focus(&focus, cx);
        });
        cx.notify();
    }

    pub(super) fn cancel_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_dialog = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(super) fn confirm_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.project_dialog.clone() else {
            return;
        };
        let value = self.project_input.read(cx).value().trim().to_string();
        match dialog {
            ProjectDialog::Rename { panel, selection } => {
                let is_file = matches!(
                    &selection,
                    ProjectSelection::Entry { project, path }
                        if matches!(
                            self.project_panels[panel].workspace.entry(*project, path),
                            Some(ProjectEntry::File(_))
                        )
                );
                if !valid_project_name(&value, is_file) {
                    let status = self.loc.get("project.rename_invalid").to_string();
                    self.project_panel_set_status(panel, status, cx);
                    return;
                }
                let success = match &selection {
                    ProjectSelection::Project(project) => self.project_panels[panel]
                        .workspace
                        .rename_project(*project, value.clone()),
                    ProjectSelection::Entry { project, path } => {
                        if is_file {
                            self.project_panels[panel].workspace.rename_file(
                                *project,
                                path,
                                value.clone(),
                            )
                        } else {
                            self.project_panels[panel].workspace.rename_folder(
                                *project,
                                path,
                                value.clone(),
                            )
                        }
                    }
                };
                if success {
                    let status = loc_format(self.loc.get("project.renamed"), &[&value]);
                    let state = &mut self.project_panels[panel];
                    state.dirty = true;
                    state.revision = state.revision.wrapping_add(1);
                    state.status = status;
                    self.project_dialog = None;
                    self.focus_active(window, cx);
                } else {
                    let status = self.loc.get("project.rename_invalid").to_string();
                    self.panel_status(panel, status, cx);
                }
            }
            ProjectDialog::ModifyPath { panel, selection } => {
                let ProjectSelection::Entry { project, path } = &selection else {
                    let status = self.loc.get("project.modify_path_file_only").to_string();
                    self.panel_status(panel, status, cx);
                    return;
                };
                if value.is_empty() {
                    let status = self.loc.get("project.path_empty").to_string();
                    self.panel_status(panel, status, cx);
                    return;
                }
                let workspace_file = self.project_panels[panel].path.clone();
                let resolved =
                    npp_core::project::resolve_file_input(&value, workspace_file.as_deref());
                let unchanged = matches!(
                    self.project_panels[panel].workspace.entry(*project, path),
                    Some(ProjectEntry::File(file)) if file.path == resolved
                );
                if unchanged {
                    self.project_dialog = None;
                    self.focus_active(window, cx);
                    cx.notify();
                    return;
                }
                let success = self.project_panels[panel].workspace.set_file_path(
                    *project,
                    path,
                    &value,
                    workspace_file.as_deref(),
                );
                if success {
                    let new_path = match self.project_panels[panel].workspace.entry(*project, path)
                    {
                        Some(ProjectEntry::File(file)) => file.path.display().to_string(),
                        _ => value.clone(),
                    };
                    let status = loc_format(self.loc.get("project.modified_path"), &[&new_path]);
                    let state = &mut self.project_panels[panel];
                    state.dirty = true;
                    state.revision = state.revision.wrapping_add(1);
                    state.status = status;
                    self.project_dialog = None;
                    self.focus_active(window, cx);
                } else {
                    let status = self.loc.get("project.path_empty").to_string();
                    self.panel_status(panel, status, cx);
                }
            }
        }
        cx.notify();
    }

    fn panel_status(&mut self, panel: usize, status: String, cx: &mut Context<Self>) {
        self.project_panels[panel].status = status;
        cx.notify();
    }

    pub(super) fn project_panel_move_selected_up(&mut self, cx: &mut Context<Self>) {
        self.project_panel_move_selected(true, cx);
    }

    pub(super) fn project_panel_move_selected_down(&mut self, cx: &mut Context<Self>) {
        self.project_panel_move_selected(false, cx);
    }

    fn project_panel_move_selected(&mut self, up: bool, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        let Some(selection) = self.project_panels[index].selection.clone() else {
            let status = self.loc.get("project.select_edit_target").to_string();
            self.project_panel_set_status(index, status, cx);
            return;
        };
        let moved = match &selection {
            ProjectSelection::Project(project) => {
                let project = *project;
                let moved = if up {
                    self.project_panels[index]
                        .workspace
                        .move_project_up(project)
                } else {
                    self.project_panels[index]
                        .workspace
                        .move_project_down(project)
                };
                if moved {
                    let new_index = if up { project - 1 } else { project + 1 };
                    let state = &mut self.project_panels[index];
                    remap_expanded_project_swap(&mut state.expanded, project, new_index);
                    state.selection = Some(ProjectSelection::Project(new_index));
                }
                moved
            }
            ProjectSelection::Entry { project, path } => {
                let project = *project;
                let path = path.clone();
                let moved = if up {
                    self.project_panels[index]
                        .workspace
                        .move_entry_up(project, &path)
                } else {
                    self.project_panels[index]
                        .workspace
                        .move_entry_down(project, &path)
                };
                if moved {
                    let Some(last) = path.last().copied() else {
                        return;
                    };
                    let new_last = if up { last - 1 } else { last + 1 };
                    let mut new_path = path.clone();
                    if let Some(slot) = new_path.last_mut() {
                        *slot = new_last;
                    }
                    let state = &mut self.project_panels[index];
                    remap_expanded_entry_swap(
                        &mut state.expanded,
                        project,
                        &path[..path.len().saturating_sub(1)],
                        last,
                        new_last,
                    );
                    state.selection = Some(ProjectSelection::Entry {
                        project,
                        path: new_path,
                    });
                }
                moved
            }
        };
        if moved {
            let status = self.loc.get("project.moved").to_string();
            let state = &mut self.project_panels[index];
            state.dirty = true;
            state.revision = state.revision.wrapping_add(1);
            state.status = status;
        } else {
            let status = self.loc.get("project.cannot_move").to_string();
            self.panel_status(index, status, cx);
        }
        cx.notify();
    }

    /// Complete a drag & drop move of a tree item into a project/folder.
    fn apply_project_drop(
        &mut self,
        panel: usize,
        drag: &ProjectDrag,
        target_project: usize,
        target_parent: Vec<usize>,
        cx: &mut Context<Self>,
    ) {
        if drag.panel != panel {
            return;
        }
        self.ensure_project_panel_loaded(panel, cx);
        let result = self.project_panels[panel].workspace.move_entry_between(
            drag.project,
            &drag.path,
            target_project,
            &target_parent,
        );
        match result {
            Some(new_path) => {
                let status = self.loc.get("project.moved").to_string();
                let state = &mut self.project_panels[panel];
                let new_parent = new_path[..new_path.len().saturating_sub(1)].to_vec();
                state.expanded.clear();
                state
                    .expanded
                    .extend(expansion_keys_for_ancestors(target_project, &new_parent));
                state.selection = Some(ProjectSelection::Entry {
                    project: target_project,
                    path: new_path,
                });
                state.dirty = true;
                state.revision = state.revision.wrapping_add(1);
                state.status = status;
                self.active_project_panel = panel;
                cx.notify();
            }
            None => {
                let status = self.loc.get("project.drop_invalid").to_string();
                self.panel_status(panel, status, cx);
            }
        }
    }

    pub(super) fn open_project_menu(
        &mut self,
        panel: usize,
        selection: ProjectSelection,
        pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.active_project_panel = panel;
        self.project_panels[panel].selection = Some(selection.clone());
        self.project_menu = Some(ProjectMenu {
            panel,
            selection: Some(selection),
            pos,
        });
        cx.notify();
    }

    pub(super) fn open_project_workspace_menu(
        &mut self,
        panel: usize,
        pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.active_project_panel = panel;
        self.project_menu = Some(ProjectMenu {
            panel,
            selection: None,
            pos,
        });
        cx.notify();
    }

    pub(super) fn open_project_toolbar_workspace_menu(
        &mut self,
        panel: usize,
        pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_project_workspace_menu(panel, pos, cx);
    }

    pub(super) fn open_project_toolbar_edit_menu(
        &mut self,
        panel: usize,
        pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.active_project_panel = panel;
        let selection = self.project_panels[panel].selection.clone();
        if selection_node_kind(&self.project_panels[panel].workspace, &selection).is_none() {
            return;
        }
        self.project_menu = Some(ProjectMenu {
            panel,
            selection,
            pos,
        });
        cx.notify();
    }

    fn menu_rows_from_entries(&self, entries: Vec<ProjectMenuEntry>) -> Vec<ProjectMenuRow> {
        entries
            .into_iter()
            .map(|entry| match entry {
                ProjectMenuEntry::Item { label_key, action } => {
                    ProjectMenuRow::item(self.loc.get(label_key).to_string(), action, true)
                }
                ProjectMenuEntry::Separator => ProjectMenuRow::separator(),
            })
            .collect()
    }

    fn project_menu_rows(&self, menu: &ProjectMenu) -> Vec<ProjectMenuRow> {
        let Some(kind) =
            selection_node_kind(&self.project_panels[menu.panel].workspace, &menu.selection)
        else {
            return self.workspace_menu_rows();
        };
        self.menu_rows_from_entries(edit_menu_entries(kind))
    }

    fn workspace_menu_rows(&self) -> Vec<ProjectMenuRow> {
        self.menu_rows_from_entries(workspace_menu_entries())
    }

    fn run_project_menu_action(
        &mut self,
        action: ProjectMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_menu = None;
        match action {
            ProjectMenuAction::NewWorkspace => self.project_panel_new(window, cx),
            ProjectMenuAction::OpenWorkspace => self.project_panel_open(window, cx),
            ProjectMenuAction::ReloadWorkspace => self.project_panel_reload(cx),
            ProjectMenuAction::SaveWorkspace => self.project_panel_save(cx),
            ProjectMenuAction::SaveAsWorkspace => self.project_panel_save_as(cx),
            ProjectMenuAction::SaveCopyAsWorkspace => self.project_panel_save_copy_as(cx),
            ProjectMenuAction::AddProject => self.project_panel_add_project(cx),
            ProjectMenuAction::FindInProjects => self.project_panel_find_in_projects(cx),
            ProjectMenuAction::Rename => self.project_panel_rename_selected(window, cx),
            ProjectMenuAction::MoveUp => self.project_panel_move_selected_up(cx),
            ProjectMenuAction::MoveDown => self.project_panel_move_selected_down(cx),
            ProjectMenuAction::AddFolder => self.project_panel_add_folder(cx),
            ProjectMenuAction::AddFiles => self.project_panel_add_files(cx),
            ProjectMenuAction::AddDir => self.project_panel_add_directory(cx),
            ProjectMenuAction::Remove => self.project_panel_remove_selected(cx),
            ProjectMenuAction::ModifyPath => self.project_panel_modify_selected_path(window, cx),
        }
    }

    pub(super) fn render_project_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(menu) = self.project_menu.clone() else {
            return div().into_any_element();
        };
        let rows = self.project_menu_rows(&menu);
        let viewport = window.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let width = 210.0_f32;
        let row_height = 20.0_f32;
        let estimated_height = rows.len() as f32 * row_height + 16.0;
        let menu_x = f32::from(menu.pos.x).clamp(4.0, (vw - width - 4.0).max(4.0));
        let menu_y = f32::from(menu.pos.y).clamp(4.0, (vh - estimated_height - 4.0).max(4.0));
        let children: Vec<gpui::AnyElement> = rows
            .into_iter()
            .map(|row| match row.action {
                None => div()
                    .w_full()
                    .h(px(1.0))
                    .my(px(2.0))
                    .bg(rgb(theme::chrome_border()))
                    .into_any_element(),
                Some(action) => {
                    let mut item = div()
                        .id(gpui::SharedString::from(format!(
                            "project-menu-item-{}",
                            action as usize
                        )))
                        .flex()
                        .items_center()
                        .h(px(row_height))
                        .px(px(10.0))
                        .rounded_md()
                        .child(row.label);
                    if row.enabled {
                        item = item
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::hover_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.run_project_menu_action(action, window, cx);
                            }));
                    } else {
                        item = item.opacity(0.4);
                    }
                    item.into_any_element()
                }
            })
            .collect();
        div()
            .id("project-menu-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.project_menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .id("project-menu")
                    .absolute()
                    .left(px(menu_x))
                    .top(px(menu_y))
                    .w(px(width))
                    .py(px(4.0))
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
                    .children(children),
            )
            .into_any_element()
    }

    pub(super) fn render_project_dialog(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(dialog) = self.project_dialog.clone() else {
            return div().into_any_element();
        };
        let (title, action_label) = match dialog {
            ProjectDialog::Rename { .. } => (
                self.loc.get("project.rename").to_string(),
                self.loc.get("project.rename").to_string(),
            ),
            ProjectDialog::ModifyPath { .. } => (
                self.loc.get("project.modify_path_title").to_string(),
                self.loc.get("button.ok").to_string(),
            ),
        };
        div()
            .key_context("ProjectDialog")
            .id("project-dialog-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.cancel_project_dialog(window, cx);
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-project")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(460.0))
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
                    .child(title)
                    .child(
                        div()
                            .h(px(text_input::INPUT_HEIGHT))
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .rounded_md()
                            .overflow_hidden()
                            .child(self.project_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "project-dialog-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.cancel_project_dialog(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                action_label,
                                "project-dialog-ok",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.confirm_project_dialog(window, cx);
                                }),
                            )),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn resolve_project_dirty_choice(
        &mut self,
        choice: ProjectDirtyChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !project_dirty_prompt_accepts_input(self.project_dirty_save_inflight) {
            return;
        }
        let Some(prompt) = self.project_dirty_prompt else {
            return;
        };
        let state = &self.project_panels[prompt.panel];
        let has_path = state.path.is_some();
        let load_failed = state.load_failed;
        let step = plan_project_dirty_choice(prompt.action, choice, has_path, load_failed);
        match step {
            ProjectDirtyStep::Abort => {
                if choice == ProjectDirtyChoice::Save && load_failed {
                    let status = self.loc.get("project.save_blocked").to_string();
                    self.project_panels[prompt.panel].status = status;
                }
                self.project_dirty_prompt = None;
                self.focus_active(window, cx);
                cx.notify();
            }
            ProjectDirtyStep::Run { action, discard } => {
                self.project_dirty_prompt = None;
                self.focus_active(window, cx);
                self.run_project_workspace_action(prompt.panel, action, discard, cx);
            }
            ProjectDirtyStep::SaveExisting(action) => {
                let Some(path) = self.project_panels[prompt.panel].path.clone() else {
                    self.project_dirty_prompt = None;
                    self.focus_active(window, cx);
                    cx.notify();
                    return;
                };
                self.save_project_panel_to(prompt.panel, path, cx);
                self.finish_project_dirty_save(prompt, action, cx);
                if self.project_dirty_prompt.is_none() {
                    self.focus_active(window, cx);
                }
            }
            ProjectDirtyStep::SaveAs(action) => {
                self.start_project_dirty_save_as(prompt, action, cx);
            }
        }
    }

    fn finish_project_dirty_save(
        &mut self,
        prompt: ProjectDirtyPrompt,
        action: ProjectWorkspaceAction,
        cx: &mut Context<Self>,
    ) {
        if !self.project_panels[prompt.panel].dirty {
            self.project_dirty_prompt = None;
            self.run_project_workspace_action(prompt.panel, action, false, cx);
        } else {
            self.project_dirty_prompt = None;
            cx.notify();
        }
    }

    fn start_project_dirty_save_as(
        &mut self,
        prompt: ProjectDirtyPrompt,
        action: ProjectWorkspaceAction,
        cx: &mut Context<Self>,
    ) {
        let index = prompt.panel;
        let default_name = self.project_panels[index]
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project.xml".to_string());
        let dialog = rfd::FileDialog::new()
            .add_filter(self.loc.get("project.dialog_filter"), &["xml"])
            .set_file_name(default_name);
        let task = super::file_dialogs::save_file(cx, dialog);
        self.project_dirty_save_inflight = true;
        cx.spawn(async move |this, cx| {
            let path = task.await;
            let _ = this.update(cx, |this, cx| {
                this.project_dirty_save_inflight = false;
                if this.project_dirty_prompt != Some(prompt) {
                    return;
                }
                let Some(path) = path else {
                    this.project_dirty_prompt = None;
                    this.project_dirty_restore_focus = true;
                    cx.notify();
                    return;
                };
                this.save_project_panel_to(index, path, cx);
                this.finish_project_dirty_save(prompt, action, cx);
                if this.project_dirty_prompt.is_none() {
                    this.project_dirty_restore_focus = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn cancel_project_dirty_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !project_dirty_prompt_accepts_input(self.project_dirty_save_inflight) {
            return;
        }
        if self.project_dirty_prompt.is_some() {
            self.project_dirty_prompt = None;
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    pub(super) fn render_project_dirty_confirm(
        &mut self,
        prompt: ProjectDirtyPrompt,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let title = self.loc.get(prompt.action.title_key()).to_string();
        let message = self.loc.get("project.save_changes").to_string();
        div()
            .key_context("ProjectDirtyConfirm")
            .id("project-dirty-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                div()
                    .w(px(460.0))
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
                    .child(div().text_base().child(title))
                    .child(message)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.yes").to_string(),
                                "project-dirty-yes",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.resolve_project_dirty_choice(
                                        ProjectDirtyChoice::Save,
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.no").to_string(),
                                "project-dirty-no",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.resolve_project_dirty_choice(
                                        ProjectDirtyChoice::Discard,
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "project-dirty-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.resolve_project_dirty_choice(
                                        ProjectDirtyChoice::Cancel,
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    ),
            )
            .into_any_element()
    }

    /// Check panels for unsaved workspaces before quitting. Returns `true`
    /// when no prompt is needed, `false` after opening the next prompt.
    pub(super) fn advance_project_quit_prompt(&mut self, cx: &mut Context<Self>) -> bool {
        loop {
            if self.project_quit_cursor >= self.project_panels.len() {
                self.project_quit_cursor = 0;
                return true;
            }
            let index = self.project_quit_cursor;
            self.project_quit_cursor += 1;
            if self.project_panels[index].dirty {
                self.pending_project_quit = Some(index);
                cx.notify();
                return false;
            }
        }
    }

    pub(super) fn any_dirty_project_panel(&self) -> bool {
        self.project_panels.iter().any(|panel| panel.dirty)
    }

    fn finish_project_quit_choice(&mut self, cx: &mut Context<Self>) {
        self.pending_project_quit = None;
        if self.advance_project_quit_prompt(cx) {
            self.continue_quit_flow(cx);
        }
    }

    fn abort_project_quit_prompt(&mut self, cx: &mut Context<Self>) {
        self.pending_project_quit = None;
        self.project_quit_cursor = 0;
        cx.notify();
    }

    pub(super) fn project_panel_quit_save(&mut self, panel: usize, cx: &mut Context<Self>) {
        if self.project_panels[panel].load_failed {
            self.abort_project_quit_prompt(cx);
            return;
        }
        if let Some(path) = self.project_panels[panel].path.clone() {
            self.save_project_panel_to(panel, path, cx);
            if !self.project_panels[panel].dirty {
                self.finish_project_quit_choice(cx);
            } else {
                self.abort_project_quit_prompt(cx);
            }
            return;
        }
        let default_name = "project.xml".to_string();
        let dialog = rfd::FileDialog::new()
            .add_filter(self.loc.get("project.dialog_filter"), &["xml"])
            .set_file_name(default_name);
        let task = super::file_dialogs::save_file(cx, dialog);
        self.project_quit_save_inflight = true;
        cx.spawn(async move |this, cx| {
            let path = task.await;
            let _ = this.update(cx, |this, cx| {
                this.project_quit_save_inflight = false;
                if this.pending_project_quit != Some(panel) {
                    return;
                }
                let Some(path) = path else {
                    this.abort_project_quit_prompt(cx);
                    return;
                };
                this.save_project_panel_to(panel, path, cx);
                if !this.project_panels[panel].dirty {
                    this.finish_project_quit_choice(cx);
                } else {
                    this.abort_project_quit_prompt(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn project_panel_quit_dont_save(&mut self, cx: &mut Context<Self>) {
        self.finish_project_quit_choice(cx);
    }

    pub(super) fn cancel_project_quit_prompt(&mut self, cx: &mut Context<Self>) {
        self.pending_project_quit = None;
        self.project_quit_cursor = 0;
        cx.notify();
    }

    pub(super) fn render_project_quit_confirm(
        &mut self,
        panel: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let title = self.project_panels[panel]
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                loc_format(
                    self.loc.get("project.title_indexed"),
                    &[&(panel + 1).to_string()],
                )
            });
        div()
            .key_context("ProjectQuitConfirm")
            .id("project-quit-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                div()
                    .w(px(460.0))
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
                    .child(div().text_base().child(title))
                    .child(self.loc.get("project.save_changes").to_string())
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.save").to_string(),
                                "project-quit-save",
                                cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.project_panel_quit_save(panel, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.dont_save").to_string(),
                                "project-quit-dont-save",
                                cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.project_panel_quit_dont_save(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "project-quit-cancel",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.cancel_project_quit_prompt(cx);
                                }),
                            )),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn project_panel_find_in_projects(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        self.fif_project_panels[index] = true;
        self.config.fif_project_panels = self.fif_project_panels;
        let _ = self.config.save();
        self.fif_open = true;
        if !self.fif_running {
            // Like the normal Find in Files open path, keep existing results
            // unless "Purge for every search" clears them when a search starts.
            self.fif_status.clear();
            self.fif_generation = self.fif_generation.wrapping_add(1);
        }
        cx.notify();
    }

    pub(super) fn render_project_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let panel = if self.project_panels_open[self.active_project_panel] {
            self.active_project_panel
        } else {
            (0..3)
                .find(|index| self.project_panels_open[*index])
                .unwrap_or(0)
        };
        if !self.project_panels[panel].loaded {
            self.ensure_project_panel_loaded(panel, cx);
        }
        let mut rows = Vec::new();
        {
            let state = &self.project_panels[panel];
            collect_project_rows(
                &state.workspace,
                &state.expanded,
                &state.selection,
                &mut rows,
            );
        }
        let missing_tooltip_template = self.loc.get("project.missing_file").to_string();
        let row_elements: Vec<gpui::AnyElement> = rows
            .into_iter()
            .map(|row| {
                let selection = row.selection.clone();
                let file = row.file.clone();
                let toggle_key = row.toggle_key.clone();
                let drag_target = row.drag_target.clone();
                let missing_path = row.file.clone().filter(|_| row.missing);
                let menu_selection = row.selection.clone();
                let mut element = div()
                    .id(gpui::SharedString::from(format!(
                        "project-row-{panel}-{}",
                        row.key
                    )))
                    .flex()
                    .items_center()
                    .pl(px(4.0 + row.depth as f32 * 12.0))
                    .pr(px(6.0))
                    .py(px(1.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.project_panels[panel].selection = Some(selection.clone());
                        if let Some(file) = file.clone() {
                            this.open_path(file, cx);
                        } else if let Some(key) = toggle_key.clone() {
                            let expanded = &mut this.project_panels[panel].expanded;
                            if !expanded.remove(&key) {
                                expanded.insert(key);
                            }
                        }
                        // Keep tree shortcuts (F2 / Ctrl+Up/Down / Delete)
                        // working after selecting or opening a file row.
                        window.focus(&this.project_panel_focus, cx);
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            window.focus(&this.project_panel_focus, cx);
                            this.open_project_menu(
                                panel,
                                menu_selection.clone(),
                                event.position,
                                cx,
                            );
                        }),
                    );
                if row.selected {
                    element = element.bg(rgb(theme::chip_active_bg()));
                }
                let marker = div()
                    .when_some(row.marker_color, |el, color| el.text_color(rgb(color)))
                    .child(row.marker.to_string());
                element = element.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(marker)
                        .child(row.label.clone()),
                );
                if let Some(path) = missing_path {
                    let tooltip =
                        loc_format(&missing_tooltip_template, &[&path.display().to_string()]);
                    element = element.tooltip(crate::components::Tooltip::text(tooltip));
                }
                if let Some((drag_project, drag_path)) = drag_target {
                    let label = row.label.clone();
                    element = element.on_drag(
                        ProjectDrag {
                            panel,
                            project: drag_project,
                            path: drag_path,
                            label,
                        },
                        |drag, _offset, _window, cx| {
                            cx.new(|_| ProjectDragPreview {
                                label: drag.label.clone(),
                            })
                        },
                    );
                }
                if row.can_drop {
                    let target_project = match &row.selection {
                        ProjectSelection::Project(project) => *project,
                        ProjectSelection::Entry { project, .. } => *project,
                    };
                    let target_parent = match &row.selection {
                        ProjectSelection::Project(_) => Vec::new(),
                        ProjectSelection::Entry { path, .. } => path.clone(),
                    };
                    element = element.on_drop::<ProjectDrag>(cx.listener(
                        move |this, drag: &ProjectDrag, _window, cx| {
                            this.apply_project_drop(
                                panel,
                                drag,
                                target_project,
                                target_parent.clone(),
                                cx,
                            );
                        },
                    ));
                }
                element.into_any_element()
            })
            .collect();
        let panel_tabs = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .children((0..3).map(|index| {
                let active = self.project_panels_open[index] && panel == index;
                toggle_chip(
                    loc_format(
                        self.loc.get("project.panel_tab"),
                        &[&(index + 1).to_string()],
                    ),
                    ("project-tab", index),
                    active,
                    cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.project_panels_open[index] = true;
                        this.active_project_panel = index;
                        this.ensure_project_panel_loaded(index, cx);
                        cx.notify();
                    }),
                )
            }));
        let toolbar_row = |buttons: Vec<gpui::AnyElement>| {
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .flex_wrap()
                .children(buttons)
        };
        let workspace_menu_button = panel_button(
            self.loc.get("project.workspace_menu").to_string(),
            "project-workspace-menu",
            cx.listener(move |this, event: &ClickEvent, _window, cx| {
                let pos = event.position();
                let menu_pos = gpui::Point {
                    x: pos.x,
                    y: pos.y + px(10.0),
                };
                this.open_project_toolbar_workspace_menu(panel, menu_pos, cx);
            }),
        )
        .into_any_element();
        let edit_menu_button = panel_button(
            self.loc.get("project.edit_menu").to_string(),
            "project-edit-menu",
            cx.listener(move |this, event: &ClickEvent, _window, cx| {
                let pos = event.position();
                let menu_pos = gpui::Point {
                    x: pos.x,
                    y: pos.y + px(10.0),
                };
                this.open_project_toolbar_edit_menu(panel, menu_pos, cx);
            }),
        )
        .into_any_element();
        let status = self.project_panels[panel].status.clone();
        let title = loc_format(
            self.loc.get("project.title_indexed"),
            &[&(panel + 1).to_string()],
        );
        div()
            .w(px(280.0))
            .h_full()
            .overflow_hidden()
            .bg(rgb(theme::panel_bg()))
            .border_r_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .px(px(6.0))
            .py(px(4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            cx.stop_propagation();
                            this.open_project_workspace_menu(panel, event.position, cx);
                        }),
                    )
                    .child(title)
                    .child(panel_tabs),
            )
            .child(toolbar_row(vec![workspace_menu_button, edit_menu_button]))
            .when(!status.is_empty(), |el| {
                el.child(div().text_color(rgb(theme::text_muted())).child(status))
            })
            .child(
                div()
                    .id("project-tree")
                    .track_focus(&self.project_panel_focus)
                    .key_context("ProjectPanel")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            cx.stop_propagation();
                            this.open_project_workspace_menu(panel, event.position, cx);
                        }),
                    )
                    .children(row_elements),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_files_and_drop_metadata_are_collected() {
        let dir = std::env::temp_dir().join(format!("npp-proj-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let existing = dir.join("exists.rs");
        std::fs::write(&existing, "x").unwrap();
        let missing = dir.join("missing.rs");
        let ws_file = dir.join("demo.xml");

        let mut ws = ProjectWorkspace::default();
        let p = ws.add_project("P");
        let folder = ws.add_folder(p, &[], "F").unwrap();
        ws.add_file(p, &folder, existing).unwrap();
        ws.add_file(p, &folder, missing).unwrap();
        let mut rows = Vec::new();
        let mut expanded = BTreeSet::new();
        expanded.insert(project_key(p));
        expanded.insert(folder_key(p, &folder));
        collect_project_rows(&ws, &expanded, &None, &mut rows);
        // P, F, exists.rs, missing.rs
        assert_eq!(rows.len(), 4);
        assert!(rows[0].can_drop);
        assert!(rows[0].drag_target.is_none());
        assert!(rows[1].can_drop);
        assert_eq!(rows[1].drag_target, Some((p, folder.clone())));
        assert!(!rows[2].missing);
        assert_eq!(rows[2].marker, "·");
        assert!(rows[3].missing);
        assert_eq!(rows[3].marker, "⚠");
        assert!(!rows[3].can_drop);
        assert!(rows[3].drag_target.is_some());
        let _ = ws_file;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drop_expansion_keys_include_all_nested_ancestors() {
        let keys = expansion_keys_for_ancestors(1, &[2, 0, 3]);
        assert_eq!(
            keys,
            vec![
                project_key(1),
                folder_key(1, &[2]),
                folder_key(1, &[2, 0]),
                folder_key(1, &[2, 0, 3]),
            ]
        );
        assert_eq!(expansion_keys_for_ancestors(0, &[]), vec![project_key(0)]);
    }

    #[test]
    fn project_name_validation_matches_entry_kinds() {
        assert!(valid_project_name("Renamed", false));
        assert!(valid_project_name("Folder/Name", false));
        assert!(!valid_project_name("", false));
        assert!(!valid_project_name("   ", false));
        assert!(!valid_project_name("bad\nname", false));
        assert!(valid_project_name("file.rs", true));
        assert!(!valid_project_name("sub/file.rs", true));
        assert!(!valid_project_name("..", true));
        assert!(!valid_project_name("a\\b", true));
    }

    #[test]
    fn expanded_keys_follow_moved_siblings() {
        let mut expanded = BTreeSet::new();
        expanded.insert(project_key(0));
        expanded.insert(folder_key(0, &[1]));
        expanded.insert(folder_key(0, &[1, 2]));
        expanded.insert(folder_key(0, &[0]));

        remap_expanded_entry_swap(&mut expanded, 0, &[], 0, 1);
        assert!(expanded.contains(&folder_key(0, &[1])));
        assert!(expanded.contains(&folder_key(0, &[0])));
        assert!(expanded.contains(&folder_key(0, &[0, 2])));
        assert!(!expanded.contains(&folder_key(0, &[1, 2])));

        let mut projects = BTreeSet::new();
        projects.insert(project_key(0));
        projects.insert(folder_key(1, &[3]));
        remap_expanded_project_swap(&mut projects, 0, 1);
        assert!(projects.contains(&project_key(1)));
        assert!(projects.contains(&folder_key(0, &[3])));
    }

    #[test]
    fn workspace_menu_matches_upstream_order() {
        use ProjectMenuAction::*;
        use ProjectMenuEntry::{Item, Separator};
        let entries = workspace_menu_entries();
        let actions: Vec<_> = entries
            .iter()
            .map(|entry| match entry {
                Item { label_key, action } => Some((*label_key, *action)),
                Separator => None,
            })
            .collect();
        assert_eq!(
            actions,
            vec![
                Some(("project.new_workspace", NewWorkspace)),
                Some(("project.open_workspace", OpenWorkspace)),
                Some(("project.reload_workspace", ReloadWorkspace)),
                Some(("project.save_workspace", SaveWorkspace)),
                Some(("project.save_as_workspace", SaveAsWorkspace)),
                Some(("project.save_copy_as", SaveCopyAsWorkspace)),
                None,
                Some(("project.add_new_project", AddProject)),
                None,
                Some(("project.find_in_projects", FindInProjects)),
            ]
        );
    }

    #[test]
    fn edit_menu_matches_selected_node_kind() {
        use ProjectMenuAction::*;
        use ProjectMenuEntry::{Item, Separator};
        let project_actions: Vec<_> = edit_menu_entries(ProjectNodeKind::Project)
            .into_iter()
            .map(|entry| match entry {
                Item { action, .. } => Some(action),
                Separator => None,
            })
            .collect();
        let folder_actions: Vec<_> = edit_menu_entries(ProjectNodeKind::Folder)
            .into_iter()
            .map(|entry| match entry {
                Item { action, .. } => Some(action),
                Separator => None,
            })
            .collect();
        assert_eq!(
            project_actions,
            vec![
                Some(MoveUp),
                Some(MoveDown),
                None,
                Some(Rename),
                Some(AddFolder),
                Some(AddFiles),
                Some(AddDir),
                Some(Remove),
            ]
        );
        assert_eq!(folder_actions, project_actions);
        let file_actions: Vec<_> = edit_menu_entries(ProjectNodeKind::File)
            .into_iter()
            .map(|entry| match entry {
                Item { action, .. } => Some(action),
                Separator => None,
            })
            .collect();
        assert_eq!(
            file_actions,
            vec![
                Some(MoveUp),
                Some(MoveDown),
                None,
                Some(Rename),
                Some(Remove),
                Some(ModifyPath),
            ]
        );
    }

    #[test]
    fn edit_menu_selection_resolves_node_kind() {
        let dir = std::env::temp_dir().join(format!("npp-proj-menu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file.rs");
        std::fs::write(&file, "x").unwrap();

        let mut ws = ProjectWorkspace::default();
        let project = ws.add_project("P");
        let folder = ws.add_folder(project, &[], "F").unwrap();
        ws.add_file(project, &folder, file).unwrap();
        let folder_path = folder.clone();
        let file_path = [folder, vec![0]].concat();

        assert_eq!(selection_node_kind(&ws, &None), None);
        assert_eq!(
            selection_node_kind(&ws, &Some(ProjectSelection::Project(project))),
            Some(ProjectNodeKind::Project)
        );
        assert_eq!(
            selection_node_kind(
                &ws,
                &Some(ProjectSelection::Entry {
                    project,
                    path: folder_path,
                })
            ),
            Some(ProjectNodeKind::Folder)
        );
        assert_eq!(
            selection_node_kind(
                &ws,
                &Some(ProjectSelection::Entry {
                    project,
                    path: file_path,
                })
            ),
            Some(ProjectNodeKind::File)
        );
        assert_eq!(
            selection_node_kind(&ws, &Some(ProjectSelection::Project(99))),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dirty_prompt_choice_branches_follow_upstream() {
        use ProjectDirtyChoice::*;
        use ProjectDirtyStep::*;
        use ProjectWorkspaceAction::*;
        for action in [New, Open] {
            assert_eq!(
                plan_project_dirty_choice(action, Cancel, true, false),
                Abort
            );
            assert_eq!(
                plan_project_dirty_choice(action, Discard, true, false),
                Run {
                    action,
                    discard: true
                }
            );
            assert_eq!(
                plan_project_dirty_choice(action, Save, true, false),
                SaveExisting(action)
            );
            assert_eq!(
                plan_project_dirty_choice(action, Save, false, false),
                SaveAs(action)
            );
            // A workspace whose load failed cannot be saved; abort instead of
            // overwriting the existing file with an empty tree.
            assert_eq!(plan_project_dirty_choice(action, Save, true, true), Abort);
            assert_eq!(plan_project_dirty_choice(action, Save, false, true), Abort);
        }
        assert!(project_dirty_prompt_accepts_input(false));
        assert!(!project_dirty_prompt_accepts_input(true));
    }
}
