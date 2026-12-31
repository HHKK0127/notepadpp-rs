//! Project Panel workspaces (upstream `WinControls/ProjectPanel/ProjectPanel.*`).
//!
//! A project workspace is an XML file with a `<NotepadPlus>` root containing
//! `<Project name="...">` nodes, optional nested `<Folder name="...">` nodes and
//! `<File name="..." />` leaves. File names are resolved relative to the
//! workspace file on load and written back relative to it when possible.
//! Unknown elements and attributes are preserved verbatim across a round-trip
//! so newer or hand-edited workspace files are not truncated.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// One saved project workspace (a Project Panel's tree).
#[derive(Debug, Clone, Default)]
pub struct ProjectWorkspace {
    pub projects: Vec<Project>,
    /// Unknown attributes on `<NotepadPlus>` (kept in document order).
    pub extra_attributes: Vec<(String, String)>,
    /// Unknown child elements of `<NotepadPlus>` (raw XML).
    pub extra_elements: Vec<String>,
    /// Document order of `projects` and `extra_elements`. Empty means the
    /// legacy order: all projects followed by all extra elements.
    pub child_order: Vec<ProjectChild>,
}

/// A top-level project node.
#[derive(Debug, Clone, Default)]
pub struct Project {
    pub name: String,
    pub entries: Vec<ProjectEntry>,
    /// Unknown attributes on `<Project>` (kept in document order).
    pub extra_attributes: Vec<(String, String)>,
    /// Unknown child elements of `<Project>` (raw XML).
    pub extra_elements: Vec<String>,
    /// Document order of `entries` and `extra_elements`. Empty means the
    /// legacy order: all entries followed by all extra elements.
    pub child_order: Vec<ProjectChild>,
}

/// A node inside a project or folder, preserving document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectEntry {
    Folder(ProjectFolder),
    File(ProjectFile),
}

/// Reference to one child in a project workspace document order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectChild {
    /// Index into `entries` (or `projects` for the workspace root).
    Entry(usize),
    /// Index into `extra_elements`.
    Extra(usize),
}

/// A project folder containing nested folders and files.
#[derive(Debug, Clone, Default)]
pub struct ProjectFolder {
    pub name: String,
    pub entries: Vec<ProjectEntry>,
    /// Unknown attributes on `<Folder>` (kept in document order).
    pub extra_attributes: Vec<(String, String)>,
    /// Unknown child elements of `<Folder>` (raw XML).
    pub extra_elements: Vec<String>,
    /// Document order of `entries` and `extra_elements`. Empty means the
    /// legacy order: all entries followed by all extra elements.
    pub child_order: Vec<ProjectChild>,
}

/// A project file leaf.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFile {
    pub path: PathBuf,
    /// Unknown attributes on `<File>` (kept in document order).
    pub extra_attributes: Vec<(String, String)>,
    /// Unknown child elements of `<File>` (raw XML).
    pub extra_elements: Vec<String>,
}

impl ProjectFile {
    /// Whether the target file does not exist on disk (upstream
    /// `INDEX_LEAF_INVALID`).
    pub fn is_missing(&self) -> bool {
        !self.path.exists()
    }
}

impl ProjectEntry {
    /// Display label (folder name or file name).
    pub fn label(&self) -> String {
        match self {
            ProjectEntry::Folder(folder) => folder.name.clone(),
            ProjectEntry::File(file) => file
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| file.path.to_string_lossy().into_owned()),
        }
    }
}

impl PartialEq for ProjectWorkspace {
    fn eq(&self, other: &Self) -> bool {
        self.extra_attributes == other.extra_attributes
            && ordered_children(&self.projects, &self.extra_elements, &self.child_order)
                == ordered_children(&other.projects, &other.extra_elements, &other.child_order)
    }
}

impl Eq for ProjectWorkspace {}

impl PartialEq for Project {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.extra_attributes == other.extra_attributes
            && ordered_children(&self.entries, &self.extra_elements, &self.child_order)
                == ordered_children(&other.entries, &other.extra_elements, &other.child_order)
    }
}

impl Eq for Project {}

impl PartialEq for ProjectFolder {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.extra_attributes == other.extra_attributes
            && ordered_children(&self.entries, &self.extra_elements, &self.child_order)
                == ordered_children(&other.entries, &other.extra_elements, &other.child_order)
    }
}

impl Eq for ProjectFolder {}

