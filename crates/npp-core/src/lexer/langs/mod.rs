//! Language-specific lexer kind assignments and feature overrides.
//!
//! Maps each language name to a [`LexerKind`] and optional feature flags,
//! refining the generic heuristic from `mod.rs`.

use crate::lexer::LexerKind;

/// Languages that use `#`-style line comments but should be treated as CLike
/// for numeric/string tokenization (they share the CLike tokenizer
/// behaviour).
const CL_LIKE_OVERRIDES: &[&str] = &["ada", "mssql"];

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
    ("pascal", LexerKind::Pascal),
    ("coffeescript", LexerKind::CoffeeScript),
    ("haskell", LexerKind::Haskell),
    ("caml", LexerKind::Caml),
    ("rust", LexerKind::Rust),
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

mod batch;
mod caml;
mod cmake;
mod coffeescript;
mod css;
mod diff;
mod erlang;
mod fortran;
mod haskell;
mod json;
mod latex;
mod lua;
mod makefile;
mod markdown;
mod markup;
mod matlab;
mod pascal;
mod powershell;
mod props;
mod rust;
mod sql;
mod tcl;
mod toml;
mod vb;
mod verilog;
mod vhdl;
mod yaml;

#[cfg(test)]
mod tests;
