//! Language-specific lexer kind assignments and feature overrides.
//!
//! Maps each language name to a [`LexerKind`] and optional feature flags,
//! refining the generic heuristic from `mod.rs`.

use crate::lexer::LexerKind;

/// Languages that use `#`-style line comments but should be treated as CLike
/// for numeric/string tokenization (they share the CLike tokenizer
/// behaviour).
const CL_LIKE_OVERRIDES: &[&str] = &["ada", "haskell", "mssql"];

/// Languages that have no comment syntax but should still get basic
/// highlighting (strings, numbers, identifiers).
const NO_COMMENT_BUT_HIGHLIGHT: &[&str] = &["nfo"];

/// Languages whose `lexer_kind` overrides the heuristic.
const KIND_OVERRIDES: &[(&str, LexerKind)] = &[
    ("python", LexerKind::Python),
    ("cython", LexerKind::Python),
    ("css", LexerKind::Css),
    ("php", LexerKind::Markup),
    ("markdown", LexerKind::Markdown),
    ("yaml", LexerKind::Yaml),
    ("json", LexerKind::Json),
    ("json5", LexerKind::Json),
    ("toml", LexerKind::Toml),
    ("props", LexerKind::Props),
    ("ini", LexerKind::Props),
    ("makefile", LexerKind::Make),
    ("batch", LexerKind::Batch),
    ("cmake", LexerKind::Cmake),
    ("powershell", LexerKind::PowerShell),
    ("diff", LexerKind::Diff),
    ("vb", LexerKind::Vb),
    ("latex", LexerKind::Latex),
    ("matlab", LexerKind::Matlab),
    ("fortran", LexerKind::Fortran),
    ("fortran77", LexerKind::Fortran),
    ("lua", LexerKind::Lua),
    ("erlang", LexerKind::Erlang),
    ("vhdl", LexerKind::Vhdl),
    ("tcl", LexerKind::Tcl),
    ("verilog", LexerKind::Verilog),
    ("sql", LexerKind::Sql),
];

/// Get the explicit [`LexerKind`] for `language`, if one is defined
/// (bypassing the heuristic).
pub fn explicit_kind(name: &str) -> Option<LexerKind> {
    for &(n, k) in KIND_OVERRIDES {
        if n == name {
            return Some(k);
        }
    }
    None
}

/// Whether a language name should be treated as CLike despite having
/// non-`//` line comments.
pub fn is_cl_like_override(name: &str) -> bool {
    CL_LIKE_OVERRIDES.contains(&name)
}

/// Whether a comment-less language name should still get basic CLike
/// highlighting.
pub fn is_no_comment_but_highlight(name: &str) -> bool {
    NO_COMMENT_BUT_HIGHLIGHT.contains(&name)
}

/// Get comment syntax for a language where `langs.model.xml` has empty
/// comment attributes but we know the actual syntax.
pub fn known_comments(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    // Some languages have comment attributes empty in the model but
    // we can provide them here.
    match name {
        "diff" => Some(("", "", "")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cl_like_overrides_include_major_languages() {
        for name in ["ada", "haskell"] {
            assert!(is_cl_like_override(name), "{name} should be CLike override");
        }
        assert!(!is_cl_like_override("lua"));
        assert!(!is_cl_like_override("sql"));
    }

    #[test]
    fn no_comment_languages_get_highlighting() {
        assert!(is_no_comment_but_highlight("nfo"));
        assert!(!is_no_comment_but_highlight("diff"));
    }

    #[test]
    fn explicit_kind_checks() {
        assert_eq!(explicit_kind("python"), Some(LexerKind::Python));
        assert_eq!(explicit_kind("markdown"), Some(LexerKind::Markdown));
        assert_eq!(explicit_kind("php"), Some(LexerKind::Markup));
        assert_eq!(explicit_kind("yaml"), Some(LexerKind::Yaml));
        assert_eq!(explicit_kind("json"), Some(LexerKind::Json));
        assert_eq!(explicit_kind("json5"), Some(LexerKind::Json));
        assert_eq!(explicit_kind("toml"), Some(LexerKind::Toml));
        assert_eq!(explicit_kind("props"), Some(LexerKind::Props));
        assert_eq!(explicit_kind("ini"), Some(LexerKind::Props));
        assert_eq!(explicit_kind("makefile"), Some(LexerKind::Make));
        assert_eq!(explicit_kind("batch"), Some(LexerKind::Batch));
        assert_eq!(explicit_kind("cmake"), Some(LexerKind::Cmake));
        assert_eq!(explicit_kind("powershell"), Some(LexerKind::PowerShell));
        assert_eq!(explicit_kind("diff"), Some(LexerKind::Diff));
        assert_eq!(explicit_kind("vb"), Some(LexerKind::Vb));
        assert_eq!(explicit_kind("latex"), Some(LexerKind::Latex));
        assert_eq!(explicit_kind("matlab"), Some(LexerKind::Matlab));
        assert_eq!(explicit_kind("fortran"), Some(LexerKind::Fortran));
        assert_eq!(explicit_kind("fortran77"), Some(LexerKind::Fortran));
        assert_eq!(explicit_kind("lua"), Some(LexerKind::Lua));
        assert_eq!(explicit_kind("erlang"), Some(LexerKind::Erlang));
        assert_eq!(explicit_kind("vhdl"), Some(LexerKind::Vhdl));
        assert_eq!(explicit_kind("tcl"), Some(LexerKind::Tcl));
        assert_eq!(explicit_kind("verilog"), Some(LexerKind::Verilog));
        assert_eq!(explicit_kind("sql"), Some(LexerKind::Sql));
        assert_eq!(explicit_kind("cpp"), None);
    }
}