impl ProjectWorkspace {
    /// Parse a project workspace XML string. Relative file paths are resolved
    /// against the directory containing `workspace_file`, when given.
    pub fn from_xml(xml: &str, workspace_file: Option<&Path>) -> Result<Self, String> {
        let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
        let base = workspace_file.and_then(Path::parent);
        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(true);
        let mut workspace = ProjectWorkspace::default();
        let mut stack: Vec<OpenNode> = Vec::new();
        loop {
            let before = reader.buffer_position() as usize;
            let event = match reader.read_event() {
                Ok(event) => event,
                Err(err) => return Err(err.to_string()),
            };
            match event {
                Event::Start(e) => match e.local_name().as_ref() {
                    b"NotepadPlus" => stack.push(OpenNode::Root {
                        extra_attributes: extra_attributes(&e, &[]),
                    }),
                    b"Project" => stack.push(OpenNode::Project(Project {
                        name: attr(&e, b"name"),
                        entries: Vec::new(),
                        extra_attributes: extra_attributes(&e, &[b"name"]),
                        extra_elements: Vec::new(),
                        child_order: Vec::new(),
                    })),
                    b"Folder" => stack.push(OpenNode::Folder(ProjectFolder {
                        name: attr(&e, b"name"),
                        entries: Vec::new(),
                        extra_attributes: extra_attributes(&e, &[b"name"]),
                        extra_elements: Vec::new(),
                        child_order: Vec::new(),
                    })),
                    b"File" => {
                        let name = attr(&e, b"name");
                        stack.push(OpenNode::File(
                            ProjectFile {
                                path: resolve_file(&name, base),
                                extra_attributes: extra_attributes(&e, &[b"name"]),
                                extra_elements: Vec::new(),
                            },
                            !name.is_empty(),
                        ));
                    }
                    _ => {
                        let raw = capture_unknown(&mut reader, xml, before)?;
                        push_extra(&mut stack, &mut workspace, raw);
                    }
                },
                Event::Empty(e) => match e.local_name().as_ref() {
                    b"NotepadPlus" => {
                        workspace.extra_attributes = extra_attributes(&e, &[]);
                    }
                    b"Project" => {
                        let project = Project {
                            name: attr(&e, b"name"),
                            entries: Vec::new(),
                            extra_attributes: extra_attributes(&e, &[b"name"]),
                            extra_elements: Vec::new(),
                            child_order: Vec::new(),
                        };
                        push_project(&mut workspace, project);
                    }
                    b"Folder" => {
                        let folder = ProjectFolder {
                            name: attr(&e, b"name"),
                            entries: Vec::new(),
                            extra_attributes: extra_attributes(&e, &[b"name"]),
                            extra_elements: Vec::new(),
                            child_order: Vec::new(),
                        };
                        attach_entry(&mut stack, ProjectEntry::Folder(folder));
                    }
                    b"File" => {
                        let name = attr(&e, b"name");
                        if !name.is_empty() {
                            let file = ProjectFile {
                                path: resolve_file(&name, base),
                                extra_attributes: extra_attributes(&e, &[b"name"]),
                                extra_elements: Vec::new(),
                            };
                            attach_entry(&mut stack, ProjectEntry::File(file));
                        }
                    }
                    _ => {
                        let after = (reader.buffer_position() as usize).min(xml.len());
                        let raw = xml
                            .get(before..after)
                            .unwrap_or_default()
                            .trim()
                            .to_string();
                        push_extra(&mut stack, &mut workspace, raw);
                    }
                },
                Event::End(e) => match e.local_name().as_ref() {
                    b"File" => {
                        if let Some((file, valid)) = pop_file(&mut stack)
                            && valid
                        {
                            attach_entry(&mut stack, ProjectEntry::File(file));
                        }
                    }
                    b"Folder" => {
                        if let Some(folder) = pop_folder(&mut stack) {
                            attach_entry(&mut stack, ProjectEntry::Folder(folder));
                        }
                    }
                    b"Project" => {
                        if let Some(project) = pop_project(&mut stack) {
                            push_project(&mut workspace, project);
                        }
                    }
                    b"NotepadPlus" => {
                        if let Some(extra_attributes) = pop_root(&mut stack) {
                            workspace.extra_attributes = extra_attributes;
                        }
                    }
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
        }
        Ok(workspace)
    }

    /// Serialize to the upstream project workspace XML format.
    pub fn to_xml(&self, workspace_file: Option<&Path>) -> String {
        let base = workspace_file.and_then(Path::parent);
        let mut out = String::new();
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n");
        out.push_str("<NotepadPlus");
        write_extra_attrs(&mut out, &self.extra_attributes);
        out.push_str(">\n");
        for child in resolved_child_order(
            self.projects.len(),
            self.extra_elements.len(),
            &self.child_order,
        ) {
            match child {
                ProjectChild::Entry(index) => {
                    write_project(&mut out, &self.projects[index], base, 4);
                }
                ProjectChild::Extra(index) => {
                    out.push_str("    ");
                    out.push_str(&self.extra_elements[index]);
                    out.push('\n');
                }
            }
        }
        out.push_str("</NotepadPlus>\n");
        out
    }

    /// Read a project workspace from disk.
    pub fn load(path: &Path) -> io::Result<Self> {
        let xml = fs::read_to_string(path)?;
        Self::from_xml(&xml, Some(path))
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    /// Write the project workspace to disk.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let xml = self.to_xml(Some(path));
        crate::atomic::atomic_write(path, xml.as_bytes())
    }

    /// Write a copy of the workspace without changing the current workspace.
    /// Relative file names are recomputed relative to `path`'s directory
    /// (upstream `saveWorkSpaceAs(true)`).
    pub fn save_copy(&self, path: &Path) -> io::Result<()> {
        self.save(path)
    }

    /// Every file listed in every project, in document order.
    pub fn all_files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for project in &self.projects {
            collect_files(&project.entries, &mut out);
        }
        out
    }

    /// Files passing `filter`'s filename include/exclude rules (upstream
    /// `enumWorkSpaceFiles`).
    pub fn files_matching(&self, filter: &crate::find::FileFilter) -> Vec<PathBuf> {
        self.all_files()
            .into_iter()
            .filter(|path| {
                path.file_name()
                    .map(|name| filter.allows_file_name(&name.to_string_lossy()))
                    .unwrap_or(false)
            })
            .collect()
    }

    /// Files passing the filter and traversal options relative to the
    /// workspace file directory. Used by Find in Files project search.
    pub fn files_matching_with(
        &self,
        filter: &crate::find::FileFilter,
        workspace_file: Option<&Path>,
        walk: crate::find::WalkOptions,
    ) -> Vec<PathBuf> {
        let base = workspace_file.and_then(Path::parent);
        self.all_files()
            .into_iter()
            .filter(|path| {
                let relative = base
                    .and_then(|base| path.strip_prefix(base).ok())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| {
                        path.file_name()
                            .map(PathBuf::from)
                            .unwrap_or_else(|| path.clone())
                    });
                filter.allows_relative_path(&relative) && walk.allows_relative_path(&relative)
            })
            .collect()
    }

    /// Add a project and return its index.
    pub fn add_project(&mut self, name: impl Into<String>) -> usize {
        let project = Project {
            name: name.into(),
            ..Project::default()
        };
        push_project(self, project)
    }

    /// Add a folder under a project or nested folder (`parent_path` empty =
    /// project root). Returns the new entry path.
    pub fn add_folder(
        &mut self,
        project: usize,
        parent_path: &[usize],
        name: impl Into<String>,
    ) -> Option<Vec<usize>> {
        let mut container = container_mut(self.projects.get_mut(project)?, parent_path)?;
        let index = container.push_entry(ProjectEntry::Folder(ProjectFolder {
            name: name.into(),
            ..ProjectFolder::default()
        }));
        let mut path = parent_path.to_vec();
        path.push(index);
        Some(path)
    }

    /// Add an existing folder object under a project or nested folder.
    pub fn add_folder_entry(
        &mut self,
        project: usize,
        parent_path: &[usize],
        folder: ProjectFolder,
    ) -> Option<Vec<usize>> {
        let mut container = container_mut(self.projects.get_mut(project)?, parent_path)?;
        let index = container.push_entry(ProjectEntry::Folder(folder));
        let mut path = parent_path.to_vec();
        path.push(index);
        Some(path)
    }

    /// Read-only view of the entries at `path` (empty = project root).
    pub fn container_entries(&self, project: usize, path: &[usize]) -> Option<&[ProjectEntry]> {
        container_in(&self.projects.get(project)?.entries, path)
    }

    /// Add a file under a project or nested folder. Returns the new entry path.
    pub fn add_file(
        &mut self,
        project: usize,
        parent_path: &[usize],
        path: PathBuf,
    ) -> Option<Vec<usize>> {
        let mut container = container_mut(self.projects.get_mut(project)?, parent_path)?;
        let index = container.push_entry(ProjectEntry::File(ProjectFile {
            path,
            ..ProjectFile::default()
        }));
        let mut entry_path = parent_path.to_vec();
        entry_path.push(index);
        Some(entry_path)
    }

    /// Remove a project or entry at `path`. Returns the removed entry.
    pub fn remove_entry(&mut self, project: usize, path: &[usize]) -> Option<ProjectEntry> {
        let (last, prefix) = path.split_last()?;
        let mut container = container_mut(self.projects.get_mut(project)?, prefix)?;
        container.remove_entry(*last)
    }

    /// Remove a whole project by index.
    pub fn remove_project(&mut self, project: usize) -> Option<Project> {
        if project >= self.projects.len() {
            return None;
        }
        self.child_order = resolved_child_order(
            self.projects.len(),
            self.extra_elements.len(),
            &self.child_order,
        );
        let removed = self.projects.remove(project);
        self.child_order = remove_order_entry(std::mem::take(&mut self.child_order), project);
        Some(removed)
    }

    /// Rename a project.
    pub fn rename_project(&mut self, project: usize, name: impl Into<String>) -> bool {
        if let Some(project) = self.projects.get_mut(project) {
            project.name = name.into();
            true
        } else {
            false
        }
    }

    /// Rename a folder at `path` (files are not renamed here).
    pub fn rename_folder(
        &mut self,
        project: usize,
        path: &[usize],
        name: impl Into<String>,
    ) -> bool {
        let Some(entries) = prefix_entries_mut(self.projects.get_mut(project), path) else {
            return false;
        };
        let Some(&last) = path.last() else {
            return false;
        };
        match entries.get_mut(last) {
            Some(ProjectEntry::Folder(folder)) => {
                folder.name = name.into();
                true
            }
            _ => false,
        }
    }

