//! Project Panel 1/2/3 (upstream `WinControls/ProjectPanel`).
//!
//! Each panel holds one project workspace XML tree. The panel toolbar mirrors
//! the upstream Workspace / Edit menus in a compact form, and project files can
//! be searched/replaced through Find in Files by enabling the panel chips.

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
    pub(super) expanded: std::collections::BTreeSet<String>,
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
    selected: bool,
    selection: ProjectSelection,
    file: Option<PathBuf>,
    toggle_key: Option<String>,
}

fn collect_project_rows(
    workspace: &ProjectWorkspace,
    expanded: &std::collections::BTreeSet<String>,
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
            selected: selection.as_ref() == Some(&ProjectSelection::Project(project_index)),
            selection: ProjectSelection::Project(project_index),
            file: None,
            toggle_key: Some(key.clone()),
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
    expanded: &std::collections::BTreeSet<String>,
    selection: &Option<ProjectSelection>,
    rows: &mut Vec<ProjectRow>,
) {
    for (index, entry) in entries.iter().enumerate() {
        parent_path.push(index);
        let path = parent_path.clone();
        match entry {
            ProjectEntry::Folder(folder) => {
                let key = folder_key(project, &path);
                let is_expanded = expanded.contains(&key);
                rows.push(ProjectRow {
                    key: key.clone(),
                    label: folder.name.clone(),
                    depth,
                    marker: if is_expanded { "▾" } else { "▸" },
                    selected: selection.as_ref()
                        == Some(&ProjectSelection::Entry {
                            project,
                            path: path.clone(),
                        }),
                    selection: ProjectSelection::Entry {
                        project,
                        path: path.clone(),
                    },
                    file: None,
                    toggle_key: Some(key.clone()),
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
                rows.push(ProjectRow {
                    key: folder_key(project, &path),
                    label: entry.label(),
                    depth,
                    marker: "·",
                    selected: selection.as_ref()
                        == Some(&ProjectSelection::Entry {
                            project,
                            path: path.clone(),
                        }),
                    selection: ProjectSelection::Entry {
                        project,
                        path: path.clone(),
                    },
                    file: Some(file.clone()),
                    toggle_key: None,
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

    pub(super) fn project_panel_new(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        if self.project_panels[index].dirty {
            self.project_panels[index].status = self.loc.get("project.unsaved_block").to_string();
            cx.notify();
            return;
        }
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

    pub(super) fn project_panel_open(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        if self.project_panels[index].dirty {
            self.project_panels[index].status = self.loc.get("project.unsaved_block").to_string();
            cx.notify();
            return;
        }
        let dialog = rfd::FileDialog::new().add_filter("Project Workspace", &["xml"]);
        let task = super::file_dialogs::pick_file(cx, dialog);
        cx.spawn(async move |this, cx| {
            let Some(path) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.load_project_panel_file(index, path, cx));
        })
        .detach();
    }

    fn load_project_panel_file(&mut self, index: usize, path: PathBuf, cx: &mut Context<Self>) {
        if self.project_panels[index].dirty {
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
            .add_filter("Project Workspace", &["xml"])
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
        let state = &mut self.project_panels[index];
        let mut n = state.workspace.projects.len() + 1;
        loop {
            let name = format!("Project {n}");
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
            "Folder",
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

    pub(super) fn project_panel_find_in_projects(&mut self, cx: &mut Context<Self>) {
        let index = self.active_project_panel;
        self.ensure_project_panel_loaded(index, cx);
        self.fif_project_panels[index] = true;
        self.config.fif_project_panels = self.fif_project_panels;
        let _ = self.config.save();
        self.fif_open = true;
        if !self.fif_running {
            self.fif_results.clear();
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
        let row_elements: Vec<gpui::AnyElement> = rows
            .into_iter()
            .map(|row| {
                let selection = row.selection.clone();
                let file = row.file.clone();
                let toggle_key = row.toggle_key.clone();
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
                            this.focus_active(window, cx);
                        } else if let Some(key) = toggle_key.clone() {
                            let expanded = &mut this.project_panels[panel].expanded;
                            if !expanded.remove(&key) {
                                expanded.insert(key);
                            }
                        }
                        cx.notify();
                    }));
                if row.selected {
                    element = element.bg(rgb(theme::chip_active_bg()));
                }
                element
                    .child(format!("{} {}", row.marker, row.label))
                    .into_any_element()
            })
            .collect();
        let panel_tabs = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .children((0..3).map(|index| {
                let active = self.project_panels_open[index] && panel == index;
                toggle_chip(
                    format!("P{}", index + 1),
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
        let new_button = panel_button(
            self.loc.get("project.new").to_string(),
            "project-new",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_new(cx)),
        )
        .into_any_element();
        let open_button = panel_button(
            self.loc.get("project.open").to_string(),
            "project-open",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_open(cx)),
        )
        .into_any_element();
        let save_button = panel_button(
            self.loc.get("project.save").to_string(),
            "project-save",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_save(cx)),
        )
        .into_any_element();
        let save_as_button = panel_button(
            self.loc.get("project.save_as").to_string(),
            "project-save-as",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_save_as(cx)),
        )
        .into_any_element();
        let reload_button = panel_button(
            self.loc.get("project.reload").to_string(),
            "project-reload",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_reload(cx)),
        )
        .into_any_element();
        let add_project_button = panel_button(
            self.loc.get("project.add_project").to_string(),
            "project-add-project",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_add_project(cx)),
        )
        .into_any_element();
        let add_folder_button = panel_button(
            self.loc.get("project.add_folder").to_string(),
            "project-add-folder",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_add_folder(cx)),
        )
        .into_any_element();
        let add_files_button = panel_button(
            self.loc.get("project.add_files").to_string(),
            "project-add-files",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_add_files(cx)),
        )
        .into_any_element();
        let add_dir_button = panel_button(
            self.loc.get("project.add_dir").to_string(),
            "project-add-dir",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_add_directory(cx)),
        )
        .into_any_element();
        let remove_button = panel_button(
            self.loc.get("project.remove").to_string(),
            "project-remove",
            cx.listener(|this, _: &ClickEvent, _window, cx| this.project_panel_remove_selected(cx)),
        )
        .into_any_element();
        let find_button = panel_button(
            self.loc.get("project.find").to_string(),
            "project-find",
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.project_panel_find_in_projects(cx)
            }),
        )
        .into_any_element();
        let status = self.project_panels[panel].status.clone();
        let title = format!("{} {}", self.loc.get("project.title"), panel + 1);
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
                    .child(title)
                    .child(panel_tabs),
            )
            .child(toolbar_row(vec![
                new_button,
                open_button,
                save_button,
                save_as_button,
            ]))
            .child(toolbar_row(vec![
                reload_button,
                add_project_button,
                add_folder_button,
                add_files_button,
                add_dir_button,
            ]))
            .child(toolbar_row(vec![remove_button, find_button]))
            .when(!status.is_empty(), |el| {
                el.child(div().text_color(rgb(theme::text_muted())).child(status))
            })
            .child(
                div()
                    .id("project-tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(row_elements),
            )
    }
}
