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
    Lua,
    Ruby,
    Perl,
    Sql,
    Pascal,
    Tex,
    Tcl,
    Vb,
    Batch,
    Ini,
    Rust,
    Go,
    JavaScript,
}

fn kind_set(language: Language) -> Option<OutlineKindSet> {
    match language.name() {
        "c" | "cpp" | "cs" | "java" | "css" | "json" | "php" | "swift" | "d" | "kotlin"
        | "scala" | "groovy" | "objective-c" | "objc" => Some(OutlineKindSet::CLike),
        "javascript" | "javascript.js" | "typescript" | "typescript.ts" | "jscript" => {
            Some(OutlineKindSet::JavaScript)
        }
        "python" | "python.py" => Some(OutlineKindSet::Python),
        "bash" | "makefile" | "cmake" | "shell" | "sh" => Some(OutlineKindSet::Hash),
        "markdown" | "markdown.md" => Some(OutlineKindSet::Markdown),
        "lua" => Some(OutlineKindSet::Lua),
        "ruby" | "ruby.rb" => Some(OutlineKindSet::Ruby),
        "perl" | "perl.pl" => Some(OutlineKindSet::Perl),
        "sql" => Some(OutlineKindSet::Sql),
        "pascal" => Some(OutlineKindSet::Pascal),
        "tex" | "latex" => Some(OutlineKindSet::Tex),
        "tcl" => Some(OutlineKindSet::Tcl),
        "vb" | "vbscript" | "visualbasic" => Some(OutlineKindSet::Vb),
        "batch" | "batchfile" => Some(OutlineKindSet::Batch),
        "ini" | "properties" | "propertiesfile" => Some(OutlineKindSet::Ini),
        "rust" | "rust.rs" => Some(OutlineKindSet::Rust),
        "go" | "go.go" => Some(OutlineKindSet::Go),
        _ => match language.lexer() {
            "cpp" => Some(OutlineKindSet::CLike),
            "javascript" => Some(OutlineKindSet::JavaScript),
            "python" => Some(OutlineKindSet::Python),
            "bash" | "makefile" => Some(OutlineKindSet::Hash),
            "lua" => Some(OutlineKindSet::Lua),
            "ruby" => Some(OutlineKindSet::Ruby),
            "perl" => Some(OutlineKindSet::Perl),
            "sql" => Some(OutlineKindSet::Sql),
            "pascal" => Some(OutlineKindSet::Pascal),
            "tex" => Some(OutlineKindSet::Tex),
            "tcl" => Some(OutlineKindSet::Tcl),
            "vb" => Some(OutlineKindSet::Vb),
            "batch" => Some(OutlineKindSet::Batch),
            "ini" => Some(OutlineKindSet::Ini),
            "rust" => Some(OutlineKindSet::Rust),
            "go" => Some(OutlineKindSet::Go),
            _ => None,
        },
    }
}