    /// Rename a file entry by changing its final path component. The file on
    /// disk is not moved (upstream tree label editing only changes the entry).
    pub fn rename_file(&mut self, project: usize, path: &[usize], name: impl Into<String>) -> bool {
        let name = name.into();
        if name.trim().is_empty()
            || name == "."
            || name == ".."
            || name
                .chars()
                .any(|c| c == '/' || c == '\\' || c.is_control())
        {
            return false;
        }
        let Some(entries) = prefix_entries_mut(self.projects.get_mut(project), path) else {
            return false;
        };
        let Some(&last) = path.last() else {
            return false;
        };
        match entries.get_mut(last) {
            Some(ProjectEntry::File(file)) => {
                file.path = match file.path.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => parent.join(&name),
                    _ => PathBuf::from(name),
                };
                true
            }
            _ => false,
        }
    }

    /// Rename any selected project entry (folder or file).
    pub fn rename_entry(
        &mut self,
        project: usize,
        path: &[usize],
        name: impl Into<String>,
    ) -> bool {
        let name = name.into();
        match self.entry(project, path) {
            Some(ProjectEntry::Folder(_)) => self.rename_folder(project, path, name),
            Some(ProjectEntry::File(_)) => self.rename_file(project, path, name),
            None => false,
        }
    }

    /// Change a file entry's path (upstream `Modify File Path`). Relative
    /// input is resolved against the workspace file's directory.
    pub fn set_file_path(
        &mut self,
        project: usize,
        path: &[usize],
        input: &str,
        workspace_file: Option<&Path>,
    ) -> bool {
        let input = input.trim();
        if input.is_empty() {
            return false;
        }
        let resolved = resolve_file_input(input, workspace_file);
        let Some(entries) = prefix_entries_mut(self.projects.get_mut(project), path) else {
            return false;
        };
        let Some(&last) = path.last() else {
            return false;
        };
        match entries.get_mut(last) {
            Some(ProjectEntry::File(file)) => {
                if file.path == resolved {
                    return false;
                }
                file.path = resolved;
                true
            }
            _ => false,
        }
    }

    /// Move a project up among its siblings.
    pub fn move_project_up(&mut self, project: usize) -> bool {
        if project == 0 || project >= self.projects.len() {
            return false;
        }
        self.projects.swap(project - 1, project);
        true
    }

    /// Move a project down among its siblings.
    pub fn move_project_down(&mut self, project: usize) -> bool {
        if project + 1 >= self.projects.len() {
            return false;
        }
        self.projects.swap(project, project + 1);
        true
    }

    /// Move an entry up among its siblings.
    pub fn move_entry_up(&mut self, project: usize, path: &[usize]) -> bool {
        let Some((last, prefix)) = path.split_last() else {
            return false;
        };
        let Some(entries) = self
            .projects
            .get_mut(project)
            .and_then(|project| container_entries_mut(project, prefix))
        else {
            return false;
        };
        if *last == 0 || *last >= entries.len() {
            return false;
        }
        entries.swap(*last - 1, *last);
        true
    }

    /// Move an entry down among its siblings.
    pub fn move_entry_down(&mut self, project: usize, path: &[usize]) -> bool {
        let Some((last, prefix)) = path.split_last() else {
            return false;
        };
        let Some(entries) = self
            .projects
            .get_mut(project)
            .and_then(|project| container_entries_mut(project, prefix))
        else {
            return false;
        };
        if last + 1 >= entries.len() {
            return false;
        }
        entries.swap(*last, *last + 1);
        true
    }

    /// Move an entry into another project/folder (upstream tree drag & drop).
    /// Returns the entry's new path. Drops onto the current parent, onto the
    /// dragged entry/descendant, or onto a file are rejected.
    pub fn move_entry_to(
        &mut self,
        project: usize,
        from_path: &[usize],
        target_parent: &[usize],
    ) -> Option<Vec<usize>> {
        self.move_entry_between(project, from_path, project, target_parent)
    }

    /// Move an entry to another project's folder (or its root) or within the
    /// same project (upstream tree drag & drop).
    pub fn move_entry_between(
        &mut self,
        from_project: usize,
        from_path: &[usize],
        to_project: usize,
        target_parent: &[usize],
    ) -> Option<Vec<usize>> {
        let (last, from_parent) = from_path.split_last()?;
        if from_project != to_project {
            self.entry(from_project, from_path)?;
            self.container_entries(to_project, target_parent)?;
            let removed = self.remove_entry(from_project, from_path)?;
            let mut container = container_mut(self.projects.get_mut(to_project)?, target_parent)?;
            let index = container.push_entry(removed);
            let mut new_path = target_parent.to_vec();
            new_path.push(index);
            return Some(new_path);
        }
        if target_parent == from_parent {
            return None;
        }
        if target_parent.starts_with(from_path) {
            return None;
        }
        self.entry(from_project, from_path)?;
        self.container_entries(from_project, target_parent)?;
        // Removing `from_path` shifts later siblings in the same parent.
        let mut adjusted = target_parent.to_vec();
        let prefix_len = from_parent.len();
        if adjusted.len() > prefix_len
            && adjusted.starts_with(from_parent)
            && adjusted[prefix_len] > *last
        {
            adjusted[prefix_len] -= 1;
        }
        let removed = self.remove_entry(from_project, from_path)?;
        let mut container = container_mut(self.projects.get_mut(from_project)?, &adjusted)?;
        let index = container.push_entry(removed);
        let mut new_path = adjusted;
        new_path.push(index);
        Some(new_path)
    }

    /// Resolve an entry at `path` for read-only inspection.
    pub fn entry(&self, project: usize, path: &[usize]) -> Option<&ProjectEntry> {
        let project = self.projects.get(project)?;
        entry_in(&project.entries, path)
    }
}

/// Resolve a user-entered file path against the workspace file directory
/// (upstream `getAbsoluteFilePath`).
pub fn resolve_file_input(input: &str, workspace_file: Option<&Path>) -> PathBuf {
    resolve_file(input, workspace_file.and_then(Path::parent))
}

/// Build a folder tree by recursively adding files under `dir` (upstream
/// `recursiveAddFilesFrom`). Hidden directories are skipped.
pub fn project_folder_from_directory(name: impl Into<String>, dir: &Path) -> ProjectFolder {
    let mut folder = ProjectFolder {
        name: name.into(),
        ..ProjectFolder::default()
    };
    let mut visited = std::collections::HashSet::new();
    collect_directory_entries(
        &mut folder.entries,
        &mut folder.child_order,
        dir,
        0,
        &mut visited,
    );
    folder
}

fn collect_directory_entries(
    entries: &mut Vec<ProjectEntry>,
    child_order: &mut Vec<ProjectChild>,
    dir: &Path,
    depth: usize,
    visited: &mut std::collections::HashSet<PathBuf>,
) {
    const MAX_DEPTH: usize = 64;
    if depth >= MAX_DEPTH {
        return;
    }
    if let Ok(canonical) = fs::canonicalize(dir)
        && !visited.insert(canonical)
    {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = read_dir.flatten().map(|entry| entry.path()).collect();
    paths.sort_by(|a, b| {
        let key = |path: &PathBuf| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        key(a).cmp(&key(b))
    });
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for path in paths {
        let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let file_type = meta.file_type();
        // Never follow symlinks (avoids loops and files outside the folder).
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            folders.push((name.into_owned(), path));
        } else if file_type.is_file() {
            files.push(path);
        }
    }
    for (name, path) in folders {
        let mut child = ProjectFolder {
            name,
            ..ProjectFolder::default()
        };
        collect_directory_entries(
            &mut child.entries,
            &mut child.child_order,
            &path,
            depth + 1,
            visited,
        );
        let index = entries.len();
        entries.push(ProjectEntry::Folder(child));
        child_order.push(ProjectChild::Entry(index));
    }
    for path in files {
        let index = entries.len();
        entries.push(ProjectEntry::File(ProjectFile {
            path,
            ..ProjectFile::default()
        }));
        child_order.push(ProjectChild::Entry(index));
    }
}

