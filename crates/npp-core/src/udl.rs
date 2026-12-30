//! User Defined Languages (UDL), Notepad++'s `userDefineLang.xml` format.
//!
//! A UDL describes a custom language by extension: keyword lists, comment and
//! delimiter markers, and per-token styles. Upstream reference:
//! `PowerEditor/src/WinControls/UserDefineDialog/*` and
//! `PowerEditor/src/ScintillaComponent/UserDefineLanguage*`.
//!
//! We parse the v2.x XML and expose enough to build a lexer and a style table:
//! keyword classes (`Keywords1`…`Keywords8`), the comment markers (`00`/`01`
//! line, `02`/`03` block) and the `<WordsStyle>` colours.

use std::fmt;
use std::path::{Path, PathBuf};

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::config::Config;
use crate::style::StyleDef;

/// Error returned by UDL validation, parsing and file operations.
#[derive(Debug)]
pub enum UdlError {
    Io(std::io::Error),
    InvalidXml(String),
    NoLanguages,
    MissingName,
    MissingExtension(String),
    DuplicateName(String),
    NotFound(String),
}

impl fmt::Display for UdlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::InvalidXml(msg) => write!(f, "invalid UDL XML: {msg}"),
            Self::NoLanguages => write!(f, "no <UserLang> definition found"),
            Self::MissingName => write!(f, "language name is empty"),
            Self::MissingExtension(name) => write!(f, "language \"{name}\" has no extensions"),
            Self::DuplicateName(name) => write!(f, "language \"{name}\" already exists"),
            Self::NotFound(name) => write!(f, "language \"{name}\" was not found"),
        }
    }
}

impl std::error::Error for UdlError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for UdlError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// One `<UserLang>` definition.
#[derive(Debug, Clone, PartialEq)]
pub struct UdlDef {
    pub name: String,
    /// Lower-cased file extensions (without the dot).
    pub extensions: Vec<String>,
    /// `(class, words)` pairs, e.g. `("Keywords1", "int float")`.
    pub keywords: Vec<(String, String)>,
    /// Line comment opener (`00`), if any.
    pub comment_line: Option<String>,
    /// Block comment opener (`02`) / closer (`03`), if any.
    pub comment_start: Option<String>,
    pub comment_end: Option<String>,
    /// Per-token styles (name + colours).
    pub styles: Vec<StyleDef>,
    /// `caseIgnored="yes"` in `<Global>`.
    pub case_ignored: bool,
}

impl UdlDef {
    /// Parse every `<UserLang>` in a UDL XML document (lenient).
    pub fn parse(xml: &str) -> Vec<UdlDef> {
        parse_udl_xml(xml, false).unwrap_or_default()
    }

    /// Strictly parse a UDL XML document, rejecting malformed XML, a missing
    /// or non-`NotepadPlus` root, and documents without any `<UserLang>`.
    pub fn parse_strict(xml: &str) -> Result<Vec<UdlDef>, UdlError> {
        let defs = parse_udl_xml(xml, true)?;
        if defs.is_empty() {
            return Err(UdlError::NoLanguages);
        }
        Ok(defs)
    }

    /// Validate the fields required for saving, importing and exporting.
    pub fn validate(&self) -> Result<(), UdlError> {
        if self.name.trim().is_empty() {
            return Err(UdlError::MissingName);
        }
        if self
            .extensions
            .iter()
            .all(|ext| ext.trim().trim_start_matches('.').is_empty())
        {
            return Err(UdlError::MissingExtension(self.name.clone()));
        }
        Ok(())
    }

    /// Replace (or remove, when `words` is empty) a keyword class while
    /// preserving the other classes.
    pub fn set_keyword_class(&mut self, class: &str, words: &str) {
        let trimmed = words.trim();
        if trimmed.is_empty() {
            self.keywords
                .retain(|(name, _)| !name.eq_ignore_ascii_case(class));
            return;
        }
        if let Some((_, existing)) = self
            .keywords
            .iter_mut()
            .find(|(name, _)| name.eq_ignore_ascii_case(class))
        {
            *existing = trimmed.to_string();
        } else {
            self.keywords
                .insert(0, (class.to_string(), trimmed.to_string()));
        }
    }

    /// Whether `ext` (with or without a leading dot) is handled by this UDL.
    pub fn matches_extension(&self, ext: &str) -> bool {
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        !ext.is_empty() && self.extensions.contains(&ext)
    }