/// Push `(name, kind)` for one line according to the rule set.
fn push_entry(
    entries: &mut Vec<OutlineEntry>,
    name: Option<String>,
    kind: OutlineKind,
    line: usize,
) -> bool {
    if let Some(name) = name {
        entries.push(OutlineEntry { name, line, kind });
        true
    } else {
        false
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
                if !push_entry(
                    &mut entries,
                    c_function_name(line),
                    OutlineKind::Function,
                    i,
                ) {
                    push_entry(&mut entries, c_class_name(line), OutlineKind::Class, i);
                }
            }
            OutlineKindSet::JavaScript => {
                if !push_entry(
                    &mut entries,
                    c_function_name(line),
                    OutlineKind::Function,
                    i,
                ) && !push_entry(&mut entries, c_class_name(line), OutlineKind::Class, i)
                {
                    push_entry(&mut entries, js_arrow_name(line), OutlineKind::Function, i);
                }
            }
            OutlineKindSet::Python => {
                if !push_entry(&mut entries, py_def_name(line), OutlineKind::Function, i) {
                    push_entry(&mut entries, py_class_name(line), OutlineKind::Class, i);
                }
            }
            OutlineKindSet::Hash => {
                push_entry(
                    &mut entries,
                    hash_function_name(line),
                    OutlineKind::Function,
                    i,
                );
            }
            OutlineKindSet::Markdown => {
                push_entry(
                    &mut entries,
                    markdown_heading(line),
                    OutlineKind::Heading,
                    i,
                );
            }
            OutlineKindSet::Lua => {
                push_entry(
                    &mut entries,
                    lua_function_name(line),
                    OutlineKind::Function,
                    i,
                );
            }
            OutlineKindSet::Ruby => {
                if !push_entry(&mut entries, ruby_def_name(line), OutlineKind::Function, i) {
                    push_entry(&mut entries, ruby_class_name(line), OutlineKind::Class, i);
                }
            }
            OutlineKindSet::Perl => {
                push_entry(&mut entries, perl_sub_name(line), OutlineKind::Function, i);
            }
            OutlineKindSet::Sql => {
                push_entry(&mut entries, sql_object_name(line), OutlineKind::Class, i);
            }
            OutlineKindSet::Pascal => {
                if !push_entry(
                    &mut entries,
                    pascal_routine_name(line),
                    OutlineKind::Function,
                    i,
                ) {
                    push_entry(&mut entries, pascal_type_name(line), OutlineKind::Class, i);
                }
            }
            OutlineKindSet::Tex => {
                push_entry(
                    &mut entries,
                    tex_section_name(line),
                    OutlineKind::Heading,
                    i,
                );
            }
            OutlineKindSet::Tcl => {
                push_entry(&mut entries, tcl_proc_name(line), OutlineKind::Function, i);
            }
            OutlineKindSet::Vb => {
                push_entry(
                    &mut entries,
                    vb_routine_name(line),
                    OutlineKind::Function,
                    i,
                );
            }
            OutlineKindSet::Batch => {
                push_entry(
                    &mut entries,
                    batch_label_name(line),
                    OutlineKind::Heading,
                    i,
                );
            }
            OutlineKindSet::Ini => {
                push_entry(
                    &mut entries,
                    ini_section_name(line),
                    OutlineKind::Heading,
                    i,
                );
            }
            OutlineKindSet::Rust => {
                if !push_entry(
                    &mut entries,
                    c_function_name(line),
                    OutlineKind::Function,
                    i,
                ) && !push_entry(&mut entries, c_class_name(line), OutlineKind::Class, i)
                {
                    push_entry(&mut entries, rust_impl_name(line), OutlineKind::Class, i);
                }
            }
            OutlineKindSet::Go => {
                if !push_entry(&mut entries, go_func_name(line), OutlineKind::Function, i) {
                    push_entry(&mut entries, go_type_name(line), OutlineKind::Class, i);
                }
            }
        }
    }
    entries
}

fn c_function_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Match K&R style (`int foo() {`) and Allman style (`int foo()`
        // followed later by `{`).  The trailing `(?:\s*\{)?` makes the brace
        // optional so the regex also matches when `{` is on the next line.
        // The line must end at the signature (Allman), a `{`, or a comment;
        // trailing `;`/`:` are call or expression statements, not definitions.
        Regex::new(
            r"^\s*(?:[\w:<>,*&~\[\]]+\s+)+([A-Za-z_]\w*)\s*(?:<[^>]*>)?\s*\([^;{}]*\)\s*(?:const\s*)?(?:\{|$|//|/\*)",
        )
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
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") {
        return None;
    }
    // Statements such as `return foo(x)` or `throw foo(x)` look like a
    // return-type + name pair; the leading token must not be a statement
    // keyword.
    if let Some(first) = trimmed
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        && is_statement_keyword(first)
    {
        return None;
    }
    c_function_re()
        .captures(line)
        .map(|c| c[1].to_string())
        .filter(|name| !is_c_keyword(name))
}