fn write_project(out: &mut String, project: &Project, base: Option<&Path>, indent: usize) {
    let pad = " ".repeat(indent);
    let inner = " ".repeat(indent + 4);
    out.push_str(&format!("{pad}<Project name=\""));
    out.push_str(&xml_escape(&project.name));
    out.push('"');
    write_extra_attrs(out, &project.extra_attributes);
    out.push_str(">\n");
    for child in resolved_child_order(
        project.entries.len(),
        project.extra_elements.len(),
        &project.child_order,
    ) {
        match child {
            ProjectChild::Entry(index) => {
                write_entry(out, &project.entries[index], base, indent + 4);
            }
            ProjectChild::Extra(index) => {
                out.push_str(&inner);
                out.push_str(&project.extra_elements[index]);
                out.push('\n');
            }
        }
    }
    out.push_str(&format!("{pad}</Project>\n"));
}

fn write_entry(out: &mut String, entry: &ProjectEntry, base: Option<&Path>, indent: usize) {
    let pad = " ".repeat(indent);
    match entry {
        ProjectEntry::Folder(folder) => {
            out.push_str(&format!("{pad}<Folder name=\""));
            out.push_str(&xml_escape(&folder.name));
            out.push('"');
            write_extra_attrs(out, &folder.extra_attributes);
            out.push_str(">\n");
            let inner = " ".repeat(indent + 4);
            for child in resolved_child_order(
                folder.entries.len(),
                folder.extra_elements.len(),
                &folder.child_order,
            ) {
                match child {
                    ProjectChild::Entry(index) => {
                        write_entry(out, &folder.entries[index], base, indent + 4);
                    }
                    ProjectChild::Extra(index) => {
                        out.push_str(&inner);
                        out.push_str(&folder.extra_elements[index]);
                        out.push('\n');
                    }
                }
            }
            out.push_str(&format!("{pad}</Folder>\n"));
        }
        ProjectEntry::File(file) => {
            let name = relative_name(&file.path, base);
            out.push_str(&format!("{pad}<File name=\""));
            out.push_str(&xml_escape(&name));
            out.push('"');
            write_extra_attrs(out, &file.extra_attributes);
            if file.extra_elements.is_empty() {
                out.push_str(" />\n");
            } else {
                out.push_str(">\n");
                let inner = " ".repeat(indent + 4);
                for extra in &file.extra_elements {
                    out.push_str(&inner);
                    out.push_str(extra);
                    out.push('\n');
                }
                out.push_str(&format!("{pad}</File>\n"));
            }
        }
    }
}

fn write_extra_attrs(out: &mut String, attrs: &[(String, String)]) {
    for (key, value) in attrs {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        out.push_str(&xml_escape(value));
        out.push('"');
    }
}

fn relative_name(path: &Path, base: Option<&Path>) -> String {
    if let Some(base) = base
        && let Ok(relative) = path.strip_prefix(base)
    {
        return relative.to_string_lossy().into_owned();
    }
    path.to_string_lossy().into_owned()
}

fn resolve_file(name: &str, base: Option<&Path>) -> PathBuf {
    let path = PathBuf::from(name);
    if path.is_absolute() {
        path
    } else if let Some(base) = base {
        base.join(path)
    } else {
        path
    }
}

#[derive(PartialEq, Eq)]
enum OrderedChild<'a, T> {
    Entry(&'a T),
    Extra(&'a str),
}

fn ordered_children<'a, T>(
    entries: &'a [T],
    extra_elements: &'a [String],
    child_order: &[ProjectChild],
) -> Vec<OrderedChild<'a, T>> {
    resolved_child_order(entries.len(), extra_elements.len(), child_order)
        .into_iter()
        .map(|child| match child {
            ProjectChild::Entry(index) => OrderedChild::Entry(&entries[index]),
            ProjectChild::Extra(index) => OrderedChild::Extra(&extra_elements[index]),
        })
        .collect()
}

fn resolved_child_order(
    entry_count: usize,
    extra_count: usize,
    child_order: &[ProjectChild],
) -> Vec<ProjectChild> {
    if child_order.is_empty() {
        return (0..entry_count)
            .map(ProjectChild::Entry)
            .chain((0..extra_count).map(ProjectChild::Extra))
            .collect();
    }
    let mut seen_entries = vec![false; entry_count];
    let mut seen_extras = vec![false; extra_count];
    let mut resolved = Vec::with_capacity(entry_count + extra_count);
    for &child in child_order {
        match child {
            ProjectChild::Entry(index) if index < entry_count && !seen_entries[index] => {
                seen_entries[index] = true;
                resolved.push(child);
            }
            ProjectChild::Extra(index) if index < extra_count && !seen_extras[index] => {
                seen_extras[index] = true;
                resolved.push(child);
            }
            _ => {}
        }
    }
    for (index, seen) in seen_entries.iter().enumerate() {
        if !seen {
            resolved.push(ProjectChild::Entry(index));
        }
    }
    for (index, seen) in seen_extras.iter().enumerate() {
        if !seen {
            resolved.push(ProjectChild::Extra(index));
        }
    }
    resolved
}

fn remove_order_entry(order: Vec<ProjectChild>, index: usize) -> Vec<ProjectChild> {
    order
        .into_iter()
        .filter_map(|child| match child {
            ProjectChild::Entry(entry) if entry == index => None,
            ProjectChild::Entry(entry) if entry > index => Some(ProjectChild::Entry(entry - 1)),
            other => Some(other),
        })
        .collect()
}

fn push_project(workspace: &mut ProjectWorkspace, project: Project) -> usize {
    workspace.child_order = resolved_child_order(
        workspace.projects.len(),
        workspace.extra_elements.len(),
        &workspace.child_order,
    );
    let index = workspace.projects.len();
    workspace.projects.push(project);
    workspace.child_order.push(ProjectChild::Entry(index));
    index
}

struct ContainerMut<'a> {
    entries: &'a mut Vec<ProjectEntry>,
    extra_elements: &'a mut Vec<String>,
    child_order: &'a mut Vec<ProjectChild>,
}

impl ContainerMut<'_> {
    fn normalize_order(&mut self) {
        let order = resolved_child_order(
            self.entries.len(),
            self.extra_elements.len(),
            self.child_order,
        );
        *self.child_order = order;
    }

    fn push_entry(&mut self, entry: ProjectEntry) -> usize {
        self.normalize_order();
        let index = self.entries.len();
        self.entries.push(entry);
        self.child_order.push(ProjectChild::Entry(index));
        index
    }

    fn remove_entry(&mut self, index: usize) -> Option<ProjectEntry> {
        if index >= self.entries.len() {
            return None;
        }
        self.normalize_order();
        let removed = self.entries.remove(index);
        let order = std::mem::take(self.child_order);
        *self.child_order = remove_order_entry(order, index);
        Some(removed)
    }
}