    /// Words for a keyword class, if present.
    pub fn keyword_class(&self, class: &str) -> Option<&str> {
        self.keywords
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(class))
            .map(|(_, words)| words.as_str())
    }

    /// Serialize this definition to Notepad++ `userDefineLang.xml` format so it
    /// can be written back and re-parsed (round-trip).
    pub fn to_xml(&self) -> String {
        let mut out = String::from("<NotepadPlus>\n");
        out.push_str(&self.to_userlang_xml());
        out.push_str("</NotepadPlus>\n");
        out
    }

    /// Serialize just the `<UserLang>` element (no `<NotepadPlus>` wrapper).
    fn to_userlang_xml(&self) -> String {
        let ext = self.extensions.join(" ");
        let mut out = String::new();
        out.push_str(&format!(
            "  <UserLang name=\"{}\" ext=\"{}\" udlVersion=\"2.1\">\n",
            xml_escape(&self.name),
            xml_escape(&ext)
        ));
        // Comments: `00<line> 01<end> 02<blockstart> 03<blockend>`.
        let mut comments = String::new();
        if let Some(line) = &self.comment_line {
            comments.push_str(&format!("00{line}"));
        }
        if let Some(start) = &self.comment_start {
            comments.push_str(&format!(" 02{start}"));
        }
        if let Some(end) = &self.comment_end {
            comments.push_str(&format!(" 03{end}"));
        }
        out.push_str(&format!(
            "    <Settings>\n      <Global caseIgnored=\"{}\" />\n",
            if self.case_ignored { "yes" } else { "no" }
        ));
        out.push_str(&format!(
            "      <Keywords name=\"Comments\">{}</Keywords>\n    </Settings>\n",
            xml_escape(&comments)
        ));
        out.push_str("    <KeywordLists>\n");
        for (class, words) in &self.keywords {
            out.push_str(&format!(
                "      <Keywords name=\"{}\">{}</Keywords>\n",
                xml_escape(class),
                xml_escape(words)
            ));
        }
        out.push_str("    </KeywordLists>\n");
        if self.styles.is_empty() {
            out.push_str("    <Styles />\n");
        } else {
            out.push_str("    <Styles>\n");
            for style in &self.styles {
                out.push_str("      <WordsStyle name=\"");
                out.push_str(&xml_escape(&style.name));
                out.push('"');
                if let Some(fg) = style.fg_color {
                    out.push_str(&format!(" fgColor=\"{:06X}\"", fg & 0xFFFFFF));
                }
                if let Some(bg) = style.bg_color {
                    out.push_str(&format!(" bgColor=\"{:06X}\"", bg & 0xFFFFFF));
                }
                if let Some(font) = &style.font_name {
                    out.push_str(&format!(" fontName=\"{}\"", xml_escape(font)));
                }
                out.push_str(&format!(" fontStyle=\"{}\"", style.font_style));
                if let Some(size) = style.font_size {
                    out.push_str(&format!(" fontSize=\"{size}\""));
                }
                out.push_str(" />\n");
            }
            out.push_str("    </Styles>\n");
        }
        out.push_str("  </UserLang>\n");
        out
    }
}

/// Serialize several definitions into one valid `userDefineLang.xml` document.
pub fn defs_to_xml(defs: &[UdlDef]) -> String {
    let mut out = String::from("<NotepadPlus>\n");
    for def in defs {
        out.push_str(&def.to_userlang_xml());
    }
    out.push_str("</NotepadPlus>\n");
    out
}

/// Escape XML special characters for attribute/text content.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// One definition written by an import.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedUdl {
    pub name: String,
    pub path: PathBuf,
}

/// All loaded UDL definitions.
#[derive(Debug, Clone, Default)]
pub struct UdlTable {
    langs: Vec<UdlDef>,
}

impl UdlTable {
    pub fn from_defs(langs: Vec<UdlDef>) -> Self {
        Self { langs }
    }

    /// Load from `~/.config/notepadpp-rs/userDefineLang.xml` and every
    /// `~/.config/notepadpp-rs/udl/*.xml`.
    pub fn load() -> Self {
        Self::load_from_dir(&Config::config_dir())
    }

    pub fn load_from_dir(dir: &Path) -> Self {
        let mut langs = Vec::new();
        for path in udl_source_paths(dir) {
            if let Ok(text) = std::fs::read_to_string(&path) {
                langs.extend(UdlDef::parse(&text));
            }
        }
        Self { langs }
    }

    pub fn is_empty(&self) -> bool {
        self.langs.is_empty()
    }

    pub fn all(&self) -> &[UdlDef] {
        &self.langs
    }

    /// First UDL handling the given extension.
    pub fn by_extension(&self, ext: &str) -> Option<&UdlDef> {
        self.langs.iter().find(|udl| udl.matches_extension(ext))
    }

    /// Directory holding individual UDL files (`<config>/udl`).
    pub fn udl_dir() -> PathBuf {
        Config::config_dir().join("udl")
    }

    /// Write `def` to `<config>/udl/<name>.xml` (sanitized file name).
    pub fn save_udl(def: &UdlDef) -> std::io::Result<PathBuf> {
        let dir = Self::udl_dir();
        std::fs::create_dir_all(&dir)?;
        let file = format!("{}.xml", sanitize_file_name(&def.name));
        let path = dir.join(file);
        crate::atomic::atomic_write_private_str(&path, &def.to_xml())?;
        Ok(path)
    }

    /// Validate and create a new UDL, rejecting duplicate names.
    pub fn create_udl(def: &UdlDef) -> Result<PathBuf, UdlError> {
        Self::create_udl_in_dir(&Config::config_dir(), def)
    }

    fn create_udl_in_dir(dir: &Path, def: &UdlDef) -> Result<PathBuf, UdlError> {
        def.validate()?;
        let existing = Self::load_from_dir(dir);
        if existing.all().iter().any(|d| d.name == def.name) {
            return Err(UdlError::DuplicateName(def.name.clone()));
        }
        std::fs::create_dir_all(dir.join("udl"))?;
        let path = unique_udl_path(dir, &def.name, &[]);
        crate::atomic::atomic_write_private_str(&path, &def.to_xml())?;
        Ok(path)
    }

    /// Update an installed UDL (`old_name`) with `def`, preserving unrelated
    /// definitions and styles. Renaming a UDL loaded from `udl/<x>.xml` moves
    /// it to `udl/<sanitized new name>.xml`; a UDL loaded from
    /// `userDefineLang.xml` stays in that file.
    pub fn update_udl(old_name: &str, def: &UdlDef) -> Result<PathBuf, UdlError> {
        Self::update_udl_in_dir(&Config::config_dir(), old_name, def)
    }

