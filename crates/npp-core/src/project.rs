//! Project Panel workspaces (upstream `WinControls/ProjectPanel/ProjectPanel.*`).
//!
//! A project workspace is an XML file with a `<NotepadPlus>` root containing
//! `<Project name="...">` nodes, optional nested `<Folder name="...">` nodes and
//! `<File name="..." />` leaves. File names are resolved relative to the
//! workspace file on load and written back relative to it when possible.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// One saved project workspace (a Project Panel's tree).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectWorkspace {
    pub projects: Vec<Project>,
}

/// A top-level project node.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub entries: Vec<ProjectEntry>,
}

/// A node inside a project or folder, preserving document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectEntry {
    Folder(ProjectFolder),
    File(PathBuf),
}

/// A project folder containing nested folders and files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFolder {
    pub name: String,
    pub entries: Vec<ProjectEntry>,
}

impl ProjectEntry {
    /// Display label (folder name or file name).
    pub fn label(&self) -> String {
        match self {
            ProjectEntry::Folder(folder) => folder.name.clone(),
            ProjectEntry::File(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        }
    }
}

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
            match reader.read_event() {
                Ok(Event::Start(e)) => match e.local_name().as_ref() {
                    b"Project" => stack.push(OpenNode::project(attr(&e, b"name"))),
                    b"Folder" => stack.push(OpenNode::folder(attr(&e, b"name"))),
                    b"File" => {
                        if let Some(node) = stack.last_mut() {
                            let name = attr(&e, b"name");
                            if !name.is_empty() {
                                node.entries
                                    .push(ProjectEntry::File(resolve_file(&name, base)));
                            }
                        }
                    }
                    _ => {}
                },
                Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                    b"Project" => {
                        workspace.projects.push(Project {
                            name: attr(&e, b"name"),
                            entries: Vec::new(),
                        });
                    }
                    b"Folder" => {
                        if let Some(node) = stack.last_mut() {
                            node.entries.push(ProjectEntry::Folder(ProjectFolder {
                                name: attr(&e, b"name"),
                                entries: Vec::new(),
                            }));
                        }
                    }
                    b"File" => {
                        if let Some(node) = stack.last_mut() {
                            let name = attr(&e, b"name");
                            if !name.is_empty() {
                                node.entries
                                    .push(ProjectEntry::File(resolve_file(&name, base)));
                            }
                        }
                    }
                    _ => {}
                },
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    b"Folder" => {
                        if let Some(OpenNode {
                            kind: OpenKind::Folder,
                            name,
                            entries,
                        }) = stack.pop()
                        {
                            let folder = ProjectEntry::Folder(ProjectFolder { name, entries });
                            if let Some(parent) = stack.last_mut() {
                                parent.entries.push(folder);
                            }
                        }
                    }
                    b"Project" => {
                        if let Some(OpenNode {
                            kind: OpenKind::Project,
                            name,
                            entries,
                        }) = stack.pop()
                        {
                            workspace.projects.push(Project { name, entries });
                        }
                    }
                    _ => {}
                },
                Ok(Event::Eof) => break,
                Err(err) => return Err(err.to_string()),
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
        out.push_str("<NotepadPlus>\n");
        for project in &self.projects {
            out.push_str(&format!(
                "    <Project name=\"{}\">\n",
                xml_escape(&project.name)
            ));
            write_entries(&mut out, &project.entries, base, 8);
            out.push_str("    </Project>\n");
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
        let index = self.projects.len();
        self.projects.push(Project {
            name: name.into(),
            entries: Vec::new(),
        });
        index
    }

    /// Add a folder under a project or nested folder (`parent_path` empty =
    /// project root). Returns the new entry path.
    pub fn add_folder(
        &mut self,
        project: usize,
        parent_path: &[usize],
        name: impl Into<String>,
    ) -> Option<Vec<usize>> {
        let entries = container_entries_mut(self.projects.get_mut(project)?, parent_path)?;
        let index = entries.len();
        entries.push(ProjectEntry::Folder(ProjectFolder {
            name: name.into(),
            entries: Vec::new(),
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
        let entries = container_entries_mut(self.projects.get_mut(project)?, parent_path)?;
        let index = entries.len();
        entries.push(ProjectEntry::Folder(folder));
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
        let entries = container_entries_mut(self.projects.get_mut(project)?, parent_path)?;
        let index = entries.len();
        entries.push(ProjectEntry::File(path));
        let mut entry_path = parent_path.to_vec();
        entry_path.push(index);
        Some(entry_path)
    }

    /// Remove a project or entry at `path`. Returns the removed entry.
    pub fn remove_entry(&mut self, project: usize, path: &[usize]) -> Option<ProjectEntry> {
        let (last, prefix) = path.split_last()?;
        let entries = container_entries_mut(self.projects.get_mut(project)?, prefix)?;
        (last < &entries.len()).then(|| entries.remove(*last))
    }

    /// Remove a whole project by index.
    pub fn remove_project(&mut self, project: usize) -> Option<Project> {
        (project < self.projects.len()).then(|| self.projects.remove(project))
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

    /// Resolve an entry at `path` for read-only inspection.
    pub fn entry(&self, project: usize, path: &[usize]) -> Option<&ProjectEntry> {
        let project = self.projects.get(project)?;
        entry_in(&project.entries, path)
    }
}

/// Build a folder tree by recursively adding files under `dir` (upstream
/// `recursiveAddFilesFrom`). Hidden directories are skipped.
pub fn project_folder_from_directory(name: impl Into<String>, dir: &Path) -> ProjectFolder {
    let mut folder = ProjectFolder {
        name: name.into(),
        entries: Vec::new(),
    };
    let mut visited = std::collections::HashSet::new();
    collect_directory_entries(&mut folder.entries, dir, 0, &mut visited);
    folder
}

fn collect_directory_entries(
    entries: &mut Vec<ProjectEntry>,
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
            entries: Vec::new(),
        };
        collect_directory_entries(&mut child.entries, &path, depth + 1, visited);
        entries.push(ProjectEntry::Folder(child));
    }
    for path in files {
        entries.push(ProjectEntry::File(path));
    }
}

fn write_entries(out: &mut String, entries: &[ProjectEntry], base: Option<&Path>, indent: usize) {
    let pad = " ".repeat(indent);
    for entry in entries {
        match entry {
            ProjectEntry::Folder(folder) => {
                out.push_str(&format!(
                    "{pad}<Folder name=\"{}\">\n",
                    xml_escape(&folder.name)
                ));
                write_entries(out, &folder.entries, base, indent + 4);
                out.push_str(&format!("{pad}</Folder>\n"));
            }
            ProjectEntry::File(path) => {
                let name = relative_name(path, base);
                out.push_str(&format!("{pad}<File name=\"{}\" />\n", xml_escape(&name)));
            }
        }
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

fn collect_files(entries: &[ProjectEntry], out: &mut Vec<PathBuf>) {
    for entry in entries {
        match entry {
            ProjectEntry::Folder(folder) => collect_files(&folder.entries, out),
            ProjectEntry::File(path) => out.push(path.clone()),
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

struct OpenNode {
    kind: OpenKind,
    name: String,
    entries: Vec<ProjectEntry>,
}

enum OpenKind {
    Project,
    Folder,
}

impl OpenNode {
    fn project(name: String) -> Self {
        Self {
            kind: OpenKind::Project,
            name,
            entries: Vec::new(),
        }
    }

    fn folder(name: String) -> Self {
        Self {
            kind: OpenKind::Folder,
            name,
            entries: Vec::new(),
        }
    }
}

fn attr(e: &BytesStart<'_>, key: &[u8]) -> String {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .map(|a| {
            a.normalized_value(quick_xml::XmlVersion::default())
                .map(|value| value.into_owned())
                .unwrap_or_else(|_| String::from_utf8_lossy(&a.value).into_owned())
        })
        .unwrap_or_default()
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
        assert!(xml.contains("<File name=\"src/main.rs\" />"));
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
        assert!(matches!(&zsub.entries[0], ProjectEntry::File(p) if p.ends_with("c.rs")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_xml_is_reported() {
        let err = ProjectWorkspace::from_xml("<NotepadPlus><Project", None).unwrap_err();
        assert!(!err.is_empty());
    }
}