fn container_mut<'a>(project: &'a mut Project, path: &[usize]) -> Option<ContainerMut<'a>> {
    let Some((first, rest)) = path.split_first() else {
        return Some(ContainerMut {
            entries: &mut project.entries,
            extra_elements: &mut project.extra_elements,
            child_order: &mut project.child_order,
        });
    };
    match project.entries.get_mut(*first)? {
        ProjectEntry::Folder(folder) => folder_container_mut(folder, rest),
        ProjectEntry::File(_) => None,
    }
}

fn folder_container_mut<'a>(
    folder: &'a mut ProjectFolder,
    path: &[usize],
) -> Option<ContainerMut<'a>> {
    let Some((first, rest)) = path.split_first() else {
        return Some(ContainerMut {
            entries: &mut folder.entries,
            extra_elements: &mut folder.extra_elements,
            child_order: &mut folder.child_order,
        });
    };
    match folder.entries.get_mut(*first)? {
        ProjectEntry::Folder(inner) => folder_container_mut(inner, rest),
        ProjectEntry::File(_) => None,
    }
}

fn collect_files(entries: &[ProjectEntry], out: &mut Vec<PathBuf>) {
    for entry in entries {
        match entry {
            ProjectEntry::Folder(folder) => collect_files(&folder.entries, out),
            ProjectEntry::File(file) => out.push(file.path.clone()),
        }
    }
}

fn entry_in<'a>(entries: &'a [ProjectEntry], path: &[usize]) -> Option<&'a ProjectEntry> {
    let (first, rest) = path.split_first()?;
    let entry = entries.get(*first)?;
    if rest.is_empty() {
        return Some(entry);
    }
    match entry {
        ProjectEntry::Folder(folder) => entry_in(&folder.entries, rest),
        ProjectEntry::File(_) => None,
    }
}

fn container_entries_mut<'a>(
    project: &'a mut Project,
    path: &[usize],
) -> Option<&'a mut Vec<ProjectEntry>> {
    container_in_mut(&mut project.entries, path)
}

fn container_in<'a>(entries: &'a [ProjectEntry], path: &[usize]) -> Option<&'a [ProjectEntry]> {
    let Some((first, rest)) = path.split_first() else {
        return Some(entries);
    };
    match entries.get(*first)? {
        ProjectEntry::Folder(folder) => container_in(&folder.entries, rest),
        ProjectEntry::File(_) => None,
    }
}

fn container_in_mut<'a>(
    entries: &'a mut Vec<ProjectEntry>,
    path: &[usize],
) -> Option<&'a mut Vec<ProjectEntry>> {
    let Some((first, rest)) = path.split_first() else {
        return Some(entries);
    };
    match entries.get_mut(*first)? {
        ProjectEntry::Folder(folder) => container_in_mut(&mut folder.entries, rest),
        ProjectEntry::File(_) => None,
    }
}

fn prefix_entries_mut<'a>(
    project: Option<&'a mut Project>,
    path: &[usize],
) -> Option<&'a mut Vec<ProjectEntry>> {
    let project = project?;
    let prefix = path.get(..path.len().saturating_sub(1))?;
    container_entries_mut(project, prefix)
}

enum OpenNode {
    Root {
        extra_attributes: Vec<(String, String)>,
    },
    Project(Project),
    Folder(ProjectFolder),
    File(ProjectFile, bool),
}

fn push_extra(stack: &mut [OpenNode], workspace: &mut ProjectWorkspace, raw: String) {
    match stack.last_mut() {
        Some(OpenNode::Root { .. }) | None => {
            let index = workspace.extra_elements.len();
            workspace.extra_elements.push(raw);
            workspace.child_order.push(ProjectChild::Extra(index));
        }
        Some(OpenNode::Project(project)) => {
            let index = project.extra_elements.len();
            project.extra_elements.push(raw);
            project.child_order.push(ProjectChild::Extra(index));
        }
        Some(OpenNode::Folder(folder)) => {
            let index = folder.extra_elements.len();
            folder.extra_elements.push(raw);
            folder.child_order.push(ProjectChild::Extra(index));
        }
        Some(OpenNode::File(file, _)) => file.extra_elements.push(raw),
    }
}

fn attach_entry(stack: &mut [OpenNode], entry: ProjectEntry) {
    match stack.last_mut() {
        Some(OpenNode::Project(project)) => {
            let index = project.entries.len();
            project.entries.push(entry);
            project.child_order.push(ProjectChild::Entry(index));
        }
        Some(OpenNode::Folder(folder)) => {
            let index = folder.entries.len();
            folder.entries.push(entry);
            folder.child_order.push(ProjectChild::Entry(index));
        }
        _ => {}
    }
}

fn pop_project(stack: &mut Vec<OpenNode>) -> Option<Project> {
    if matches!(stack.last(), Some(OpenNode::Project(_)))
        && let Some(OpenNode::Project(project)) = stack.pop()
    {
        return Some(project);
    }
    None
}

fn pop_folder(stack: &mut Vec<OpenNode>) -> Option<ProjectFolder> {
    if matches!(stack.last(), Some(OpenNode::Folder(_)))
        && let Some(OpenNode::Folder(folder)) = stack.pop()
    {
        return Some(folder);
    }
    None
}

fn pop_file(stack: &mut Vec<OpenNode>) -> Option<(ProjectFile, bool)> {
    if matches!(stack.last(), Some(OpenNode::File(..)))
        && let Some(OpenNode::File(file, valid)) = stack.pop()
    {
        return Some((file, valid));
    }
    None
}

type ExtraAttributes = Vec<(String, String)>;

fn pop_root(stack: &mut Vec<OpenNode>) -> Option<ExtraAttributes> {
    if matches!(stack.last(), Some(OpenNode::Root { .. }))
        && let Some(OpenNode::Root { extra_attributes }) = stack.pop()
    {
        return Some(extra_attributes);
    }
    None
}

fn capture_unknown(reader: &mut Reader<&[u8]>, xml: &str, start: usize) -> Result<String, String> {
    let mut depth = 1usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(_)) => depth += 1,
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(err.to_string()),
        }
    }
    let end = (reader.buffer_position() as usize).min(xml.len());
    Ok(xml.get(start..end).unwrap_or_default().trim().to_string())
}

fn attr(e: &BytesStart<'_>, key: &[u8]) -> String {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .map(|a| attribute_value(&a))
        .unwrap_or_default()
}

fn extra_attributes(e: &BytesStart<'_>, known: &[&[u8]]) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .filter(|a| !known.iter().any(|key| a.key.as_ref() == *key))
        .map(|a| {
            (
                String::from_utf8_lossy(a.key.as_ref()).into_owned(),
                attribute_value(&a),
            )
        })
        .collect()
}