fn is_statement_keyword(token: &str) -> bool {
    matches!(
        token,
        "return"
            | "throw"
            | "new"
            | "delete"
            | "else"
            | "case"
            | "goto"
            | "await"
            | "yield"
            | "typeof"
            | "sizeof"
            | "typedef"
            | "using"
    )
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

fn js_arrow_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"^\s*(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*(?:async\s*)?(?:\([^)]*\)|[A-Za-z_$][\w$]*)\s*=>",
        )
        .unwrap()
    });
    re.captures(line).map(|c| c[1].to_string())
}

fn lua_function_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^\s*(?:local\s+)?function\s+([A-Za-z_][\w.:]*)\s*\(").unwrap()
    });
    re.captures(line).map(|c| c[1].to_string())
}

fn ruby_def_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\s*def\s+([A-Za-z_]\w*[!?=]?)").unwrap());
    re.captures(line).map(|c| c[1].to_string())
}

fn ruby_class_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\s*(?:class|module)\s+([A-Za-z_]\w*)").unwrap());
    re.captures(line).map(|c| c[1].to_string())
}

fn perl_sub_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\s*sub\s+([A-Za-z_]\w*)").unwrap());
    re.captures(line).map(|c| c[1].to_string())
}

fn sql_object_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r#"(?i)^\s*create\s+(?:or\s+replace\s+)?(?:function|procedure|table|view|trigger|index)\s+(?:if\s+not\s+exists\s+)?[`"\[]?([\w.]+)"#,
        )
        .unwrap()
    });
    re.captures(line).map(|c| c[1].to_string())
}

fn pascal_routine_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*(?:function|procedure|constructor|destructor)\s+([A-Za-z_]\w*)")
            .unwrap()
    });
    re.captures(line).map(|c| c[1].to_string())
}

fn pascal_type_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)^\s*(?:type|class)\s+([A-Za-z_]\w*)").unwrap());
    re.captures(line).map(|c| c[1].to_string())
}

fn tex_section_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^\s*\\(?:part|chapter|section|subsection|subsubsection)\*?\{([^}]*)\}")
            .unwrap()
    });
    re.captures(line).map(|c| c[1].trim().to_string())
}

fn tcl_proc_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\s*proc\s+([A-Za-z_][\w:]*)").unwrap());
    re.captures(line).map(|c| c[1].to_string())
}

fn vb_routine_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"(?i)^\s*(?:public\s+|private\s+|protected\s+|friend\s+|shared\s+)*(?:sub|function)\s+([A-Za-z_]\w*)",
        )
        .unwrap()
    });
    re.captures(line).map(|c| c[1].to_string())
}

fn batch_label_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\s*:([A-Za-z_][\w-]*)").unwrap());
    re.captures(line).map(|c| c[1].to_string())
}

fn ini_section_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\s*\[([^\]]+)\]").unwrap());
    re.captures(line).map(|c| c[1].trim().to_string())
}

fn rust_impl_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^\s*impl(?:<[^>]*>)?\s+(?:[\w:<>,*&\[\]\s]+?\s+for\s+)?([A-Za-z_]\w*)")
            .unwrap()
    });
    re.captures(line).map(|c| c[1].to_string())
}

fn go_func_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r"^\s*func\s+(?:\([^)]*\)\s*)?([A-Za-z_]\w*)\s*\(").unwrap());
    re.captures(line).map(|c| c[1].to_string())
}