    fn update_udl_in_dir(dir: &Path, old_name: &str, def: &UdlDef) -> Result<PathBuf, UdlError> {
        def.validate()?;
        let sources = read_udl_sources(dir);
        if !sources
            .iter()
            .any(|(_, defs)| defs.iter().any(|d| d.name == old_name))
        {
            return Err(UdlError::NotFound(old_name.to_string()));
        }
        for (_, defs) in &sources {
            if defs
                .iter()
                .any(|d| d.name == def.name && d.name != old_name)
            {
                return Err(UdlError::DuplicateName(def.name.clone()));
            }
        }
        let main_path = dir.join("userDefineLang.xml");
        let primary_is_main = sources
            .iter()
            .find(|(_, defs)| defs.iter().any(|d| d.name == old_name))
            .is_some_and(|(path, _)| path == &main_path);
        if old_name == def.name || primary_is_main {
            return replace_udl_in_sources(&sources, &main_path, old_name, def);
        }

        // Rename inside `udl/`: write the renamed definition to a safe
        // canonical path (unique suffix if an unrelated file is in the way),
        // then drop the old definition from its source files.
        let old_paths: Vec<PathBuf> = sources
            .iter()
            .filter(|(_, defs)| defs.iter().any(|d| d.name == old_name))
            .map(|(path, _)| path.clone())
            .collect();
        let target = unique_udl_path(dir, &def.name, &old_paths);
        let mut target_defs = Vec::new();
        for (path, defs) in &sources {
            if path == &target {
                target_defs.extend(defs.iter().filter(|d| d.name != old_name).cloned());
            }
        }
        target_defs.push(def.clone());
        std::fs::create_dir_all(dir.join("udl"))?;
        write_udl_source(&target, &target_defs, false)?;
        for (path, defs) in &sources {
            if path == &target || !defs.iter().any(|d| d.name == old_name) {
                continue;
            }
            let remaining: Vec<UdlDef> = defs
                .iter()
                .filter(|d| d.name != old_name)
                .cloned()
                .collect();
            write_udl_source(path, &remaining, path == &main_path)?;
        }
        Ok(target)
    }

    /// Delete every definition named `name` from the config's UDL sources
    /// (`udl/*.xml` and `userDefineLang.xml`), returning how many files were
    /// changed. Sources are discovered by scanning, so this also works for
    /// files whose name does not match the sanitized UDL name.
    pub fn delete_udl(name: &str) -> std::io::Result<usize> {
        Self::delete_udl_in_dir(&Config::config_dir(), name)
    }

    fn delete_udl_in_dir(dir: &Path, name: &str) -> std::io::Result<usize> {
        let mut changed = 0;
        for path in udl_source_paths(dir) {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let defs = UdlDef::parse(&text);
            let total = defs.len();
            let remaining: Vec<UdlDef> = defs.into_iter().filter(|d| d.name != name).collect();
            if remaining.len() == total {
                continue;
            }
            write_udl_source(&path, &remaining, path == dir.join("userDefineLang.xml"))?;
            changed += 1;
        }
        Ok(changed)
    }

    /// Import every `<UserLang>` from a UDL XML file into `udl/*.xml`.
    /// Validation is all-or-nothing: malformed XML, missing names/extensions,
    /// duplicate names inside the file, and collisions with installed UDLs
    /// reject the import without writing anything.
    pub fn import_udl_file(source: &Path) -> Result<Vec<ImportedUdl>, UdlError> {
        Self::import_udl_file_in_dir(&Config::config_dir(), source)
    }

    fn import_udl_file_in_dir(dir: &Path, source: &Path) -> Result<Vec<ImportedUdl>, UdlError> {
        let bytes = std::fs::read(source)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| UdlError::InvalidXml("file is not valid UTF-8".to_string()))?;
        let defs = UdlDef::parse_strict(&text)?;
        let mut seen = std::collections::HashSet::new();
        for def in &defs {
            def.validate()?;
            if !seen.insert(def.name.clone()) {
                return Err(UdlError::DuplicateName(def.name.clone()));
            }
        }
        let existing = Self::load_from_dir(dir);
        for def in &defs {
            if existing.all().iter().any(|d| d.name == def.name) {
                return Err(UdlError::DuplicateName(def.name.clone()));
            }
        }
        std::fs::create_dir_all(dir.join("udl"))?;
        let mut imported = Vec::with_capacity(defs.len());
        for def in defs {
            let path = unique_udl_path(dir, &def.name, &[]);
            crate::atomic::atomic_write_private_str(&path, &def.to_xml())?;
            imported.push(ImportedUdl {
                name: def.name,
                path,
            });
        }
        Ok(imported)
    }

    /// Write one UDL definition to `dest` as a Notepad++ UDL XML document.
    pub fn export_udl(def: &UdlDef, dest: &Path) -> Result<(), UdlError> {
        def.validate()?;
        crate::atomic::atomic_write_str(dest, &def.to_xml())?;
        Ok(())
    }

    /// Default export file name for a UDL (`<sanitized name>.xml`).
    pub fn export_file_name(name: &str) -> String {
        format!("{}.xml", sanitize_file_name(name))
    }
}

/// Source files in load order: `userDefineLang.xml` first, then sorted
/// `udl/*.xml`.
fn udl_source_paths(dir: &Path) -> Vec<PathBuf> {
    let mut files = vec![dir.join("userDefineLang.xml")];
    let udl_dir = dir.join("udl");
    if let Ok(entries) = std::fs::read_dir(&udl_dir) {
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .map(|x| x.eq_ignore_ascii_case("xml"))
                    .unwrap_or(false)
            })
            .collect();
        paths.sort();
        files.extend(paths);
    }
    files
}

/// Read existing UDL source files, skipping unreadable or definition-less
/// files.
fn read_udl_sources(dir: &Path) -> Vec<(PathBuf, Vec<UdlDef>)> {
    let mut sources = Vec::new();
    for path in udl_source_paths(dir) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let defs = UdlDef::parse(&text);
        if !defs.is_empty() {
            sources.push((path, defs));
        }
    }
    sources
}

/// Write `defs` to one source file; an empty individual file is removed and
/// an empty `userDefineLang.xml` keeps an empty root document.
fn write_udl_source(path: &Path, defs: &[UdlDef], is_main: bool) -> std::io::Result<()> {
    if defs.is_empty() {
        if is_main {
            crate::atomic::atomic_write_private_str(path, "<NotepadPlus>\n</NotepadPlus>\n")
        } else {
            std::fs::remove_file(path)
        }
    } else if !is_main && defs.len() == 1 {
        crate::atomic::atomic_write_private_str(path, &defs[0].to_xml())
    } else {
        crate::atomic::atomic_write_private_str(path, &defs_to_xml(defs))
    }
}

