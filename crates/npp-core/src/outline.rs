//! Function / definition outline extracted from a document.
//!
//! This is a lightweight stand-in for Notepad++'s Function List
//! (`functionList/functionParser.cpp` and the `functionList.xml` rules). It
//! uses per-language heuristics rather than a full parser: enough to build a
//! navigable list of functions, classes and Markdown headings.

use regex::Regex;
use std::sync::OnceLock;

use crate::language::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineKind {
    Function,
    Class,
    Heading,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub name: String,
    /// 0-based line index.
    pub line: usize,
    pub kind: OutlineKind,
}

/// Which outline rule set a language uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutlineKindSet {
    CLike,
    Python,
    Hash,
    Markdown,
}

fn kind_set(language: Language) -> Option<OutlineKindSet> {
    match language.name() {
        "c" | "cpp" | "cs" | "java" | "javascript" | "javascript.js" | "typescript" | "rust"
        | "go" | "php" | "swift" | "d" | "css" | "json" => Some(OutlineKindSet::CLike),
        "python" => Some(OutlineKindSet::Python),
        "bash" | "makefile" | "cmake" => Some(OutlineKindSet::Hash),
        "markdown" => Some(OutlineKindSet::Markdown),
        _ => match language.lexer() {
            "cpp" => Some(OutlineKindSet::CLike),
            "python" => Some(OutlineKindSet::Python),
            "bash" | "makefile" => Some(OutlineKindSet::Hash),
            _ => None,
        },
    }
}

/// Extract an outline from `text` for `language`.
pub fn outline(text: &str, language: Language) -> Vec<OutlineEntry> {
    let Some(kind) = kind_set(language) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for (i, line) in text.lines().enumerate() {
        match kind {
            OutlineKindSet::CLike => {
                if let Some(name) = c_function_name(line) {
                    entries.push(OutlineEntry {
                        name,
                        line: i,
                        kind: OutlineKind::Function,
                    });
                } else if let Some(name) = c_class_name(line) {
                    entries.push(OutlineEntry {
                        name,
                        line: i,
                        kind: OutlineKind::Class,
                    });
                }
            }
            OutlineKindSet::Python => {
                if let Some(name) = py_def_name(line) {
                    entries.push(OutlineEntry {
                        name,
                        line: i,
                        kind: OutlineKind::Function,
                    });
                } else if let Some(name) = py_class_name(line) {
                    entries.push(OutlineEntry {
                        name,
                        line: i,
                        kind: OutlineKind::Class,
                    });
                }
            }
            OutlineKindSet::Hash => {
                if let Some(name) = hash_function_name(line) {
                    entries.push(OutlineEntry {
                        name,
                        line: i,
                        kind: OutlineKind::Function,
                    });
                }
            }
            OutlineKindSet::Markdown => {
                if let Some(name) = markdown_heading(line) {
                    entries.push(OutlineEntry {
                        name,
                        line: i,
                        kind: OutlineKind::Heading,
                    });
                }
            }
        }
    }
    entries
}

fn c_function_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*(?:[\w:<>,*&~\[\]]+\s+)+([A-Za-z_]\w*)\s*\([^;{}]*\)\s*(?:const\s*)?\{")
            .unwrap()
    })
}

fn c_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*(?:class|struct|enum(?:\s+class)?|interface|trait)\s+([A-Za-z_]\w*)")
            .unwrap()
    })
}

fn c_function_name(line: &str) -> Option<String> {
    if line.trim_start().starts_with("//") {
        return None;
    }
    c_function_re()
        .captures(line)
        .map(|c| c[1].to_string())
        .filter(|name| !is_c_keyword(name))
}

fn c_class_name(line: &str) -> Option<String> {
    if line.trim_start().starts_with("//") {
        return None;
    }
    c_class_re().captures(line).map(|c| c[1].to_string())
}

fn py_def_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*(?:async\s+)?def\s+([A-Za-z_]\w*)\s*\(").unwrap())
}

fn py_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*class\s+([A-Za-z_]\w*)").unwrap())
}

fn py_def_name(line: &str) -> Option<String> {
    py_def_re().captures(line).map(|c| c[1].to_string())
}

fn py_class_name(line: &str) -> Option<String> {
    py_class_re().captures(line).map(|c| c[1].to_string())
}

fn hash_function_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*(?:function\s+)?([A-Za-z_][\w.-]*)\s*\(\s*\)\s*\{").unwrap())
}

fn hash_function_name(line: &str) -> Option<String> {
    if line.trim_start().starts_with('#') {
        return None;
    }
    hash_function_re().captures(line).map(|c| c[1].to_string())
}

fn markdown_heading(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = trimmed[hashes..].trim();
    if rest.is_empty() {
        None
    } else {
        Some(rest.to_string())
    }
}

fn is_c_keyword(name: &str) -> bool {
    matches!(
        name,
        "if" | "for" | "while" | "switch" | "catch" | "return" | "sizeof" | "do" | "else"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpp_functions_and_classes() {
        let text = "class Box {\npublic:\n    int get() const { return v; }\n};\nvoid free_fn(int a) {\n}\n";
        let entries = outline(text, Language::from_name("cpp"));
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"Box"));
        assert!(names.contains(&"get"));
        assert!(names.contains(&"free_fn"));
        assert_eq!(entries.iter().find(|e| e.name == "Box").unwrap().line, 0);
    }

    #[test]
    fn python_defs_and_classes() {
        let text = "class A:\n    def method(self):\n        pass\n\ndef top(x):\n    return x\n";
        let entries = outline(text, Language::from_name("python"));
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"A"));
        assert!(names.contains(&"method"));
        assert!(names.contains(&"top"));
    }

    #[test]
    fn plain_text_has_no_outline() {
        assert!(outline("hello\nworld\n", Language::plain()).is_empty());
    }

    #[test]
    fn markdown_heading_rule() {
        // The rule itself (used when a `markdown` language is present).
        assert_eq!(markdown_heading("# Title").as_deref(), Some("Title"));
        assert_eq!(markdown_heading("###### Deep").as_deref(), Some("Deep"));
        assert_eq!(markdown_heading("####### Too deep"), None);
        assert_eq!(markdown_heading("no heading"), None);
    }
}