fn go_type_name(line: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE
        .get_or_init(|| Regex::new(r"^\s*type\s+([A-Za-z_]\w*)\s+(?:struct|interface)\b").unwrap());
    re.captures(line).map(|c| c[1].to_string())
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
    fn extra_language_rules() {
        let lua = outline(
            "local function f()\nend\nfunction M.g()\nend\n",
            Language::from_name("lua"),
        );
        assert!(lua.iter().any(|e| e.name == "f"), "lua: {lua:?}");
        assert!(lua.iter().any(|e| e.name == "M.g"), "lua: {lua:?}");

        let ruby = outline(
            "module M\n  def run\n  end\nend\nclass C\nend\n",
            Language::from_name("ruby"),
        );
        assert!(ruby.iter().any(|e| e.name == "M"), "ruby: {ruby:?}");
        assert!(ruby.iter().any(|e| e.name == "run"), "ruby: {ruby:?}");
        assert!(ruby.iter().any(|e| e.name == "C"), "ruby: {ruby:?}");

        let sql = outline("CREATE TABLE users (\n);\n", Language::from_name("sql"));
        assert!(sql.iter().any(|e| e.name == "users"), "sql: {sql:?}");

        let go = outline(
            "func main() {\n}\nfunc (s *S) Run() {\n}\ntype Point struct {\n}\n",
            Language::from_name("go"),
        );
        assert!(go.iter().any(|e| e.name == "main"), "go: {go:?}");
        assert!(go.iter().any(|e| e.name == "Run"), "go: {go:?}");
        assert!(go.iter().any(|e| e.name == "Point"), "go: {go:?}");

        let rust = outline(
            "impl Foo {\n}\nfn bar() {\n}\n",
            Language::from_name("rust"),
        );
        assert!(rust.iter().any(|e| e.name == "Foo"), "rust: {rust:?}");
        assert!(rust.iter().any(|e| e.name == "bar"), "rust: {rust:?}");
    }

    #[test]
    fn c_call_and_statement_lines_are_not_functions() {
        let text = "void real(int a) {\n}\nint allman(void)\n{\n}\nreturn helper(1);\nelse helper(2);\nif (x) {\n}\nint decl = helper(3);\n";
        let entries = outline(text, Language::from_name("cpp"));
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["real", "allman"], "entries: {entries:?}");
    }

    #[test]
    fn js_hash_perl_and_other_language_rules() {
        let js = outline(
            "export const add = (a, b) => a + b;\nfunction named(x) {\n}\n",
            Language::from_name("javascript"),
        );
        let js_names: Vec<_> = js.iter().map(|e| e.name.as_str()).collect();
        assert!(js_names.contains(&"add"), "js: {js:?}");
        assert!(js_names.contains(&"named"), "js: {js:?}");

        let sh = outline(
            "#!/bin/sh\nfunction greet() {\n}\nsetup() {\n}\n",
            Language::from_name("bash"),
        );
        let sh_names: Vec<_> = sh.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(sh_names, vec!["greet", "setup"], "sh: {sh:?}");

        let perl = outline("sub run {\n}\n", Language::from_name("perl"));
        assert_eq!(perl[0].name, "run");

        let pas = outline(
            "procedure Go(x: Integer);\nfunction Get: Integer;\n",
            Language::from_name("pascal"),
        );
        let pas_names: Vec<_> = pas.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(pas_names, vec!["Go", "Get"], "pascal: {pas:?}");

        let tex = outline(
            "\\section{Intro}\n\\subsection{Sub}\n",
            Language::from_name("tex"),
        );
        let tex_names: Vec<_> = tex.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(tex_names, vec!["Intro", "Sub"], "tex: {tex:?}");

        let tcl = outline("proc p {} {\n}\n", Language::from_name("tcl"));
        assert_eq!(tcl[0].name, "p");

        let vb = outline("Public Sub Main()\nEnd Sub\n", Language::from_name("vb"));
        assert_eq!(vb[0].name, "Main");

        let bat = outline(":label\n", Language::from_name("batch"));
        assert_eq!(bat[0].name, "label");

        let ini = outline("[section]\nkey=value\n", Language::from_name("ini"));
        assert_eq!(ini[0].name, "section");

        let md = outline("# Title\n## Sub\n", Language::from_name("markdown"));
        let md_names: Vec<_> = md.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(md_names, vec!["Title", "Sub"]);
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