/// Replace `old_name` in the first source containing it (dropping duplicates
/// from later sources) without moving the primary file.
fn replace_udl_in_sources(
    sources: &[(PathBuf, Vec<UdlDef>)],
    main_path: &Path,
    old_name: &str,
    def: &UdlDef,
) -> Result<PathBuf, UdlError> {
    let mut primary: Option<PathBuf> = None;
    for (path, defs) in sources {
        if !defs.iter().any(|d| d.name == old_name) {
            continue;
        }
        if primary.is_none() {
            let mut replaced = false;
            let mut updated = Vec::with_capacity(defs.len());
            for d in defs {
                if d.name == old_name {
                    if !replaced {
                        updated.push(def.clone());
                        replaced = true;
                    }
                } else {
                    updated.push(d.clone());
                }
            }
            write_udl_source(path, &updated, path == main_path)?;
            primary = Some(path.clone());
        } else {
            let remaining: Vec<UdlDef> = defs
                .iter()
                .filter(|d| d.name != old_name)
                .cloned()
                .collect();
            write_udl_source(path, &remaining, path == main_path)?;
        }
    }
    Ok(primary.expect("caller verified old_name exists"))
}

/// Pick `<dir>/udl/<sanitized name>.xml`, appending `-2`, `-3`, … when an
/// unrelated file already occupies the path. Paths in `exclude` are treated
/// as safe to replace (they are being rewritten by the same operation).
fn unique_udl_path(dir: &Path, name: &str, exclude: &[PathBuf]) -> PathBuf {
    let udl_dir = dir.join("udl");
    let base = sanitize_file_name(name);
    let mut index = 1u32;
    loop {
        let file = if index == 1 {
            format!("{base}.xml")
        } else {
            format!("{base}-{index}.xml")
        };
        let candidate = udl_dir.join(file);
        if !candidate.exists() || exclude.iter().any(|p| p == &candidate) {
            return candidate;
        }
        index += 1;
    }
}

/// Replace characters that are unsafe in a file name.
fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "userlang".to_string()
    } else {
        trimmed
    }
}

