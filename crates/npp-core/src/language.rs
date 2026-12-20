//! Language detection from file extension.
//!
//! A small subset of `PowerEditor/src/langs.model.xml`. The full table
//! (name, extension list, lexer) is planned to be parsed from the upstream XML.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Language {
    pub name: &'static str,
}

impl Language {
    pub const PLAIN: Language = Language {
        name: "Normal text file",
    };
}

/// Detect a language from the file extension. Unknown or missing extensions
/// map to [`Language::PLAIN`].
pub fn detect_language(path: Option<&Path>) -> Language {
    let Some(ext) = path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
    else {
        return Language::PLAIN;
    };
    let name = match ext.as_str() {
        "rs" => "Rust",
        "c" | "h" => "C source file",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => "C++ source file",
        "py" => "Python",
        "js" | "mjs" | "cjs" => "JavaScript",
        "ts" | "tsx" => "TypeScript",
        "json" => "JSON",
        "toml" => "TOML",
        "md" | "markdown" => "Markdown",
        "html" | "htm" => "Hyper Text Markup Language file",
        "css" => "Cascading Style Sheets",
        "xml" => "XML",
        "sh" | "bash" => "Shell",
        "yaml" | "yml" => "YAML",
        "java" => "Java",
        "go" => "Go",
        "txt" => "Normal text file",
        _ => return Language::PLAIN,
    };
    Language { name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_rust() {
        let lang = detect_language(Some(Path::new("src/main.rs")));
        assert_eq!(lang.name, "Rust");
    }

    #[test]
    fn unknown_extension_is_plain() {
        assert_eq!(
            detect_language(Some(Path::new("file.unknownext"))),
            Language::PLAIN
        );
        assert_eq!(detect_language(None), Language::PLAIN);
    }
}
