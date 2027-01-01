use super::super::*;
use crate::lexer::*;

#[test]
fn cl_like_overrides_include_major_languages() {
    assert!(is_cl_like_override("ada"));
    assert!(!is_cl_like_override("haskell"));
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
    assert_eq!(explicit_kind("pascal"), Some(LexerKind::Pascal));
    assert_eq!(explicit_kind("coffeescript"), Some(LexerKind::CoffeeScript));
    assert_eq!(explicit_kind("haskell"), Some(LexerKind::Haskell));
    assert_eq!(explicit_kind("caml"), Some(LexerKind::Caml));
    assert_eq!(explicit_kind("cpp"), None);
}