fn parse_udl_xml(xml: &str, strict: bool) -> Result<Vec<UdlDef>, UdlError> {
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut defs: Vec<UdlDef> = Vec::new();
    let mut current: Option<UdlDef> = None;
    let mut keyword_name: Option<String> = None;
    let mut keyword_text = String::new();
    let mut saw_root = false;
    let mut root_closed = false;
    let mut depth = 0usize;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if strict {
                    if !saw_root {
                        if e.local_name().as_ref() != b"NotepadPlus" {
                            return Err(UdlError::InvalidXml(
                                "root element must be <NotepadPlus>".to_string(),
                            ));
                        }
                        saw_root = true;
                    } else if root_closed {
                        return Err(UdlError::InvalidXml(
                            "unexpected element after </NotepadPlus>".to_string(),
                        ));
                    }
                    depth += 1;
                }
                match e.local_name().as_ref() {
                    b"UserLang" => current = Some(udl_from_element(&e)),
                    b"Global" => {
                        if let Some(def) = current.as_mut() {
                            def.case_ignored =
                                xml_attr(&e, b"caseIgnored").eq_ignore_ascii_case("yes");
                        }
                    }
                    b"Keywords" => {
                        keyword_name = Some(xml_attr(&e, b"name"));
                        keyword_text.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                if strict {
                    if !saw_root {
                        if e.local_name().as_ref() != b"NotepadPlus" {
                            return Err(UdlError::InvalidXml(
                                "root element must be <NotepadPlus>".to_string(),
                            ));
                        }
                        saw_root = true;
                        root_closed = true;
                    } else if root_closed {
                        return Err(UdlError::InvalidXml(
                            "unexpected element after </NotepadPlus>".to_string(),
                        ));
                    }
                }
                match e.local_name().as_ref() {
                    b"UserLang" => defs.push(udl_from_element(&e)),
                    b"WordsStyle" => {
                        if let Some(def) = current.as_mut() {
                            def.styles.push(parse_style(&e));
                        }
                    }
                    b"Global" => {
                        if let Some(def) = current.as_mut() {
                            def.case_ignored =
                                xml_attr(&e, b"caseIgnored").eq_ignore_ascii_case("yes");
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if keyword_name.is_some() {
                    let raw = e.decode().unwrap_or_default();
                    keyword_text.push_str(&raw);
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if keyword_name.is_some() {
                    keyword_text.push_str(&resolve_general_ref(&e));
                }
            }
            Ok(Event::CData(e)) => {
                if keyword_name.is_some() {
                    let raw = e.decode().unwrap_or_default();
                    keyword_text.push_str(&raw);
                }
            }
            Ok(Event::End(e)) => {
                if strict {
                    if depth == 0 {
                        return Err(UdlError::InvalidXml(
                            "unexpected closing element".to_string(),
                        ));
                    }
                    depth -= 1;
                    if depth == 0 {
                        root_closed = true;
                    }
                }
                match e.local_name().as_ref() {
                    b"Keywords" => {
                        if let (Some(def), Some(name)) = (current.as_mut(), keyword_name.take()) {
                            apply_keyword_text(def, &name, keyword_text.trim());
                        }
                        keyword_text.clear();
                    }
                    b"UserLang" => {
                        if let Some(def) = current.take() {
                            defs.push(def);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                if strict {
                    return Err(UdlError::InvalidXml(e.to_string()));
                }
                break;
            }
            _ => {}
        }
    }
    if strict {
        if !saw_root {
            return Err(UdlError::InvalidXml(
                "missing <NotepadPlus> root element".to_string(),
            ));
        }
        if !root_closed || depth != 0 {
            return Err(UdlError::InvalidXml(
                "unclosed element in <NotepadPlus>".to_string(),
            ));
        }
    }
    Ok(defs)
}

fn udl_from_element(e: &quick_xml::events::BytesStart<'_>) -> UdlDef {
    let name = xml_attr(e, b"name");
    let ext = xml_attr(e, b"ext");
    UdlDef {
        name,
        extensions: parse_extensions(&ext),
        keywords: Vec::new(),
        comment_line: None,
        comment_start: None,
        comment_end: None,
        styles: Vec::new(),
        case_ignored: false,
    }
}

fn resolve_general_ref(e: &quick_xml::events::BytesRef<'_>) -> String {
    if let Ok(Some(ch)) = e.resolve_char_ref() {
        return ch.to_string();
    }
    let name = String::from_utf8_lossy(&e[..]);
    match name.as_ref() {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" => "'".to_string(),
        other => format!("&{other};"),
    }
}

/// Normalize a whitespace-separated extension list (lower-case, no leading
/// dots, duplicates removed).
pub fn parse_extensions(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split_whitespace() {
        let ext = part.trim_start_matches('.').to_ascii_lowercase();
        if !ext.is_empty() && !out.contains(&ext) {
            out.push(ext);
        }
    }
    out
}

/// Interpret one `<Keywords name="…">text</Keywords>` entry.
fn apply_keyword_text(def: &mut UdlDef, name: &str, text: &str) {
    match name {
        "Comments" => parse_comments(def, text),
        "Operators" | "Numbers" | "Delimiters" => {}
        _ => {
            // Keywords1..8 (and any custom class) become highlight words.
            def.keywords.push((name.to_string(), text.to_string()));
        }
    }
}

/// Parse the `Comments` list: `00<line> 01<end> 02<block-start> 03<block-end>`.
fn parse_comments(def: &mut UdlDef, text: &str) {
    for entry in text.split_whitespace() {
        // The code is two ASCII characters; skip entries whose second byte is
        // not a character boundary (e.g. a stray multibyte token).
        if !entry.is_char_boundary(2) {
            continue;
        }
        let (code, marker) = entry.split_at(2);
        let marker = marker.trim();
        match code {
            "00" if !marker.is_empty() => {
                def.comment_line = Some(marker.to_string());
            }
            "02" if !marker.is_empty() => {
                def.comment_start = Some(marker.to_string());
            }
            "03" if !marker.is_empty() => {
                def.comment_end = Some(marker.to_string());
            }
            _ => {}
        }
    }
}

fn parse_style(e: &quick_xml::events::BytesStart<'_>) -> StyleDef {
    let mut style = StyleDef::empty("", 0);
    for attr in e.attributes().flatten() {
        let value = attr_string(&attr);
        match attr.key.as_ref() {
            b"name" => style.name = value,
            b"fgColor" => style.fg_color = parse_color(&value),
            b"bgColor" => style.bg_color = parse_color(&value),
            b"fontName" => {
                if !value.trim().is_empty() {
                    style.font_name = Some(value);
                }
            }
            b"fontStyle" => style.font_style = value.parse().unwrap_or(0),
            b"fontSize" => style.font_size = value.parse::<f32>().ok(),
            _ => {}
        }
    }
    style
}

fn parse_color(value: &str) -> Option<u32> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    u32::from_str_radix(value, 16).ok()
}

fn xml_attr(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> String {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .map(|a| attr_string(&a))
        .unwrap_or_default()
}

fn attr_string(attr: &quick_xml::events::attributes::Attribute<'_>) -> String {
    let raw = String::from_utf8_lossy(&attr.value);
    match quick_xml::escape::unescape(&raw) {
        Ok(value) => value.into_owned(),
        Err(_) => raw.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus>
    <UserLang name="Mini" ext="mini mn" udlVersion="2.1">
        <Settings>
            <Global caseIgnored="yes" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
            <Keywords name="Keywords1">alpha beta gamma</Keywords>
            <Keywords name="Keywords2">delta</Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" fgColor="000000" bgColor="FFFFFF" fontStyle="0" />
            <WordsStyle name="KEYWORDS1" fgColor="0000FF" bgColor="FFFFFF" fontStyle="1" />
            <WordsStyle name="LINE COMMENTS" fgColor="008000" bgColor="FFFFFF" fontStyle="0" />
        </Styles>
    </UserLang>
</NotepadPlus>"#;

    #[test]
    fn parses_user_language() {
        let defs = UdlDef::parse(SAMPLE);
        assert_eq!(defs.len(), 1);
        let udl = &defs[0];
        assert_eq!(udl.name, "Mini");
        assert_eq!(udl.extensions, vec!["mini", "mn"]);
        assert!(udl.case_ignored);
        assert_eq!(udl.comment_line.as_deref(), Some("//"));
        assert_eq!(udl.comment_start.as_deref(), Some("/*"));
        assert_eq!(udl.comment_end.as_deref(), Some("*/"));
        assert_eq!(udl.keyword_class("Keywords1"), Some("alpha beta gamma"));
        assert_eq!(udl.keyword_class("Keywords2"), Some("delta"));
        assert_eq!(udl.styles.len(), 3);
        let kw = udl.styles.iter().find(|s| s.name == "KEYWORDS1").unwrap();
        assert_eq!(kw.fg_color, Some(0x0000FF));
        assert!(kw.is_bold());
    }

    #[test]
    fn multibyte_comment_entry_does_not_panic() {
        // A malformed `Comments` entry whose second byte is not a character
        // boundary used to panic in `split_at(2)`.
        let xml = r#"<NotepadPlus>
    <UserLang name="T" ext="t">
        <KeywordLists>
            <Keywords name="Comments">日本 0érest</Keywords>
        </KeywordLists>
    </UserLang>
</NotepadPlus>"#;
        let defs = UdlDef::parse(xml);
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].comment_line, None);
    }

    #[test]
    fn matches_extension() {
        let defs = UdlDef::parse(SAMPLE);
        let udl = &defs[0];
        assert!(udl.matches_extension("mini"));
        assert!(udl.matches_extension(".MN"));
        assert!(!udl.matches_extension("txt"));
    }

    #[test]
    fn table_lookup_by_extension() {
        let table = UdlTable::from_defs(UdlDef::parse(SAMPLE));
        assert!(table.by_extension("mn").is_some());
        assert!(table.by_extension("rs").is_none());
    }

    #[test]
    fn xml_roundtrip_preserves_fields() {
        let defs = UdlDef::parse(SAMPLE);
        let udl = &defs[0];
        let xml = udl.to_xml();
        let reparsed = UdlDef::parse(&xml);
        assert_eq!(reparsed.len(), 1);
        let r = &reparsed[0];
        assert_eq!(r.name, "Mini");
        assert_eq!(r.extensions, vec!["mini", "mn"]);
        assert_eq!(r.comment_line.as_deref(), Some("//"));
        assert_eq!(r.comment_start.as_deref(), Some("/*"));
        assert_eq!(r.comment_end.as_deref(), Some("*/"));
        assert_eq!(r.keyword_class("Keywords1"), Some("alpha beta gamma"));
        assert_eq!(r.keyword_class("Keywords2"), Some("delta"));
        assert_eq!(r.styles, udl.styles);
        assert_eq!(r.styles.len(), 3);
    }

    #[test]
    fn defs_to_xml_keeps_multiple_definitions_valid() {
        let defs = UdlDef::parse(SAMPLE);
        let mut second = defs[0].clone();
        second.name = "Other".to_string();
        let xml = defs_to_xml(&[defs[0].clone(), second]);
        let reparsed = UdlDef::parse(&xml);
        let names: Vec<_> = reparsed.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Mini", "Other"]);
    }

    #[test]
    fn delete_udl_scans_udl_dir_and_main_file() {
        let dir = std::env::temp_dir().join(format!("npp-udl-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();

        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "Spaced Name".to_string();
        // File name deliberately does not equal the sanitized UDL name.
        std::fs::write(udl_dir.join("custom-file.xml"), a.to_xml()).unwrap();

        let mut b = UdlDef::parse(SAMPLE)[0].clone();
        b.name = "MainA".to_string();
        let mut c = UdlDef::parse(SAMPLE)[0].clone();
        c.name = "MainB".to_string();
        std::fs::write(dir.join("userDefineLang.xml"), defs_to_xml(&[b, c])).unwrap();

        assert_eq!(UdlTable::delete_udl_in_dir(&dir, "Spaced Name").unwrap(), 1);
        assert!(!udl_dir.join("custom-file.xml").exists());

        assert_eq!(UdlTable::delete_udl_in_dir(&dir, "MainA").unwrap(), 1);
        let remaining = UdlTable::load_from_dir(&dir);
        let names: Vec<_> = remaining.all().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["MainB"]);

        assert_eq!(UdlTable::delete_udl_in_dir(&dir, "Missing").unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_replaces_unsafe_characters() {
        assert_eq!(sanitize_file_name("My Lang!"), "My_Lang");
        assert_eq!(sanitize_file_name("a/b\\c"), "a_b_c");
        assert_eq!(sanitize_file_name("***"), "userlang");
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("npp-udl-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parse_extensions_normalizes_and_deduplicates() {
        assert_eq!(
            parse_extensions("  .MINI mn mini  .MN "),
            vec!["mini", "mn"]
        );
        assert!(parse_extensions("  . .. ").is_empty());
    }

    #[test]
    fn validate_requires_name_and_extension() {
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        assert!(def.validate().is_ok());
        def.name = "  ".to_string();
        assert!(matches!(def.validate(), Err(UdlError::MissingName)));
        def.name = "Mini".to_string();
        def.extensions.clear();
        assert!(matches!(
            def.validate(),
            Err(UdlError::MissingExtension(name)) if name == "Mini"
        ));
        def.extensions = vec![".".to_string()];
        assert!(matches!(def.validate(), Err(UdlError::MissingExtension(_))));
    }

    #[test]
    fn set_keyword_class_preserves_other_classes() {
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        def.set_keyword_class("Keywords1", "one two");
        assert_eq!(def.keyword_class("Keywords1"), Some("one two"));
        assert_eq!(def.keyword_class("Keywords2"), Some("delta"));
        def.set_keyword_class("Keywords2", "   ");
        assert_eq!(def.keyword_class("Keywords2"), None);
        def.set_keyword_class("Keywords3", "extra");
        assert_eq!(def.keyword_class("Keywords3"), Some("extra"));
        assert_eq!(def.keywords.len(), 2);
    }

    #[test]
    fn parse_strict_rejects_invalid_documents() {
        assert!(matches!(
            UdlDef::parse_strict("not xml"),
            Err(UdlError::InvalidXml(_))
        ));
        assert!(matches!(
            UdlDef::parse_strict("<Other><UserLang name=\"X\" ext=\"x\" /></Other>"),
            Err(UdlError::InvalidXml(_))
        ));
        assert!(matches!(
            UdlDef::parse_strict("<NotepadPlus><UserLang name=\"X\" ext=\"x\">"),
            Err(UdlError::InvalidXml(_))
        ));
        assert!(matches!(
            UdlDef::parse_strict("<NotepadPlus></NotepadPlus>"),
            Err(UdlError::NoLanguages)
        ));
        assert!(matches!(
            UdlDef::parse_strict(
                "<NotepadPlus><UserLang name=\"X\" ext=\"x\"></UserLang></NotepadPlus>"
            ),
            Ok(defs) if defs.len() == 1
        ));
    }

    #[test]
    fn create_udl_rejects_duplicate_names() {
        let dir = temp_dir("create");
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        def.name = "First".to_string();
        let path = UdlTable::create_udl_in_dir(&dir, &def).unwrap();
        assert_eq!(path, dir.join("udl").join("First.xml"));
        assert!(matches!(
            UdlTable::create_udl_in_dir(&dir, &def),
            Err(UdlError::DuplicateName(name)) if name == "First"
        ));
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_edits_in_place_and_preserves_fields() {
        let dir = temp_dir("update");
        let mut def = UdlDef::parse(SAMPLE)[0].clone();
        def.name = "Mini".to_string();
        let path = UdlTable::create_udl_in_dir(&dir, &def).unwrap();
        let mut edited = def.clone();
        edited.extensions = vec!["mini".to_string(), "mn".to_string(), "m2".to_string()];
        edited.comment_line = Some("#".to_string());
        edited.comment_start = Some("<#".to_string());
        edited.comment_end = Some("#>".to_string());
        edited.case_ignored = false;
        edited.set_keyword_class("Keywords1", "new words");
        let saved = UdlTable::update_udl_in_dir(&dir, "Mini", &edited).unwrap();
        assert_eq!(saved, path);
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        let got = &table.all()[0];
        assert_eq!(got.extensions, vec!["mini", "mn", "m2"]);
        assert_eq!(got.comment_line.as_deref(), Some("#"));
        assert_eq!(got.comment_start.as_deref(), Some("<#"));
        assert_eq!(got.comment_end.as_deref(), Some("#>"));
        assert!(!got.case_ignored);
        assert_eq!(got.keyword_class("Keywords1"), Some("new words"));
        assert_eq!(got.keyword_class("Keywords2"), Some("delta"));
        assert_eq!(got.styles, def.styles);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_rename_moves_file_and_rejects_collisions() {
        let dir = temp_dir("rename");
        let def = UdlDef::parse(SAMPLE)[0].clone();
        UdlTable::create_udl_in_dir(&dir, &def).unwrap();
        let old_path = dir.join("udl").join("Mini.xml");
        assert!(old_path.exists());

        let mut renamed = def.clone();
        renamed.name = "Renamed Lang".to_string();
        let new_path = UdlTable::update_udl_in_dir(&dir, "Mini", &renamed).unwrap();
        assert_eq!(new_path, dir.join("udl").join("Renamed_Lang.xml"));
        assert!(!old_path.exists());
        let table = UdlTable::load_from_dir(&dir);
        let names: Vec<_> = table.all().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Renamed Lang"]);
        assert!(table.by_extension("mn").is_some());

        // Colliding with an existing name must fail without changing files.
        let mut other = def.clone();
        other.name = "Other".to_string();
        UdlTable::create_udl_in_dir(&dir, &other).unwrap();
        let mut conflict = renamed.clone();
        conflict.name = "Other".to_string();
        assert!(matches!(
            UdlTable::update_udl_in_dir(&dir, "Renamed Lang", &conflict),
            Err(UdlError::DuplicateName(name)) if name == "Other"
        ));
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 2);
        assert_eq!(
            table
                .all()
                .iter()
                .find(|d| d.name == "Renamed Lang")
                .unwrap()
                .extensions,
            vec!["mini", "mn"]
        );
        assert!(matches!(
            UdlTable::update_udl_in_dir(&dir, "Missing", &def),
            Err(UdlError::NotFound(name)) if name == "Missing"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_from_main_file_stays_in_main() {
        let dir = temp_dir("main-update");
        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "MainA".to_string();
        let mut b = UdlDef::parse(SAMPLE)[0].clone();
        b.name = "MainB".to_string();
        let main_path = dir.join("userDefineLang.xml");
        std::fs::write(&main_path, defs_to_xml(&[a.clone(), b.clone()])).unwrap();
        let mut edited = a.clone();
        edited.name = "MainRenamed".to_string();
        edited.extensions = vec!["mren".to_string()];
        let saved = UdlTable::update_udl_in_dir(&dir, "MainA", &edited).unwrap();
        assert_eq!(saved, main_path);
        assert!(!dir.join("udl").exists());
        let table = UdlTable::load_from_dir(&dir);
        let names: Vec<_> = table.all().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["MainRenamed", "MainB"]);
        assert!(table.by_extension("mren").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_drops_duplicate_definitions_from_other_sources() {
        let dir = temp_dir("dedupe");
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();
        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "Dup".to_string();
        std::fs::write(dir.join("userDefineLang.xml"), a.to_xml()).unwrap();
        std::fs::write(udl_dir.join("dup-copy.xml"), a.to_xml()).unwrap();
        let mut edited = a.clone();
        edited.extensions = vec!["edited".to_string()];
        UdlTable::update_udl_in_dir(&dir, "Dup", &edited).unwrap();
        assert!(!udl_dir.join("dup-copy.xml").exists());
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        assert_eq!(table.all()[0].extensions, vec!["edited"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_udl_rename_avoids_clobbering_unrelated_file() {
        let dir = temp_dir("rename-clash");
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();
        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "A".to_string();
        UdlTable::create_udl_in_dir(&dir, &a).unwrap();
        let mut other = a.clone();
        other.name = "Other".to_string();
        // A file whose sanitized name matches the future target but holds a
        // different definition must not be overwritten.
        std::fs::write(udl_dir.join("B.xml"), other.to_xml()).unwrap();
        let mut renamed = a.clone();
        renamed.name = "B".to_string();
        let target = UdlTable::update_udl_in_dir(&dir, "A", &renamed).unwrap();
        assert_eq!(target, udl_dir.join("B-2.xml"));
        assert_eq!(
            UdlDef::parse(&std::fs::read_to_string(udl_dir.join("B.xml")).unwrap())[0].name,
            "Other"
        );
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_export_roundtrip_applies_to_tabs_and_rejects_invalid() {
        let dir = temp_dir("import");
        let src_dir = temp_dir("import-src");
        let mut a = UdlDef::parse(SAMPLE)[0].clone();
        a.name = "Imported".to_string();
        let mut b = UdlDef::parse(SAMPLE)[0].clone();
        b.name = "Second".to_string();
        b.extensions = vec!["snd".to_string()];
        let src = src_dir.join("bundle.xml");
        std::fs::write(&src, defs_to_xml(&[a.clone(), b.clone()])).unwrap();

        let imported = UdlTable::import_udl_file_in_dir(&dir, &src).unwrap();
        assert_eq!(imported.len(), 2);
        assert_eq!(imported[0].name, "Imported");
        assert_eq!(imported[0].path, dir.join("udl").join("Imported.xml"));
        assert_eq!(imported[1].path, dir.join("udl").join("Second.xml"));

        let table = UdlTable::load_from_dir(&dir);
        assert!(table.by_extension("mn").is_some());
        assert_eq!(
            table.by_extension("snd").map(|d| d.name.as_str()),
            Some("Second")
        );

        // Export -> remove imported files -> re-import round-trips.
        let export_path = src_dir.join("exported.xml");
        UdlTable::export_udl(&a, &export_path).unwrap();
        assert_eq!(
            UdlTable::export_file_name("Imported Lang"),
            "Imported_Lang.xml"
        );
        let reparsed =
            UdlDef::parse_strict(&std::fs::read_to_string(&export_path).unwrap()).unwrap();
        assert_eq!(reparsed, vec![a.clone()]);
        let _ = std::fs::remove_dir_all(dir.join("udl"));
        let reimported = UdlTable::import_udl_file_in_dir(&dir, &export_path).unwrap();
        assert_eq!(reimported.len(), 1);
        assert_eq!(reimported[0].name, "Imported");
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        assert_eq!(table.all()[0].name, "Imported");

        // Name collision with an installed UDL is rejected.
        let err = UdlTable::import_udl_file_in_dir(&dir, &export_path).unwrap_err();
        assert!(matches!(err, UdlError::DuplicateName(name) if name == "Imported"));
        // An import with one colliding definition writes nothing.
        let mut c = a.clone();
        c.name = "Third".to_string();
        let mut dup = a.clone();
        dup.name = "Imported".to_string();
        let mixed = src_dir.join("mixed.xml");
        std::fs::write(&mixed, defs_to_xml(&[c.clone(), dup])).unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &mixed),
            Err(UdlError::DuplicateName(_))
        ));
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);

        // Invalid XML and missing extensions are rejected without writing.
        let bad = src_dir.join("bad.xml");
        std::fs::write(&bad, "<NotepadPlus><UserLang").unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &bad),
            Err(UdlError::InvalidXml(_))
        ));
        let wrong_root = src_dir.join("wrong.xml");
        std::fs::write(
            &wrong_root,
            "<Other><UserLang name=\"X\" ext=\"x\" /></Other>",
        )
        .unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &wrong_root),
            Err(UdlError::InvalidXml(_))
        ));
        let no_ext = src_dir.join("no_ext.xml");
        std::fs::write(
            &no_ext,
            "<NotepadPlus><UserLang name=\"NoExt\" ext=\"\" /></NotepadPlus>",
        )
        .unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &no_ext),
            Err(UdlError::MissingExtension(name)) if name == "NoExt"
        ));
        let no_name = src_dir.join("no_name.xml");
        std::fs::write(
            &no_name,
            "<NotepadPlus><UserLang name=\"\" ext=\"x\" /></NotepadPlus>",
        )
        .unwrap();
        assert!(matches!(
            UdlTable::import_udl_file_in_dir(&dir, &no_name),
            Err(UdlError::MissingName)
        ));
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.all().len(), 1);
        assert!(!dir.join("udl").join("Third.xml").exists());
        assert!(!dir.join("udl").join("NoExt.xml").exists());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn import_sanitizes_traversal_names_and_export_rejects_invalid() {
        let dir = temp_dir("traversal");
        let src_dir = temp_dir("traversal-src");
        let src = src_dir.join("evil.xml");
        std::fs::write(
            &src,
            "<NotepadPlus><UserLang name=\"../../evil\" ext=\"ev\" /></NotepadPlus>",
        )
        .unwrap();
        let imported = UdlTable::import_udl_file_in_dir(&dir, &src).unwrap();
        assert_eq!(imported[0].path.parent(), Some(dir.join("udl").as_path()));
        assert_eq!(
            imported[0].path.file_name().and_then(|n| n.to_str()),
            Some(".._.._evil.xml")
        );
        assert!(!dir.parent().unwrap().join("evil.xml").exists());
        let mut invalid = UdlDef::parse(SAMPLE)[0].clone();
        invalid.extensions.clear();
        let dest = src_dir.join("bad-export.xml");
        assert!(matches!(
            UdlTable::export_udl(&invalid, &dest),
            Err(UdlError::MissingExtension(_))
        ));
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn load_prefers_main_file_over_udl_dir() {
        let dir = temp_dir("priority");
        let udl_dir = dir.join("udl");
        std::fs::create_dir_all(&udl_dir).unwrap();
        let mut main = UdlDef::parse(SAMPLE)[0].clone();
        main.name = "MainVersion".to_string();
        main.extensions = vec!["pri".to_string()];
        let mut file = UdlDef::parse(SAMPLE)[0].clone();
        file.name = "FileVersion".to_string();
        file.extensions = vec!["pri".to_string()];
        std::fs::write(dir.join("userDefineLang.xml"), main.to_xml()).unwrap();
        std::fs::write(udl_dir.join("z.xml"), file.to_xml()).unwrap();
        let table = UdlTable::load_from_dir(&dir);
        assert_eq!(table.by_extension("pri").unwrap().name, "MainVersion");
        assert_eq!(table.all().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