fn attribute_value(a: &quick_xml::events::attributes::Attribute<'_>) -> String {
    a.normalized_value(quick_xml::XmlVersion::default())
        .map(|value| value.into_owned())
        .unwrap_or_else(|_| String::from_utf8_lossy(&a.value).into_owned())
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_ordered(haystack: &str, needles: &[&str]) {
        let mut cursor = 0;
        for needle in needles {
            let position = haystack[cursor..].find(needle).unwrap_or_else(|| {
                panic!("missing {needle:?} after byte {cursor} in:\n{haystack}")
            });
            cursor += position + needle.len();
        }
    }

    #[test]
    fn workspace_xml_roundtrip_resolves_relative_and_absolute_files() {
        let dir = std::env::temp_dir().join(format!("npp-proj-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let ws_path = dir.join("demo.xml");
        let mut ws = ProjectWorkspace::default();
        let p = ws.add_project("Demo & Co");
        let folder = ws.add_folder(p, &[], "Source").unwrap();
        let main = dir.join("src").join("main.rs");
        let outside = std::env::temp_dir().join("npp-outside-project.txt");
        ws.add_file(p, &folder, main.clone()).unwrap();
        ws.add_file(p, &[], outside.clone()).unwrap();
        ws.save(&ws_path).unwrap();
        let xml = fs::read_to_string(&ws_path).unwrap();
        assert!(xml.contains("<Project name=\"Demo &amp; Co\">"));
        let relative_main = main.strip_prefix(&dir).unwrap().to_string_lossy();
        assert!(xml.contains(&format!("<File name=\"{relative_main}\" />")));
        assert!(xml.contains(&format!(
            "<File name=\"{}\" />",
            xml_escape(&outside.to_string_lossy())
        )));
        let loaded = ProjectWorkspace::load(&ws_path).unwrap();
        assert_eq!(loaded, ws);
        assert_eq!(loaded.all_files(), vec![main, outside]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_matching_applies_filter_rules() {
        let mut ws = ProjectWorkspace::default();
        let p = ws.add_project("P");
        ws.add_file(p, &[], PathBuf::from("/tmp/a.rs")).unwrap();
        ws.add_file(p, &[], PathBuf::from("/tmp/b.txt")).unwrap();
        let f = ws.add_folder(p, &[], "Sub").unwrap();
        ws.add_file(p, &f, PathBuf::from("/tmp/c.rs")).unwrap();
        assert_eq!(ws.all_files().len(), 3);
        let filter = crate::FileFilter::parse("*.rs !c.rs");
        assert_eq!(ws.files_matching(&filter), vec![PathBuf::from("/tmp/a.rs")]);

        let base = std::env::temp_dir().join("proj-base");
        let workspace_file = base.join("ws.xml");
        let mut rooted = ProjectWorkspace::default();
        let p = rooted.add_project("Rooted");
        rooted.add_file(p, &[], base.join("tests/x.rs")).unwrap();
        rooted.add_file(p, &[], base.join("src/y.rs")).unwrap();
        rooted.add_file(p, &[], base.join(".hidden/z.rs")).unwrap();
        let filter = crate::FileFilter::parse("*.rs !\\tests");
        let files = rooted.files_matching_with(
            &filter,
            Some(&workspace_file),
            crate::WalkOptions::default(),
        );
        assert_eq!(files, vec![base.join("src/y.rs")]);
    }

    #[test]
    fn remove_and_rename_helpers() {
        let mut ws = ProjectWorkspace::default();
        let p = ws.add_project("P");
        let f = ws.add_folder(p, &[], "Folder").unwrap();
        ws.add_file(p, &f, PathBuf::from("/tmp/a.rs")).unwrap();
        assert!(ws.rename_folder(p, &f, "Renamed"));
        assert_eq!(
            ws.entry(p, &f).map(ProjectEntry::label),
            Some("Renamed".to_string())
        );
        assert_eq!(
            ws.remove_entry(p, &[0, 0]).map(|e| e.label()),
            Some("a.rs".into())
        );
        assert!(ws.entry(p, &f).is_some());
        assert_eq!(ws.remove_project(p).map(|p| p.name), Some("P".to_string()));
        assert!(ws.projects.is_empty());
    }

    #[test]
    fn rename_file_changes_only_the_name_and_rejects_separators() {
        let mut ws = ProjectWorkspace::default();
        let p = ws.add_project("P");
        let a = ws.add_file(p, &[], PathBuf::from("/tmp/dir/a.rs")).unwrap();
        assert!(ws.rename_file(p, &a, "b.rs"));
        assert_eq!(ws.all_files(), vec![PathBuf::from("/tmp/dir/b.rs")]);
        assert!(!ws.rename_file(p, &a, "sub/c.rs"));
        assert!(!ws.rename_file(p, &a, ".."));
        assert!(!ws.rename_file(p, &a, ""));
        assert!(ws.rename_entry(p, &a, "c.rs"));
        assert_eq!(ws.all_files(), vec![PathBuf::from("/tmp/dir/c.rs")]);
        let f = ws.add_folder(p, &[], "F").unwrap();
        assert!(ws.rename_entry(p, &f, "G"));
        assert_eq!(ws.entry(p, &f).map(ProjectEntry::label), Some("G".into()));
        assert!(ws.rename_project(p, "Q"));
        assert_eq!(ws.projects[0].name, "Q");
    }

    #[test]
    fn move_up_down_and_drag_drop_reorder_siblings() {
        let mut ws = ProjectWorkspace::default();
        let p0 = ws.add_project("P0");
        ws.add_project("P1");
        let p2 = ws.add_project("P2");
        assert!(!ws.move_project_up(p0));
        assert!(ws.move_project_down(p0));
        assert_eq!(
            ws.projects
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            vec!["P1", "P0", "P2"]
        );
        assert!(ws.move_project_up(p0 + 1));
        assert!(!ws.move_project_down(p2));
        assert_eq!(
            ws.projects
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            vec!["P0", "P1", "P2"]
        );

        let p = ws.projects.len() - 1;
        let a = ws.add_folder(p, &[], "A").unwrap();
        let b = ws.add_file(p, &[], PathBuf::from("/tmp/b.rs")).unwrap();
        let c = ws.add_file(p, &[], PathBuf::from("/tmp/c.rs")).unwrap();
        // A(0), b(1), c(2)
        let total = ws.container_entries(p, &[]).unwrap().len();
        assert!(ws.move_entry_up(p, &b));
        // b(0), A(1), c(2)
        assert_eq!(
            ws.entry(p, &[0]).map(ProjectEntry::label),
            Some("b.rs".into())
        );
        assert!(!ws.move_entry_up(p, &[0]));
        assert!(ws.move_entry_down(p, &[0]));
        // A(0), b(1), c(2)
        assert!(!ws.move_entry_down(p, &c));
        assert!(ws.move_entry_up(p, &b));
        // b(0), A(1), c(2)
        assert_eq!(ws.container_entries(p, &[]).unwrap().len(), total);

        // Move c into folder A.
        let folder_path = ws
            .container_entries(p, &[])
            .unwrap()
            .iter()
            .position(|entry| matches!(entry, ProjectEntry::Folder(_)))
            .unwrap();
        let file_path = ws
            .container_entries(p, &[])
            .unwrap()
            .iter()
            .position(|entry| matches!(entry, ProjectEntry::File(f) if f.path.ends_with("c.rs")))
            .unwrap();
        assert!(ws.move_entry_to(p, &[file_path], &[folder_path]).is_some());
        // Same parent is rejected (upstream isParent / canBeDropped).
        assert!(ws.move_entry_to(p, &[folder_path], &[]).is_none());
        let folder_after = ws
            .container_entries(p, &[])
            .unwrap()
            .iter()
            .position(|entry| matches!(entry, ProjectEntry::Folder(_)))
            .unwrap();
        assert!(
            ws.move_entry_to(p, &[folder_after], &[folder_after])
                .is_none()
        );
        let another_file = ws
            .container_entries(p, &[])
            .unwrap()
            .iter()
            .position(|entry| matches!(entry, ProjectEntry::File(_)))
            .unwrap();
        assert!(
            ws.move_entry_to(p, &[folder_after], &[another_file])
                .is_none()
        );
        assert!(
            ws.move_entry_to(p, &[folder_after], &[folder_after, 0])
                .is_none()
        );
        // Moving the nested file back to the project root works and lands at the end.
        let moved = ws.move_entry_to(p, &[folder_after, 0], &[]).unwrap();
        assert_eq!(moved, vec![2]);
        assert_eq!(
            ws.entry(p, &moved).map(ProjectEntry::label),
            Some("c.rs".to_string())
        );
        // Drag & drop across projects moves the entry into the target project.
        let other = ws.add_project("Other");
        let moved = ws.move_entry_between(p, &[2], other, &[]).unwrap();
        assert_eq!(moved, vec![0]);
        assert_eq!(ws.all_files().len(), 2);
        assert_eq!(
            ws.entry(other, &moved).map(ProjectEntry::label),
            Some("c.rs".to_string())
        );
        let _ = a;
    }

    #[test]
    fn modify_file_path_resolves_relative_to_workspace_and_reports_missing() {
        let dir = std::env::temp_dir().join(format!("npp-proj-path-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        let existing = dir.join("sub").join("exists.rs");
        fs::write(&existing, "x").unwrap();
        let ws_path = dir.join("demo.xml");
        let mut ws = ProjectWorkspace::default();
        let p = ws.add_project("P");
        let f = ws.add_file(p, &[], dir.join("missing.rs")).unwrap();
        assert!(matches!(
            ws.entry(p, &f),
            Some(ProjectEntry::File(file)) if file.is_missing()
        ));
        assert!(ws.set_file_path(p, &f, "sub/exists.rs", Some(&ws_path)));
        assert!(matches!(
            ws.entry(p, &f),
            Some(ProjectEntry::File(file)) if file.path == existing && !file.is_missing()
        ));
        assert!(ws.set_file_path(p, &f, "nope/absent.rs", Some(&ws_path)));
        assert!(matches!(
            ws.entry(p, &f),
            Some(ProjectEntry::File(file)) if file.is_missing()
        ));
        let abs = dir.join("sub").join("abs.rs");
        assert!(ws.set_file_path(p, &f, &abs.to_string_lossy(), Some(&ws_path)));
        assert!(matches!(ws.entry(p, &f), Some(ProjectEntry::File(file)) if file.path == abs));
        // Re-applying the same resolved path is not a change.
        assert!(!ws.set_file_path(p, &f, &abs.to_string_lossy(), Some(&ws_path)));
        assert!(!ws.set_file_path(p, &f, "sub/abs.rs", Some(&ws_path)));
        assert!(!ws.set_file_path(p, &f, "   ", Some(&ws_path)));
        let folder = ws.add_folder(p, &[], "F").unwrap();
        assert!(!ws.set_file_path(p, &folder, "x.rs", Some(&ws_path)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_xml_elements_and_attributes_survive_roundtrip() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus rootAttr="keep">
    <Project name="P" pid="42">
        <Folder name="F" color="blue">
            <File name="a.rs" lang="rust" />
            <Custom attr="1"><Inner>text &amp; more</Inner></Custom>
        </Folder>
        <ProjectExtra flag="yes" />
    </Project>
</NotepadPlus>
"#;
        let base = Path::new("/tmp/npp-unknown/demo.xml");
        let ws = ProjectWorkspace::from_xml(xml, Some(base)).unwrap();
        assert_eq!(
            ws.extra_attributes,
            vec![("rootAttr".to_string(), "keep".to_string())]
        );
        let project = &ws.projects[0];
        assert_eq!(
            project.extra_attributes,
            vec![("pid".to_string(), "42".to_string())]
        );
        assert_eq!(project.extra_elements.len(), 1);
        assert!(project.extra_elements[0].contains("<ProjectExtra flag=\"yes\" />"));
        let ProjectEntry::Folder(folder) = &project.entries[0] else {
            panic!("expected folder");
        };
        assert_eq!(
            folder.extra_attributes,
            vec![("color".to_string(), "blue".to_string())]
        );
        let ProjectEntry::File(file) = &folder.entries[0] else {
            panic!("expected file");
        };
        assert_eq!(
            file.extra_attributes,
            vec![("lang".to_string(), "rust".to_string())]
        );

        let saved = ws.to_xml(Some(base));
        assert!(saved.contains("<NotepadPlus rootAttr=\"keep\">"));
        assert!(saved.contains("<Project name=\"P\" pid=\"42\">"));
        assert!(saved.contains("<Folder name=\"F\" color=\"blue\">"));
        assert!(saved.contains("<File name=\"a.rs\" lang=\"rust\" />"));
        assert!(saved.contains("<Custom attr=\"1\"><Inner>text &amp; more</Inner></Custom>"));
        assert!(saved.contains("<ProjectExtra flag=\"yes\" />"));
        let reparsed = ProjectWorkspace::from_xml(&saved, Some(base)).unwrap();
        assert_eq!(reparsed, ws);
    }

    #[test]
    fn save_copy_writes_relative_paths_for_the_copy_location() {
        let dir = std::env::temp_dir().join(format!("npp-proj-copy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let a = dir.join("a");
        let b = dir.join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let file_a = a.join("src.rs");
        fs::write(&file_a, "x").unwrap();
        let mut ws = ProjectWorkspace::default();
        let p = ws.add_project("P");
        ws.add_file(p, &[], file_a.clone()).unwrap();
        let copy = b.join("copy.xml");
        ws.save_copy(&copy).unwrap();
        let loaded = ProjectWorkspace::load(&copy).unwrap();
        assert_eq!(loaded, ws);
        assert_eq!(loaded.all_files(), vec![file_a]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn directory_folder_skips_hidden_dirs_and_sorts() {
        let dir = std::env::temp_dir().join(format!("npp-proj-dir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("zsub")).unwrap();
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        fs::write(dir.join("b.txt"), "b").unwrap();
        fs::write(dir.join("a.txt"), "a").unwrap();
        fs::write(dir.join("zsub/c.rs"), "c").unwrap();
        fs::write(dir.join(".hidden/d.rs"), "d").unwrap();
        fs::write(dir.join(".env"), "SECRET=1").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, dir.join("loop")).unwrap();
        let folder = project_folder_from_directory("Root", &dir);
        let labels: Vec<String> = folder.entries.iter().map(ProjectEntry::label).collect();
        assert_eq!(labels, vec!["zsub", "a.txt", "b.txt"]);
        let ProjectEntry::Folder(zsub) = &folder.entries[0] else {
            panic!("expected folder");
        };
        assert_eq!(zsub.entries.len(), 1);
        assert!(
            matches!(&zsub.entries[0], ProjectEntry::File(file) if file.path.ends_with("c.rs"))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mixed_unknown_children_keep_relative_order_on_roundtrip() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus rootAttr="keep">
    <RootBefore />
    <Project name="P" pid="42">
        <ProjectBefore a="1" />
        <Folder name="F">
            <FolderBefore />
            <File name="a.rs" />
            <FolderBetween><Nested File="not-a-file" /></FolderBetween>
            <File name="b.rs" />
            <FolderAfter>tail &amp; more</FolderAfter>
        </Folder>
        <ProjectBetween />
        <File name="c.rs" />
        <ProjectAfter><File name="fake.rs" /></ProjectAfter>
    </Project>
    <RootAfter>tail</RootAfter>
</NotepadPlus>
"#;
        let base = Path::new("/tmp/npp-order/demo.xml");
        let ws = ProjectWorkspace::from_xml(xml, Some(base)).unwrap();
        assert_eq!(
            ws.extra_attributes,
            vec![("rootAttr".to_string(), "keep".to_string())]
        );
        let project = &ws.projects[0];
        assert_eq!(
            project.extra_attributes,
            vec![("pid".to_string(), "42".to_string())]
        );
        assert_eq!(project.entries.len(), 2);
        assert_eq!(project.extra_elements.len(), 3);
        let ProjectEntry::Folder(folder) = &project.entries[0] else {
            panic!("expected folder");
        };
        assert_eq!(folder.entries.len(), 2);
        assert_eq!(folder.extra_elements.len(), 3);
        // Unknown elements that contain `<File>`-looking markup stay raw.
        assert_eq!(ws.all_files().len(), 3);

        let saved = ws.to_xml(Some(base));
        assert_ordered(
            &saved,
            &[
                "<RootBefore />",
                "<Project name=\"P\" pid=\"42\">",
                "<ProjectBefore a=\"1\" />",
                "<Folder name=\"F\">",
                "<FolderBefore />",
                "<File name=\"a.rs\" />",
                "<FolderBetween><Nested File=\"not-a-file\" /></FolderBetween>",
                "<File name=\"b.rs\" />",
                "<FolderAfter>tail &amp; more</FolderAfter>",
                "</Folder>",
                "<ProjectBetween />",
                "<File name=\"c.rs\" />",
                "<ProjectAfter><File name=\"fake.rs\" /></ProjectAfter>",
                "</Project>",
                "<RootAfter>tail</RootAfter>",
            ],
        );
        let reparsed = ProjectWorkspace::from_xml(&saved, Some(base)).unwrap();
        assert_eq!(reparsed, ws);
        assert_eq!(reparsed.to_xml(Some(base)), saved);
    }

    #[test]
    fn edits_keep_unknown_children_in_relative_order() {
        let xml = r#"<NotepadPlus>
    <RootBefore />
    <Project name="P">
        <Before />
        <File name="a.rs" />
        <Between />
        <File name="b.rs" />
        <After />
    </Project>
    <Project name="Q">
        <QBefore />
        <Folder name="Sub">
            <SubBefore />
            <File name="x.rs" />
            <SubAfter />
        </Folder>
    </Project>
    <RootAfter />
</NotepadPlus>
"#;
        let base = Path::new("/tmp/npp-order-edit/ws.xml");
        let mut ws = ProjectWorkspace::from_xml(xml, Some(base)).unwrap();

        // Reordering known siblings swaps their slots; unknown siblings stay put.
        assert!(ws.move_entry_up(0, &[1]));
        let saved = ws.to_xml(Some(base));
        assert_ordered(
            &saved,
            &[
                "<Before />",
                "<File name=\"b.rs\" />",
                "<Between />",
                "<File name=\"a.rs\" />",
                "<After />",
            ],
        );

        // Renaming and changing the file path leave the unknown positions intact.
        assert!(ws.rename_file(0, &[0], "renamed.rs"));
        assert!(ws.set_file_path(0, &[1], "sub/moved.rs", Some(base)));
        let saved = ws.to_xml(Some(base));
        assert_ordered(
            &saved,
            &[
                "<Before />",
                "<File name=\"renamed.rs\" />",
                "<Between />",
                "<File name=\"sub/moved.rs\" />",
                "<After />",
            ],
        );

        // Adding into a nested folder appends after its existing children, then
        // moving it up swaps slots while the folder's unknown case stays.
        ws.add_file(1, &[0], PathBuf::from("/tmp/npp-order-edit/Sub/y.rs"))
            .unwrap();
        let saved = ws.to_xml(Some(base));
        assert_ordered(
            &saved,
            &[
                "<Folder name=\"Sub\">",
                "<SubBefore />",
                "<File name=\"x.rs\" />",
                "<SubAfter />",
                "<File name=\"Sub/y.rs\" />",
                "</Folder>",
            ],
        );
        assert!(ws.move_entry_up(1, &[0, 1]));
        let saved = ws.to_xml(Some(base));
        assert_ordered(
            &saved,
            &[
                "<SubBefore />",
                "<File name=\"Sub/y.rs\" />",
                "<SubAfter />",
                "<File name=\"x.rs\" />",
                "</Folder>",
            ],
        );

        // Removing a known entry drops only its slot.
        assert!(ws.remove_entry(0, &[0]).is_some());
        let saved = ws.to_xml(Some(base));
        assert_ordered(
            &saved,
            &[
                "<Project name=\"P\">",
                "<Before />",
                "<Between />",
                "<File name=\"sub/moved.rs\" />",
                "<After />",
                "</Project>",
            ],
        );

        // Cross-project drag & drop appends in the target project and keeps the
        // source project's unknown children in order.
        let moved = ws.move_entry_between(0, &[0], 1, &[]).unwrap();
        assert_eq!(moved, vec![1]);
        let saved = ws.to_xml(Some(base));
        assert_ordered(
            &saved,
            &[
                "<Project name=\"P\">",
                "<Before />",
                "<Between />",
                "<After />",
                "</Project>",
                "<Project name=\"Q\">",
                "<QBefore />",
                "<Folder name=\"Sub\">",
                "</Folder>",
                "<File name=\"sub/moved.rs\" />",
                "</Project>",
            ],
        );

        // Removing a project updates the root child order without moving the
        // root's unknown elements around the remaining projects.
        assert!(ws.remove_project(0).is_some());
        let saved = ws.to_xml(Some(base));
        assert_ordered(
            &saved,
            &[
                "<RootBefore />",
                "<Project name=\"Q\">",
                "<QBefore />",
                "<Folder name=\"Sub\">",
                "</Folder>",
                "<File name=\"sub/moved.rs\" />",
                "</Project>",
                "<RootAfter />",
            ],
        );
        let reparsed = ProjectWorkspace::from_xml(&saved, Some(base)).unwrap();
        assert_eq!(reparsed, ws);
    }

    #[test]
    fn legacy_child_order_writes_entries_then_extra_elements() {
        let mut project = Project {
            name: "P".into(),
            ..Project::default()
        };
        project.entries.push(ProjectEntry::File(ProjectFile {
            path: PathBuf::from("/tmp/legacy/a.rs"),
            ..ProjectFile::default()
        }));
        let mut folder = ProjectFolder {
            name: "F".into(),
            ..ProjectFolder::default()
        };
        folder.entries.push(ProjectEntry::File(ProjectFile {
            path: PathBuf::from("/tmp/legacy/b.rs"),
            ..ProjectFile::default()
        }));
        folder.extra_elements.push("<FolderExtra />".into());
        project.entries.push(ProjectEntry::Folder(folder));
        project.extra_elements.push("<LegacyExtra />".into());
        let ws = ProjectWorkspace {
            projects: vec![project],
            ..ProjectWorkspace::default()
        };
        let saved = ws.to_xml(None);
        assert_ordered(
            &saved,
            &[
                "<File name=\"/tmp/legacy/a.rs\" />",
                "<Folder name=\"F\">",
                "<File name=\"/tmp/legacy/b.rs\" />",
                "<FolderExtra />",
                "</Folder>",
                "<LegacyExtra />",
                "</Project>",
            ],
        );
        let reparsed = ProjectWorkspace::from_xml(&saved, None).unwrap();
        assert_eq!(reparsed, ws);
    }

    #[test]
    fn invalid_xml_is_reported() {
        let err = ProjectWorkspace::from_xml("<NotepadPlus><Project", None).unwrap_err();
        assert!(!err.is_empty());
    }
}
