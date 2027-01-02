//! Lightweight, line-based syntax lexer.
//!
//! The editor renders only the visible lines, so lexing is done per line with a
//! small [`LexState`] carried from one line to the next (like Scintilla's line
//! state). This handles multi-line block comments and multi-line strings
//! without lexing the whole document on every frame.
//!
//! Keyword and comment definitions come from [`Language`] (parsed from
//! `langs.model.xml`); colours come from `npp-core::style`
//! (`stylers.model.xml`). The tokenizer is intentionally simple: it is not a
//! full Lexilla port, but it covers the common cases for the supported
//! languages.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use crate::language::Language;
use code::is_udl_whitespace;
mod bash;
mod code;
pub mod langs;
mod perl;
mod php;
mod udl;

/// Kind of a token, used to pick a colour from the style table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// Not highlighted (identifiers, whitespace, punctuation fallback).
    Default,
    /// A keyword (`instre1`).
    Keyword,
    /// A secondary keyword list (`instre2`).
    Keyword2,
    /// A type keyword (`type1`).
    Type,
    /// Secondary type keyword lists (`type2`..`type8`).
    Type2,
    Type3,
    Type4,
    Type5,
    Type6,
    Type7,
    Type8,
    /// A keyword from one of the `substyle1`..`substyle8` lists (1-based).
    Substyle(u8),
    /// A preprocessor directive (`#include`, `#define`, …).
    Preprocessor,
    /// A secondary preprocessor directive (`PREPROCESSOR2`, Pascal `(*$...*)`).
    Preprocessor2,
    /// A Haskell CPP directive (`lexer.haskell.cpp`). The bundled Haskell
    /// style table lacks `PREPROCESSOR`, so this falls back to `COMMENT LINE`
    /// without affecting other languages that reuse [`Self::Preprocessor`].
    HaskellPreprocessor,
    /// Code inside an inactive conditional-compilation branch
    /// (Verilog `` `ifdef `` / `` `ifndef ``).
    Inactive,
    /// A Verilog `input` port keyword or a word in an input declaration
    /// (`INPUT`, `lexer.verilog.portstyling`).
    PortInput,
    /// A Verilog `output` port keyword or a word in an output declaration
    /// (`OUTPUT`, `lexer.verilog.portstyling`).
    PortOutput,
    /// A Verilog `inout` port keyword or a word in an inout declaration
    /// (`INOUT`, `lexer.verilog.portstyling`).
    PortInout,
    /// A Verilog identifier after `.` when port styling is enabled
    /// (`PORT CONNECT`, `lexer.verilog.portstyling`).
    PortConnect,
    /// A numeric literal.
    Number,
    /// A hexadecimal number literal (`HEX NUMBER`, Pascal `$FF`).
    HexNumber,
    /// A string literal.
    String,
    /// A long-bracket string literal (Lua `[[…]]` / `[=[…]=]`, `LITERAL STRING`).
    LiteralString,
    /// A secondary string style (Fortran/SQL single-quoted `STRING2`).
    String2,
    /// A quoted identifier (SQL backtick/bracket, `QUOTED IDENTIFIER`).
    QuotedIdentifier,
    /// A JSON/JSON5 property name string (`"key"` followed by `:`).
    PropertyName,
    /// An escape sequence inside a JSON string (`\"`, `\n`, `\uXXXX`).
    EscapeSequence,
    /// An unterminated JSON string literal (`STRING EOL`).
    StringEol,
    /// A triple-quoted multiline string literal (`MULTILINESTRING`).
    MultiLineString,
    /// A MATLAB double-quoted string (`"..."`).
    DoubleQuoteString,
    /// A URI inside a JSON/JSON-LD string (`https://…`, `mailto:…`).
    Uri,
    /// A JSON-LD compact IRI string (`"schema:name"`).
    CompactIri,
    /// An invalid token or escape sequence.
    Error,
    /// A TOML table header (`[table]`, `[[array.of.tables]]`).
    Table,
    /// A TOML key name.
    Key,
    /// A TOML date/time literal.
    Datetime,
    /// A VB/VBScript date literal (`#...#`).
    Date,
    /// A TOML escape sequence inside a double-quoted string.
    EscapeChar,
    /// A character literal.
    Char,
    /// An inline assembler token (`ASM`, Pascal `asm ... end`).
    Asm,
    /// An operator or delimiter.
    Operator,
    /// A User Defined Language delimiter group (`1`..=`8`, `DELIMITERS1`…).
    Delimiter(u8),
    /// An Oracle SQL `q'…'` quote operator literal (`Q OPERATOR`).
    QOperator,
    /// An SQL*Plus command keyword (`SQLPLUS`).
    SqlPlus,
    /// Text after an SQL*Plus `PROMPT` command (`SQLPLUS PROMPT`).
    SqlPlusPrompt,
    /// Text after an SQL*Plus `REMARK` command (`SQLPLUS COMMENT`).
    SqlPlusComment,
    /// A Fortran dot operator (`.and.`, `.or.`, `.eq.`, `OPERATOR2`).
    Operator2,
    /// A Fortran continuation marker (`&` or fixed-form column 6).
    Continuation,
    /// A block comment.
    Comment,
    /// A line comment.
    CommentLine,
    /// A Verilog `//!` / VHDL `--!` line comment (`COMMENT LINE BANG`).
    CommentLineBang,
    /// A documentation comment.
    CommentDoc,
    /// A Caml nested comment at depth 3+ (`COMMENT LINE DOC`).
    CommentLineDoc,
    /// A regular-expression literal (JavaScript / TypeScript / CoffeeScript).
    Regex,
    /// A CoffeeScript verbose regex literal (`///...///`).
    VerboseRegex,
    /// A comment inside a CoffeeScript verbose regex (`#` to end of line).
    VerboseRegexComment,
    /// A function name (PowerShell `FUNCTION` word list).
    Function,
    /// A Caml polymorphic variant tag (`` `Tag ``).
    TagName,
    /// A markup tag name (`<div`, `<div>`).
    Tag,
    /// A closing markup tag (`</div>`).
    TagEnd,
    /// A markup or CSS attribute / bracket attribute name.
    Attribute,
    /// An unquoted attribute value or CSS declaration value.
    Value,
    /// A CSS class selector (`.name`).
    Class,
    /// A CSS ID selector (`#name`).
    Id,
    /// A CSS pseudo-class (`:hover`).
    Pseudo,
    /// A CSS pseudo-element (`::before`).
    PseudoElement,
    /// An unknown CSS pseudo-class or pseudo-element.
    UnknownPseudo,
    /// A legacy single-colon CSS pseudo-element (`:after`).
    LegacyPseudoElement,
    /// A CSS `!important` marker.
    Important,
    /// A directive / at-rule (`@import`, `<!DOCTYPE>`).
    Directive,
    /// A CSS `@media` rule.
    Media,
    /// A PHP opening/closing tag (`<?php`, `?>`).
    QuestionMark,
    /// A CSS custom property (`--name`).
    Variable,
    /// A known CSS property / identifier.
    Identifier,
    /// An unknown CSS identifier.
    UnknownIdentifier,
    /// An HTML/XML character entity (`&amp;`).
    Entity,
    /// CDATA section content.
    CData,
    /// A Python class name (`class Name`).
    ClassName,
    /// A Python function name (`def name`).
    DefName,
    /// A Python decorator (`@name`).
    Decorator,
    /// A single-quoted triple string (`'''…'''`).
    TripleSingle,
    /// A double-quoted triple string (`"""…"""`).
    TripleDouble,
    /// A Python single-quoted f-string (`f'…'`).
    FStringSingle,
    /// A Python double-quoted f-string (`f"…"`).
    FStringDouble,
    /// A Python single-quoted triple f-string (`f'''…'''`).
    FTripleSingle,
    /// A Python double-quoted triple f-string (`f"""…"""`).
    FTripleDouble,
    /// A JavaScript/TypeScript template literal, or another backtick string.
    TemplateString,
    /// A PHP variable interpolated in a double-quoted string or heredoc (`$name`).
    StringVariable,
    /// A PHP complex interpolation (`{$expr}` / `${name}`).
    ComplexVariable,
    /// An R double-quoted raw string (`r"(...)"` / `R'--[...]--'`).
    RawStringDouble,
    /// An R single-quoted raw string.
    RawStringSingle,
    /// An R infix operator (`%in%`, `%>%`, ...).
    Infix,
    /// An R unterminated infix operator at end of line.
    InfixEol,
    /// A backtick-quoted string or identifier (Ruby/R/Shell command
    /// substitution).
    Backtick,
    /// A bash braced parameter expansion (`${var}`, `${var:-x}`, ...).
    Param,
    /// A bash scalar parameter (`$var`, `$1`, `$?`, `$@`, ...).
    Scalar,
    /// A bash heredoc delimiter or terminator (`<<EOF`, `EOF`).
    HereDelim,
    /// A bash heredoc body line (`HERE Q`).
    HereQ,
    /// A Ruby `module Name` name.
    ModuleName,
    /// A Ruby global variable (`$name`).
    Global,
    /// A Ruby instance variable (`@name`).
    InstanceVar,
    /// A Ruby class variable (`@@name`).
    ClassVar,
    /// A Ruby symbol (`:name`).
    Symbol,
    /// A Rust lifetime (`'a`, `'static`).
    Lifetime,
    /// A Rust macro name (`println!`, `vec!`, `macro_rules!`).
    Macro,
    /// A Rust regular string literal (`"…"`, `REGULAR STRING`).
    RustString,
    /// A Rust raw string literal (`r"…"`, `r#"…"#`, `RAW STRING`).
    RustRawString,
    /// A Rust byte string literal (`b"…"`, `BYTE STRING`).
    RustByteString,
    /// A Rust raw byte string literal (`br#"…"#`, `RAW BYTE STRING`).
    RustRawByteString,
    /// A Rust byte character literal (`b'a'`, `BYTE CHARACTER`).
    RustByteCharacter,
    /// A Rust C string literal (`c"…"`, `C STRING`).
    RustCString,
    /// A Rust raw C string literal (`cr#"…"#`, `RAW C STRING`).
    RustRawCString,
    /// A Rust lexical error (`LEXICAL ERROR`).
    RustLexError,
    /// A Perl scalar variable (`$name`, `$_`, `$1`, `$Foo::Bar`).
    PerlScalar,
    /// A Perl array variable (`@name`, `@_`).
    PerlArray,
    /// A Perl hash variable (`%name`, `%ENV`).
    PerlHash,
    /// A Perl symbol table / typeglob (`*glob`, `*STDOUT`).
    PerlSymbolTable,
    /// A Perl data section (`__DATA__` / `__END__` marker and following lines).
    PerlDataSection,
    /// A YAML document marker (`---`, `...`).
    Document,
    /// A YAML anchor or alias (`&name`, `*name`).
    Reference,
    /// A YAML block scalar indicator or body line (`|`, `>`, indented text).
    Text,
    /// A Perl interpolated variable inside a double-quoted string (`VAR IN STRING`).
    PerlVarInString,
    /// A Perl interpolated variable inside backticks (`VAR IN BACKTICKS`).
    PerlVarInBackticks,
    /// A Perl interpolated variable inside a double-quoted heredoc.
    PerlVarInHeredocDoubleQuote,
    /// A Perl interpolated variable inside a backtick heredoc.
    PerlVarInHeredocBacktick,
    /// A Perl interpolated variable inside a `qq` literal.
    PerlVarInStringQq,
    /// A Perl interpolated variable inside a `qx` literal.
    PerlVarInStringQx,
    /// A Perl interpolated variable inside a `qr` literal.
    PerlVarInStringQr,
    /// A Perl interpolated variable inside a regex pattern.
    PerlVarInRegex,
    /// A Perl interpolated variable inside a regex substitution.
    PerlVarInRegexSubstitution,
    /// A Caml line-number directive (`#123`).
    LineNum,
    /// A batch label (`:label`).
    Label,
    /// A batch hide symbol (`@` at the start of a command).
    HideSymbol,
    /// A batch external command or CMake command name (`COMMAND`).
    Command,
    /// Batch text following a label (`:label rest`).
    AfterLabel,
    /// A makefile target name (`target:` left-hand side).
    Target,
    /// An unterminated makefile variable reference (`$(VAR` / `${VAR`).
    Ideol,
    /// A Properties/INI section header line (`[section]`).
    Section,
    /// A Properties/INI assignment operator (`=` or `:`).
    Assignment,
    /// A Properties/INI `@` default-value marker at the start of a line.
    DefVal,
    /// A CMake keyword parameter (`PARAMETER`, from `instre2`).
    Parameter,
    /// A CMake user-defined word (`USER DEFINED`, from `type1`).
    UserDefined,
    /// A CMake `while` / `endwhile` control word (`WHILEDEF`).
    WhileDef,
    /// A CMake `foreach` / `endforeach` control word (`FOREACHDEF`).
    ForeachDef,
    /// A CMake `if` / `elseif` / `else` / `endif` control word (`IFDEF`).
    IfDef,
    /// A CMake `macro` / `endmacro` control word (`MACRODEF`).
    MacroDef,
    /// A CMake double-quoted string (`STRING D`).
    StringD,
    /// A CMake backtick-quoted string (`STRING L`).
    StringL,
    /// A CMake single-quoted string (`STRING R`).
    StringR,
    /// A PowerShell comment stream block (`<# ... #>`).
    CommentStream,
    /// A documentation-comment keyword (PowerShell `.SYNOPSIS`,
    /// SQL Doxygen `@param`).
    CommentDocKeyword,
    /// An unknown or malformed documentation-comment keyword
    /// (`COMMENT DOC KEYWORD ERROR`, SQL Doxygen).
    CommentDocKeywordError,
    /// A PowerShell double-quoted here-string (`@"..."@`).
    HereString,
    /// A PowerShell single-quoted here-string (`@'...'@`).
    HereCharacter,
    /// A diff file header line (`--- a/file`, `+++ b/file`, `*** ...`, `====`).
    Header,
    /// A diff hunk position line (`@@ -1,3 +1,3 @@`).
    Position,
    /// A diff deleted line (`-...`, `<...`).
    Deleted,
    /// A diff added line (`+...`, `>...`).
    Added,
    /// A LaTeX opening environment tag after `\begin` (`{document}`).
    TagOpening,
    /// A LaTeX closing environment tag after `\end` (`{document}`).
    TagClosing,
    /// Inline LaTeX math content (`$...$`, `\(...\)`).
    MathInline,
    /// Display LaTeX math content (`$$...$$`, `\[...\]`, math environments).
    MathBlock,
    /// A LaTeX block comment body (`\begin{comment}...\end{comment}`).
    CommentBlock,
    /// A LaTeX verbatim segment (`\verb|...|`, verbatim/lstlisting body).
    VerbatimSegment,
    /// A LaTeX short command (`\(`, `\)`, `\\`, `$$`, ...).
    ShortCommand,
    /// A LaTeX special character (`\#`, `\$`, `\%`, `\ `, ...).
    SpecialChar,
    /// A LaTeX optional command argument (`[12pt]`).
    CommandOptionalArgument,
    /// An Erlang function comment header (`%% ...`).
    CommentFunction,
    /// An Erlang module comment header (`%%% ...`).
    CommentModule,
    /// An Erlang unquoted atom (`abc`).
    Atom,
    /// An Erlang quoted atom (`'abc def'`).
    AtomQuoted,
    /// An Erlang record name (`#rec`).
    Record,
    /// An Erlang quoted record name (`#'rec name'`).
    RecordQuoted,
    /// An Erlang node name (`node@host`).
    NodeName,
    /// An Erlang quoted node name (`'node@host'`).
    NodeNameQuoted,
    /// An Erlang function name (`foo(` / `foo/1`).
    FunctionName,
    /// An Erlang quoted macro name (`?'MACRO'`).
    MacroQuoted,
    /// A Tcl `##` / `#-` comment box line (`COMMENT BOX`).
    CommentBox,
    /// A Tcl `$var` / `$arr(idx)` variable substitution (`SUBSTITUTION`).
    Substitution,
    /// A Tcl `${...}` substitution body (`SUB BRACE`).
    SubBrace,
    /// A Tcl leading `-word` modifier (for example `-server`, `MODIFIER`).
    Modifier,
    /// A Tcl double-quoted string or word inside one (`IN QUOTE`).
    InQuote,
    /// A Markdown fenced code block line (` ``` ` / `~~~` fence or body).
    MarkdownCodeBlock,
    /// A Markdown fenced code block language info string.
    MarkdownFenceInfo,
    /// A Markdown block quote marker (`>`).
    MarkdownQuote,
    /// A Markdown unordered list marker (`-`, `*`, `+`).
    MarkdownUlistMarker,
    /// A Markdown ordered list marker (`1.`, `1)`, `#.`).
    MarkdownOlistMarker,
    /// A Markdown horizontal rule (`---`, `***`, `___`).
    MarkdownHrule,
    /// A Markdown link, image, autolink or reference definition.
    MarkdownLink,
    /// A Markdown strikethrough span (`~~...~~`).
    MarkdownStrikeout,
    /// A Markdown escaped character (`\*`, `\_`, ...).
    MarkdownEscape,
    /// A capitalised Haskell identifier, constructor, or constructor operator
    /// (`CAPITAL`).
    Capital,
    /// A nested Haskell block comment at depth 2 mod 3 (`COMMENT BLOCK2`).
    CommentBlock2,
    /// A nested Haskell block comment at depth 3 mod 3 (`COMMENT BLOCK3`).
    CommentBlock3,
    /// A Haskell pragma `{-# ... #-}` (`PRAGMA`).
    Pragma,
    /// A Haskell reserved operator from word list 2 (`RESERVED OPERATOR`).
    ReservedOperator,
}

impl TokenKind {
    /// Keyword class (`instre1`, `instre2`, `type1`..`type8`,
    /// `substyle1`..`substyle8`) that produced this token kind, matched
    /// against each `<WordsStyle>`'s `keywordClass` attribute.
    ///
    /// HTML/CSS reuse `keywordClass` for non-keyword styles (HTML `TAG` /
    /// `SGML COMMAND`, CSS `IDENTIFIER` / `PSEUDOCLASS` / `PSEUDOELEMENT`),
    /// but their tokenizers emit dedicated token kinds (`Tag`, `Identifier`,
    /// `Pseudo`, …) instead of `Keyword` / `Keyword2`.
    pub fn keyword_class(self) -> Option<&'static str> {
        match self {
            TokenKind::Keyword => Some("instre1"),
            TokenKind::Keyword2 => Some("instre2"),
            TokenKind::Type => Some("type1"),
            TokenKind::Type2 => Some("type2"),
            TokenKind::Type3 => Some("type3"),
            TokenKind::Type4 => Some("type4"),
            TokenKind::Type5 => Some("type5"),
            TokenKind::Type6 => Some("type6"),
            TokenKind::Type7 => Some("type7"),
            TokenKind::Type8 => Some("type8"),
            TokenKind::Substyle(1) => Some("substyle1"),
            TokenKind::Substyle(2) => Some("substyle2"),
            TokenKind::Substyle(3) => Some("substyle3"),
            TokenKind::Substyle(4) => Some("substyle4"),
            TokenKind::Substyle(5) => Some("substyle5"),
            TokenKind::Substyle(6) => Some("substyle6"),
            TokenKind::Substyle(7) => Some("substyle7"),
            TokenKind::Substyle(8) => Some("substyle8"),
            _ => None,
        }
    }

    /// Candidate `WordsStyle` names (in priority order) for this kind.
    pub fn style_names(self) -> &'static [&'static str] {
        match self {
            TokenKind::Keyword => &["INSTRUCTION WORD", "KEYWORDS", "KEYWORD", "RESERVED WORD"],
            TokenKind::Keyword2 => &[
                "KEYWORD2",
                "KEYWORDS2",
                "KEYWORDS 2",
                "MATH INSTRUCTION",
                "BUILTINS",
                "BUILIN FUNC & TYPE",
                "INSTRUCTION WORD 2",
                "BASE PKG FUNCTION",
                "KEYWORD 2",
                "KEYWORD",
                "KEYWORDS",
                "CMDLET",
                // LexVB `keywords2` (`SCE_B_KEYWORD2`) has no dedicated
                // WordsStyle in the bundled vb table; use its WORD style.
                "WORD",
            ],
            TokenKind::Type => &[
                "TYPE WORD",
                "TYPES",
                "TYPE",
                "KEYWORDS3",
                "KEYWORD3",
                "KEYWORDS",
                "REC PKG FUNCTION",
                "ALIAS",
                // LexVB `keywords3` (`SCE_B_KEYWORD3`) fallback style.
                "WORD",
            ],
            TokenKind::Type2 => &[
                "DIRECTIVE",
                "KEYWORDS 3",
                "TYPE WORD 2",
                "KEYWORD 3",
                "KEYWORDS4",
                "KEYWORD4",
                "TYPE WORD",
                "KEYWORDS",
                // Verilog `keywords4` / `allupperkeywords` (`SCE_V_USER`).
                "USER",
                // LexVB `keywords4` (`SCE_B_KEYWORD4`) fallback style.
                "WORD",
            ],
            TokenKind::Type3 => &[
                "DIRECTIVE OPERAND",
                "KEYWORDS 4",
                "TYPE WORD 3",
                "KEYWORD 4",
                "TYPE WORD",
                "KEYWORDS",
                "USER KEYWORDS",
            ],
            TokenKind::Type4 => &[
                "EXT INSTRUCTION",
                "KEYWORDS 5",
                "TYPE WORD 4",
                "KEYWORD 5",
                "TYPE WORD",
                "KEYWORDS",
            ],
            TokenKind::Type5 => &[
                "KEYWORDS 7",
                "KEYWORD 6",
                "TYPE WORD 5",
                "TYPE WORD",
                "KEYWORDS",
            ],
            TokenKind::Type6 => &["TYPE WORD 6", "KEYWORD 7", "TYPE WORD", "KEYWORDS"],
            TokenKind::Type7 => &["TYPE WORD 7", "TYPE WORD", "KEYWORDS"],
            TokenKind::Type8 => &["TYPE WORD 8", "TYPE WORD", "KEYWORDS"],
            TokenKind::Substyle(1) => &[
                "BUILTIN OBJECTS",
                "USER TAGS1",
                "USER ATTRIBUTES 1",
                "USER KEYWORDS 5",
                "USER KEYWORDS 1",
            ],
            TokenKind::Substyle(2) => &[
                "USER OBJECTS",
                "USER TAGS2",
                "USER ATTRIBUTES 2",
                "USER KEYWORDS 6",
                "USER KEYWORDS 2",
            ],
            TokenKind::Substyle(3) => &[
                "USER FUNCTIONS 1",
                "USER TAGS3",
                "USER ATTRIBUTES 3",
                "USER KEYWORDS 7",
                "USER KEYWORDS 3",
            ],
            TokenKind::Substyle(4) => &[
                "USER FUNCTIONS 2",
                "USER TAGS4",
                "USER ATTRIBUTES 4",
                "USER KEYWORDS 8",
                "USER KEYWORDS 4",
            ],
            TokenKind::Substyle(5) => &[
                "USER FUNCTIONS 3",
                "USER ATTRIBUTES1",
                "USER ATTRIBUTES 5",
                "USER SCALAR 1",
                "USER KEYWORDS 5",
            ],
            TokenKind::Substyle(6) => &[
                "PREDEFINED",
                "USER FUNCTIONS 4",
                "USER ATTRIBUTES2",
                "USER ATTRIBUTES 6",
                "USER SCALAR 2",
                "USER KEYWORDS 6",
            ],
            TokenKind::Substyle(7) => &[
                "FUNCS AND METHODS 1",
                "USER FUNCTIONS 5",
                "USER ATTRIBUTES3",
                "USER ATTRIBUTES 7",
                "USER SCALAR 3",
                "USER KEYWORDS 7",
            ],
            TokenKind::Substyle(8) => &[
                "FUNCS AND METHODS 2",
                "USER FUNCTIONS 6",
                "USER ATTRIBUTES4",
                "USER ATTRIBUTES 8",
                "USER SCALAR 4",
                "USER KEYWORDS 8",
            ],
            // Out-of-range substyle values (the lexer only emits 1..=8).
            TokenKind::Substyle(_) => &["USER KEYWORDS 1"],
            TokenKind::Preprocessor => &["PREPROCESSOR", "PREPROCESSOR DIRECTIVE"],
            TokenKind::Preprocessor2 => {
                &["PREPROCESSOR2", "PREPROCESSOR", "PREPROCESSOR DIRECTIVE"]
            }
            TokenKind::HaskellPreprocessor => {
                // LexHaskell's bundled style table only has COMMENT LINE.
                &["PREPROCESSOR", "COMMENT LINE"]
            }
            TokenKind::Inactive => &["INACTIVE"],
            TokenKind::PortInput => &["INPUT", "INSTRUCTION WORD", "KEYWORD"],
            TokenKind::PortOutput => &["OUTPUT", "INSTRUCTION WORD", "KEYWORD"],
            TokenKind::PortInout => &["INOUT", "INSTRUCTION WORD", "KEYWORD"],
            TokenKind::PortConnect => &["PORT CONNECT", "IDENTIFIER"],
            TokenKind::Number => &["NUMBER", "NUMBERS"],
            TokenKind::HexNumber => &["HEX NUMBER", "HEXNUMBER", "NUMBER", "NUMBERS"],
            TokenKind::String => &[
                "STRING",
                "LITERAL STRING",
                "CHARACTER",
                "DOUBLE QUOTED STRING",
                "DOUBLE STRING",
                "STRING DQ",
            ],
            TokenKind::LiteralString => &["LITERAL STRING", "STRING", "DOUBLE STRING"],
            TokenKind::String2 => &["STRING2", "STRING"],
            TokenKind::QuotedIdentifier => &["QUOTED IDENTIFIER", "IDENTIFIER", "STRING"],
            TokenKind::PropertyName => &["PROPERTY NAME"],
            TokenKind::EscapeSequence => &["ESCAPE SEQUENCE"],
            TokenKind::StringEol => &["STRING EOL"],
            TokenKind::MultiLineString => &["MULTILINESTRING", "MULTI LINE STRING", "STRING"],
            TokenKind::DoubleQuoteString => &["DOUBLE QUOTE STRING", "STRING"],
            TokenKind::Uri => &["URI"],
            TokenKind::CompactIri => &["COMPACT IRI"],
            TokenKind::Error => &["ERROR", "SYNTAX ERROR", "UNKNOWN: ERROR"],
            TokenKind::Table => &["TABLE"],
            TokenKind::Key => &["KEY"],
            TokenKind::Datetime => &["DATETIME"],
            TokenKind::Date => &["DATE"],
            TokenKind::EscapeChar => &["ESCAPE CHAR"],
            TokenKind::Char => &["CHARACTER", "CHAR", "STRING", "SINGLE STRING", "STRING SQ"],
            TokenKind::Asm => &["ASM", "INSTRUCTION WORD", "KEYWORD"],
            TokenKind::Operator => &["OPERATOR", "OPERATORS", "DELIMITER", "SYMBOLS"],
            TokenKind::Delimiter(1) => &["DELIMITERS1", "STRING", "CHARACTER"],
            TokenKind::Delimiter(2) => &["DELIMITERS2", "STRING", "CHARACTER"],
            TokenKind::Delimiter(3) => &["DELIMITERS3", "STRING", "CHARACTER"],
            TokenKind::Delimiter(4) => &["DELIMITERS4", "STRING", "CHARACTER"],
            TokenKind::Delimiter(5) => &["DELIMITERS5", "STRING", "CHARACTER"],
            TokenKind::Delimiter(6) => &["DELIMITERS6", "STRING", "CHARACTER"],
            TokenKind::Delimiter(7) => &["DELIMITERS7", "STRING", "CHARACTER"],
            TokenKind::Delimiter(_) => &["DELIMITERS8", "STRING", "CHARACTER"],
            TokenKind::QOperator => &["Q OPERATOR", "OPERATOR"],
            TokenKind::SqlPlus => &["SQLPLUS", "KEYWORD"],
            TokenKind::SqlPlusPrompt => &["SQLPLUS PROMPT", "SQLPLUS", "STRING"],
            TokenKind::SqlPlusComment => &["SQLPLUS COMMENT", "SQLPLUS", "COMMENT LINE"],
            TokenKind::Operator2 => &["OPERATOR2", "OPERATOR"],
            TokenKind::Continuation => &["CONTINUATION"],
            TokenKind::Comment => &[
                "COMMENT",
                "COMMENT BLOCK",
                "BLOCK COMMENT",
                "DEFAULT COMMENT",
            ],
            TokenKind::CommentLine => &["COMMENT LINE", "LINE COMMENT", "COMMENT"],
            TokenKind::CommentLineBang => &["COMMENT LINE BANG", "COMMENT LINE", "COMMENT"],
            TokenKind::CommentDoc => &[
                "BLOCK DOC COMMENT",
                "COMMENT DOC",
                "COMMENT DOCUMENTATION",
                "COMMENT",
            ],
            TokenKind::CommentLineDoc => &[
                "LINE DOC COMMENT",
                "COMMENT LINE DOC",
                "COMMENT DOC",
                "COMMENT LINE",
                "COMMENT",
            ],
            TokenKind::Regex => &["REGEX", "REGULAR EXPRESSION", "STRING"],
            TokenKind::VerboseRegex => &["VERBOSE REGEX", "REGEX"],
            TokenKind::VerboseRegexComment => &["VERBOSE REGEX COMMENT", "VERBOSE REGEX"],
            TokenKind::Function => &["FUNCTION", "FUNCTIONS"],
            TokenKind::TagName => &["TAGNAME"],
            TokenKind::Tag => &["TAG", "TAG UNKNOWN", "KEYWORD", "KEYWORDS"],
            TokenKind::TagEnd => &["TAG END", "TAG", "TAG UNKNOWN"],
            TokenKind::Attribute => &["ATTRIBUTE", "ATTRIBUTE UNKNOWN"],
            TokenKind::Value => &["VALUE", "SGML SIMPLESTRING"],
            TokenKind::Class => &["CLASS"],
            TokenKind::Id => &["ID"],
            TokenKind::Pseudo => &["PSEUDOCLASS", "UNKNOWN PSEUDOCLASS", "EXTENDED PSEUDOCLASS"],
            TokenKind::PseudoElement => &[
                "PSEUDOELEMENT",
                "LEGACY PSEUDOELEMENT",
                "EXTENDED PSEUDOELEMENT",
                "PSEUDOCLASS",
            ],
            TokenKind::UnknownPseudo => &["UNKNOWN PSEUDOCLASS", "PSEUDOCLASS"],
            TokenKind::LegacyPseudoElement => &[
                "LEGACY PSEUDOELEMENT",
                "EXTENDED PSEUDOCLASS",
                "PSEUDOCLASS",
            ],
            TokenKind::Important => &["IMPORTANT"],
            TokenKind::Directive => &["DIRECTIVE", "SGML COMMAND", "AT RULE"],
            TokenKind::Media => &["MEDIA"],
            TokenKind::QuestionMark => &["QUESTION MARK"],
            TokenKind::Variable => &["VARIABLE"],
            TokenKind::Identifier => &[
                "IDENTIFIER",
                "IDENTIFIER 2",
                "IDENTIFIER 3",
                "EXTENDED IDENTIFIER",
                // LexVB's SCE_B_IDENTIFIER (style 7) is named DEFAULT in the
                // bundled vb style table.
                "DEFAULT",
            ],
            TokenKind::UnknownIdentifier => &["UNKNOWN IDENTIFIER", "IDENTIFIER"],
            TokenKind::Entity => &["ENTITY"],
            TokenKind::CData => &["CDATA", "STRING"],
            TokenKind::ClassName => &["CLASS NAME"],
            TokenKind::DefName => &["DEF NAME"],
            TokenKind::Decorator => &["DECORATOR"],
            TokenKind::TripleSingle => &["TRIPLE", "TRIPLE DOUBLE", "STRING", "TRIPLE STRING SQ"],
            TokenKind::TripleDouble => &["TRIPLE DOUBLE", "TRIPLE", "STRING", "TRIPLE STRING DQ"],
            TokenKind::FStringSingle => &["F CHARACTER", "F STRING", "STRING"],
            TokenKind::FStringDouble => &["F STRING", "F CHARACTER", "STRING"],
            TokenKind::FTripleSingle => &["F TRIPLE", "F TRIPLEDOUBLE", "TRIPLE"],
            TokenKind::FTripleDouble => &["F TRIPLEDOUBLE", "F TRIPLE", "TRIPLE"],
            TokenKind::TemplateString => &[
                "TEMPLATE LIT. (CLIENT)",
                "TEMPLATE LIT. (SERVER)",
                "STRING",
                "DOUBLE STRING",
            ],
            TokenKind::StringVariable => &["STRING VARIABLE", "VARIABLE", "STRING"],
            TokenKind::ComplexVariable => &["COMPLEX VARIABLE", "VARIABLE", "STRING"],
            TokenKind::RawStringDouble => &["RAWSTRING", "RAWSTRING2", "STRING"],
            TokenKind::RawStringSingle => &["RAWSTRING2", "RAWSTRING", "STRING"],
            TokenKind::Infix => &["INFIX", "OPERATOR"],
            TokenKind::InfixEol => &["INFIXEOL", "INFIX", "OPERATOR"],
            TokenKind::Backtick => &["BACKTICKS", "STRING"],
            TokenKind::Param => &["PARAM", "SCALAR"],
            TokenKind::Scalar => &["SCALAR", "PARAM"],
            TokenKind::HereDelim => &["HERE DELIM", "OPERATOR"],
            TokenKind::HereQ => &["HERE Q", "STRING"],
            TokenKind::ModuleName => &["MODULE NAME", "MODULE"],
            TokenKind::Global => &["GLOBAL"],
            TokenKind::InstanceVar => &["INSTANCE VAR"],
            TokenKind::ClassVar => &["CLASS VAR"],
            TokenKind::Symbol => &["SYMBOL"],
            TokenKind::Lifetime => &["LIFETIME"],
            TokenKind::Macro => &["MACRO"],
            TokenKind::RustString => &["REGULAR STRING", "STRING"],
            TokenKind::RustRawString => &["RAW STRING", "STRING"],
            TokenKind::RustByteString => &["BYTE STRING", "STRING"],
            TokenKind::RustRawByteString => &["RAW BYTE STRING", "BYTE STRING", "STRING"],
            TokenKind::RustByteCharacter => &["BYTE CHARACTER", "CHARACTER"],
            TokenKind::RustCString => &["C STRING", "STRING"],
            TokenKind::RustRawCString => &["RAW C STRING", "C STRING", "STRING"],
            TokenKind::RustLexError => &["LEXICAL ERROR", "ERROR"],
            TokenKind::PerlScalar => &["SCALAR"],
            TokenKind::PerlArray => &["ARRAY"],
            TokenKind::PerlHash => &["HASH"],
            TokenKind::PerlSymbolTable => &["SYMBOL TABLE"],
            TokenKind::PerlDataSection => &["DATA SECTION"],
            TokenKind::Document => &["DOCUMENT"],
            TokenKind::Reference => &["REFERENCE"],
            TokenKind::Text => &["TEXT"],
            TokenKind::PerlVarInString => &["VAR IN STRING"],
            TokenKind::PerlVarInBackticks => &["VAR IN BACKTICKS"],
            TokenKind::PerlVarInHeredocDoubleQuote => &["VAR IN HEREDOC DOUBLEQUOTE"],
            TokenKind::PerlVarInHeredocBacktick => &["VAR IN HEREDOC BACKTICK"],
            TokenKind::PerlVarInStringQq => &["VAR IN STRING QQ"],
            TokenKind::PerlVarInStringQx => &["VAR IN STRING QX"],
            TokenKind::PerlVarInStringQr => &["VAR IN STRING QR"],
            TokenKind::PerlVarInRegex => &["VAR IN REGEX"],
            TokenKind::PerlVarInRegexSubstitution => &["VAR IN REGEX SUBSTITUTION"],
            TokenKind::LineNum => &["LINENUM"],
            TokenKind::Label => &["LABEL"],
            TokenKind::HideSymbol => &["HIDE SYMBOL"],
            TokenKind::Command => &["COMMAND"],
            TokenKind::AfterLabel => &["AFTER LABEL"],
            TokenKind::Target => &["TARGET"],
            TokenKind::Ideol => &["IDEOL"],
            TokenKind::Section => &["SECTION"],
            TokenKind::Assignment => &["ASSIGNMENT"],
            TokenKind::DefVal => &["DEFVAL"],
            TokenKind::Parameter => &["PARAMETER"],
            TokenKind::UserDefined => &["USER DEFINED"],
            TokenKind::WhileDef => &["WHILEDEF"],
            TokenKind::ForeachDef => &["FOREACHDEF"],
            TokenKind::IfDef => &["IFDEF"],
            TokenKind::MacroDef => &["MACRODEF"],
            TokenKind::StringD => &["STRING D"],
            TokenKind::StringL => &["STRING L"],
            TokenKind::StringR => &["STRING R"],
            TokenKind::CommentStream => &["COMMENT STREAM"],
            TokenKind::CommentDocKeyword => &[
                "COMMENT DOC KEYWORD",
                "COMMENT WORD",
                "COMMENT DOC",
                "COMMENT",
            ],
            TokenKind::CommentDocKeywordError => &[
                "COMMENT DOC KEYWORD ERROR",
                "COMMENT DOC KEYWORD",
                "COMMENT DOC",
            ],
            TokenKind::HereString => &["HERE STRING"],
            TokenKind::HereCharacter => &["HERE CHARACTER"],
            TokenKind::Header => &["HEADER"],
            TokenKind::Position => &["POSITION"],
            TokenKind::Deleted => &["DELETED"],
            TokenKind::Added => &["ADDED"],
            TokenKind::TagOpening => &["TAG OPENING"],
            TokenKind::TagClosing => &["TAG CLOSING"],
            TokenKind::MathInline => &["MATH INLINE"],
            TokenKind::MathBlock => &["MATH BLOCK"],
            TokenKind::CommentBlock => &["COMMENT BLOCK", "BLOCK COMMENT"],
            TokenKind::VerbatimSegment => &["VERBATIM SEGMENT"],
            TokenKind::ShortCommand => &["SHORT COMMAND"],
            TokenKind::SpecialChar => &["SPECIAL CHAR"],
            TokenKind::CommandOptionalArgument => &["COMMAND OPTIONAL ARGUMENT"],
            TokenKind::CommentFunction => &["FUNCTION COMMENT"],
            TokenKind::CommentModule => &["MODULE COMMENT"],
            TokenKind::Atom => &["ATOM"],
            TokenKind::AtomQuoted => &["ATOM QUOTED"],
            TokenKind::Record => &["RECORD"],
            TokenKind::RecordQuoted => &["RECORD QUOTED"],
            TokenKind::NodeName => &["NODE NAME"],
            TokenKind::NodeNameQuoted => &["NODE NAME QUOTED"],
            TokenKind::FunctionName => &["FUNCTION NAME"],
            TokenKind::MacroQuoted => &["MACRO QUOTED"],
            TokenKind::CommentBox => &["COMMENT BOX"],
            TokenKind::Substitution => &["SUBSTITUTION"],
            TokenKind::SubBrace => &["SUB BRACE"],
            TokenKind::Modifier => &["MODIFIER"],
            TokenKind::InQuote => &["IN QUOTE", "STRING"],
            TokenKind::MarkdownCodeBlock => &["CODE BLOCK", "CODEBLOCK", "STRING"],
            TokenKind::MarkdownFenceInfo => &["FENCE INFO", "CODE BLOCK", "PREPROCESSOR"],
            TokenKind::MarkdownQuote => &["BLOCK QUOTE", "QUOTE"],
            TokenKind::MarkdownUlistMarker => &["ULIST ITEM", "LIST ITEM", "OPERATOR"],
            TokenKind::MarkdownOlistMarker => &["OLIST ITEM", "LIST ITEM", "OPERATOR"],
            TokenKind::MarkdownHrule => &["HRULE", "HORIZONTAL RULE", "OPERATOR"],
            TokenKind::MarkdownLink => &["LINK", "URI", "URL"],
            TokenKind::MarkdownStrikeout => &["STRIKEOUT", "STRING"],
            TokenKind::MarkdownEscape => &["SPECIAL CHAR", "ESCAPE CHAR", "ESCAPE"],
            TokenKind::Capital => &["CAPITAL", "IDENTIFIER"],
            TokenKind::CommentBlock2 => &["COMMENT BLOCK2", "COMMENT BLOCK"],
            TokenKind::CommentBlock3 => &["COMMENT BLOCK3", "COMMENT BLOCK2", "COMMENT BLOCK"],
            TokenKind::Pragma => &["PRAGMA", "COMMENT BLOCK3", "COMMENT BLOCK"],
            TokenKind::ReservedOperator => &["RESERVED OPERATOR", "OPERATOR"],
            TokenKind::Default => &["DEFAULT"],
        }
    }
}

/// Embedded language active in markup (`<script>`, `<style>`, `<?php … ?>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Embedded {
    #[default]
    None,
    Script,
    Style,
    Php,
}

/// A token as a range of character indices within one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
    /// Embedded language whose style table colours this token.
    pub embedded: Embedded,
}

impl Token {
    fn new(start: usize, end: usize, kind: TokenKind) -> Self {
        Self {
            start,
            end,
            kind,
            embedded: Embedded::None,
        }
    }
}

/// Heredoc terminator carried across lines (`<<EOF … EOF`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HeredocState {
    term: String,
    /// `<<-EOF`: leading tabs are stripped when matching the terminator.
    dash: bool,
    /// PHP heredoc: the terminator may be followed by `;`.
    semicolon: bool,
    /// PHP heredoc/nowdoc: whether `$name` / `{$expr}` are interpolated.
    interpolate: bool,
    /// Perl interpolated variable token kind for the heredoc body.
    perl_var_kind: Option<TokenKind>,
    active: bool,
}

impl HeredocState {
    /// Start a heredoc with `term` (`None` when the terminator is empty).
    pub fn new(term: &str, dash: bool, semicolon: bool, interpolate: bool) -> Option<Self> {
        if term.is_empty() {
            return None;
        }
        Some(Self {
            term: term.to_owned(),
            dash,
            semicolon,
            interpolate,
            perl_var_kind: None,
            active: true,
        })
    }

    /// Tag this heredoc with the Perl interpolated-variable token kind used in
    /// its body.
    fn with_perl_var_kind(mut self, kind: TokenKind) -> Self {
        self.perl_var_kind = Some(kind);
        self
    }

    /// Perl interpolated-variable token kind for the heredoc body.
    fn perl_var_kind(&self) -> Option<TokenKind> {
        self.perl_var_kind
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Whether variable interpolation is enabled in the heredoc body.
    pub fn interpolates(&self) -> bool {
        self.interpolate
    }

    /// Whether `line` starts with the heredoc terminator.
    pub fn is_terminator(&self, line: &str) -> bool {
        let chars: Vec<char> = line.trim_end_matches(['\r', '\n']).chars().collect();
        self.terminator_end(&chars).is_some()
    }

    /// If `chars` starts with the heredoc terminator, return the index just
    /// past it (including leading indentation). `<<-` allows leading tabs;
    /// PHP heredocs allow leading spaces/tabs and any non-identifier token
    /// after the terminator (`EOT;`, `EOT);`, ...).
    fn terminator_end(&self, chars: &[char]) -> Option<usize> {
        let mut start = 0;
        if self.dash {
            while chars.get(start) == Some(&'\t') {
                start += 1;
            }
        } else if self.semicolon {
            while chars.get(start).is_some_and(|ch| matches!(*ch, ' ' | '\t')) {
                start += 1;
            }
        }
        let term: Vec<char> = self.term.chars().collect();
        if !chars[start..].starts_with(&term) {
            return None;
        }
        let end = start + term.len();
        if self.semicolon {
            if chars.get(end).is_some_and(|ch| is_ident_continue(*ch)) {
                return None;
            }
            Some(end)
        } else if chars[end..].iter().all(|ch| ch.is_whitespace()) {
            Some(end)
        } else {
            None
        }
    }
}

/// Which bash construct an open expansion frame belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BashExpansionKind {
    /// `$(...)` command substitution, styled as `Backtick`.
    CommandSubstitution,
    /// `${...}` brace parameter expansion, styled as `Param`.
    BraceParameter,
}

/// One open bash expansion delimiter nest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BashExpansionFrame {
    kind: BashExpansionKind,
    /// Open delimiter depth; 1 means only the opening delimiter is unmatched.
    depth: usize,
    /// Quote character currently open inside this frame, if any.
    quote: Option<char>,
    /// Whether the open quote is a `$'...'` / `$"..."` form where backslash
    /// escapes the next character.
    ansi_quote: bool,
    /// Quote character currently open inside a backtick command substitution.
    backtick_quote: Option<char>,
}

/// Literal context in which a continued bash expansion started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BashExpansionOuter {
    /// Top-level shell code.
    #[default]
    TopLevel,
    /// Inside a double-quoted string (`"..."`).
    DoubleQuotedString,
    /// Inside an interpolating heredoc body.
    Heredoc,
}

/// Literal context of an open backtick substitution that started inside a
/// bash interpolated literal and continues onto the next line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BashBacktickOuter {
    /// No backtick substitution spans a line inside an interpolated literal.
    #[default]
    None,
    /// Inside a double-quoted string.
    DoubleQuotedString,
    /// Inside an interpolating heredoc body.
    Heredoc,
}

/// Open bash `$(...)` / `${...}` expansions carried across lines.
///
/// Frames are ordered outermost to innermost so nested command substitutions
/// and brace parameter expansions keep their delimiters and quotes across line
/// breaks. The default state has no open frames.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BashExpansionState {
    frames: Vec<BashExpansionFrame>,
    /// Literal context of the outermost open expansion.
    outer: BashExpansionOuter,
}

impl BashExpansionState {
    /// Whether no bash expansion is currently open.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Token kind used for the outermost open expansion.
    fn token_kind(&self) -> Option<TokenKind> {
        self.frames.first().map(|frame| match frame.kind {
            BashExpansionKind::CommandSubstitution => TokenKind::Backtick,
            BashExpansionKind::BraceParameter => TokenKind::Param,
        })
    }

    /// Clear all open expansion state, including the surrounding literal.
    fn clear(&mut self) {
        self.frames.clear();
        self.outer = BashExpansionOuter::TopLevel;
    }
}

/// Pending heredocs queued behind the active [`LexState::heredoc`].
///
/// bash and Perl read heredoc bodies in the order their openers appear on the
/// same line (`cat <<A <<B` / `print <<A, <<B`). The first opener drives
/// `LexState::heredoc` and later openers wait here until the active terminator
/// is reached. The default state has no queued heredocs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HeredocQueue {
    pending: Vec<HeredocState>,
}

/// Backwards-compatible name for the bash heredoc queue type.
pub type BashHeredocQueue = HeredocQueue;

impl HeredocQueue {
    /// Whether no heredoc is waiting behind the active one.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    fn push(&mut self, heredoc: HeredocState) {
        self.pending.push(heredoc);
    }

    fn pop_next(&mut self) -> Option<HeredocState> {
        if self.pending.is_empty() {
            None
        } else {
            Some(self.pending.remove(0))
        }
    }
}

/// YAML flow collection context carried across lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YamlFlowContext {
    /// Flow sequence (`[a, b]`): entries are values, not mapping keys.
    Sequence,
    /// Flow sequence used as a mapping key (`{[a, b]: c}`): direct scalar
    /// entries are key tokens (`IDENTIFIER`).
    KeySequence,
    /// Flow mapping (`{a: 1}`): `expect_key` is true before a key and after
    /// a `,`; it becomes false after the `:` separator.
    Mapping { expect_key: bool },
}

/// Operator form of an active multi-line Perl quote-like literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PerlQuoteOperator {
    /// Single-part operators (`q`, `qq`, `qw`, `qr`, `qx`, `m`).
    Single,
    /// Two-part substitution (`s`).
    Substitution,
    /// Two-part transliteration (`tr`, `y`).
    Transliteration,
}

/// Which part of a two-part Perl quote-like literal is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PerlQuotePart {
    /// The pattern or first part (`s/pattern/…/`, `tr/…/…/`).
    First,
    /// The replacement or second part.
    Second,
}

/// Phase of a Perl quote-like literal carried across lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PerlQuotePhase {
    /// Inside the body of the current part.
    Body,
    /// The bracketed first part closed at end of line and the second
    /// delimiter has not been seen yet.
    AwaitingSecondDelimiter,
}

/// Active multi-line Perl quote-like literal (`q{…}`, `qq{…}`, `s/…/…/`).
///
/// The state keeps the part, delimiters, bracket nesting depth, and
/// interpolation style so the literal continues on the next line and closes
/// at the matching delimiter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerlQuoteState {
    operator: PerlQuoteOperator,
    phase: PerlQuotePhase,
    part: PerlQuotePart,
    open: char,
    open_nest: Option<char>,
    close: char,
    depth: usize,
    literal_kind: TokenKind,
    var_kind: Option<TokenKind>,
    is_pattern: bool,
}

/// Pending block explicit key (`? key`) carried to following lines.
///
/// The value separator (`:`) may appear on a later line at the same
/// indentation as the `?` indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YamlExplicitKey {
    /// Column of the `?` indicator.
    pub indent: usize,
    /// Whether key content has been seen on the indicator line or after it.
    pub has_key: bool,
    /// Indent of the most recent mapping key whose inline value is a plain
    /// scalar. Deeper-indented lines continue that value instead of becoming
    /// key tokens.
    pub value_continuation_indent: Option<usize>,
    /// Indent of a mapping key that ended with `:` and has no inline value,
    /// so a deeper-indented line starts its nested value node.
    pub pending_value_indent: Option<usize>,
}

/// Erlang quoted literal carried across lines (`"…"`, `'…'`, `?'…'`, `#'…'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErlangQuoteState {
    /// Double-quoted string literal (`STRING`).
    String,
    /// Single-quoted atom literal (`ATOM QUOTED`, or node name when it has `@`).
    Atom,
    /// Quoted node name literal (`NODE NAME QUOTED`).
    NodeName,
    /// Quoted macro name (`?'…'`, `MACRO QUOTED`).
    Macro,
    /// Quoted record name (`#'…'`, `RECORD QUOTED`).
    Record,
}

/// Outer literal wrapping an SML `\ ... \` whitespace escape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CamlWhiteOuter {
    /// Double-quoted string (`"..."`).
    String,
    /// Character literal (`#"..."`).
    Char,
}

/// Tcl line state carried across lines (LexTCL `LineState` mask bits).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TclLineState {
    /// Normal code line.
    #[default]
    Default,
    /// A comment line continued by a trailing backslash (`LS_OPEN_COMMENT`).
    OpenComment,
    /// An open double-quoted string (`LS_OPEN_DOUBLE_QUOTE`).
    OpenDoubleQuote,
    /// A `##` / `#-` comment box continuing onto this line (`LS_COMMENT_BOX`).
    CommentBox,
}

/// SQL multi-line state carried across lines (LexSQL `SCE_SQL_*` states).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SqlLineState {
    /// Normal code line.
    #[default]
    Default,
    /// Inside a `/* ... */` block comment (`COMMENT`, not nested).
    BlockComment,
    /// Inside a `/** ... */` or `/*! ... */` block comment (`COMMENT DOC`).
    BlockCommentDoc,
    /// Inside a single-quoted string (`STRING2`).
    SingleQuote,
    /// Inside a double-quoted string (`STRING`).
    DoubleQuote,
    /// Inside a backtick-quoted identifier (`QUOTED IDENTIFIER`).
    Backtick,
    /// Inside a bracket-quoted identifier (`QUOTED IDENTIFIER`).
    Bracket,
    /// Inside an Oracle `q'...'` quote operator; holds the closing delimiter.
    QOperator(char),
    /// Inside a dollar-quoted string (`STRING`); holds `$$` or `$tag$`.
    DollarQuote(String),
}

/// Pascal multi-line state carried across lines (`LexPascal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PascalLineState {
    /// Normal code line (not inside a block comment, directive or string).
    #[default]
    Default,
    /// Inside a `{ ... }` block comment (`SCE_PAS_COMMENT`).
    Comment,
    /// Inside a `(* ... *)` block comment (`SCE_PAS_COMMENT2`).
    Comment2,
    /// Inside a `{$ ... }` preprocessor directive (`SCE_PAS_PREPROCESSOR`).
    Preprocessor,
    /// Inside a `(*$ ... *)` preprocessor directive (`SCE_PAS_PREPROCESSOR2`).
    Preprocessor2,
    /// Inside a triple-quoted multiline string (`SCE_PAS_MULTILINESTRING`);
    /// holds the number of opening quotes that must appear on the closing line.
    MultiLineString(usize),
}

/// CoffeeScript multi-line state carried across lines (LexCoffeeScript).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoffeeScriptState {
    /// Active multi-line state (`DEFAULT`, `COMMENT BLOCK`, `STRING`,
    /// `CHARACTER`, `VERBOSE REGEX`).
    pub line_state: CoffeeScriptLineState,
    /// Number of nested `#{ ... }` interpolations (0..=5).
    pub inner_string_count: u8,
    /// Saved outer brace counts for nested interpolations.
    pub inner_brace_counts: [i32; 5],
    /// Brace nesting count in the current interpolation expression.
    pub brace_counts: i32,
    /// Previous non-whitespace character used for regex context
    /// (`chPrevNonWhite`).
    pub prev_non_white: char,
    /// Raw character immediately before [`Self::prev_non_white`]
    /// (`FollowsPostfixOperator`).
    pub prev_before: char,
}

impl Default for CoffeeScriptState {
    fn default() -> Self {
        Self {
            line_state: CoffeeScriptLineState::default(),
            inner_string_count: 0,
            inner_brace_counts: [0; 5],
            brace_counts: 0,
            prev_non_white: ' ',
            prev_before: ' ',
        }
    }
}

/// CoffeeScript carried line state (`LexCoffeeScript` states that span lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoffeeScriptLineState {
    /// Normal code line (`DEFAULT`).
    #[default]
    Default,
    /// Inside a `### ... ###` comment block (`COMMENT BLOCK`).
    CommentBlock,
    /// Inside a double-quoted string (`STRING`).
    String,
    /// Inside a single-quoted literal (`CHARACTER`).
    Character,
    /// Inside a `/// ... ///` verbose regex (`VERBOSE REGEX`).
    VerboseRegex,
}

/// Active Markdown fenced code block (` ``` ` / `~~~`) carried across lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkdownFenceState {
    /// Fence character (` `` ` or `~`).
    pub marker: char,
    /// Number of fence characters in the opening fence.
    pub len: usize,
}

/// Active multi-line Markdown HTML tag carried across lines (`<tag\n attr>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkdownHtmlTagState {
    /// Attribute value quote character (`"` or `'`) open at the line end.
    pub quote: Option<char>,
}

/// Whether the previous Markdown line allows an indented code block to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkdownBlockState {
    /// At a block boundary (start of document, blank line, heading, thematic
    /// break, fence, comment-only line, ...); indented code may start.
    #[default]
    Boundary,
    /// Previous line was paragraph/block content, so indented code must not
    /// interrupt it.
    Content,
}

/// One active Verilog conditional-compilation section (`ifdef`/`ifndef`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct VerilogConditionalBranch {
    /// Whether the current branch at this nesting level is selected.
    active: bool,
    /// Whether an earlier branch at this nesting level was already taken.
    taken: bool,
}

/// A macro definition tracked by the Verilog lexer (`define`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerilogMacroDefinition {
    /// Replacement text with backslash-newline continuations joined.
    pub value: String,
    /// Formal parameter list for a function-like macro; `None` otherwise.
    pub arguments: Option<String>,
}

/// Active Verilog port declaration (`LexVerilog` `LineState`
/// `kwInput` / `kwOutput` / `kwInout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerilogPortStyle {
    /// Not inside an `input` / `output` / `inout` declaration.
    #[default]
    Other,
    /// Inside an `input` declaration (`kwInput`).
    Input,
    /// Inside an `output` declaration (`kwOutput`).
    Output,
    /// Inside an `inout` declaration (`kwInout`).
    Inout,
}

/// Verilog preprocessor state carried from one line to the next.
///
/// Mirrors `LexVerilog`'s `LinePPState` conditional stack and
/// `ppDefineHistory`: `ifdef` / `ifndef` / `elsif` / `else` / `endif`
/// determine whether code is active, and active `define` / `undef` /
/// `undefineall` directives update the macro table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VerilogPreprocessorState {
    /// Open conditional sections, innermost last.
    branches: Vec<VerilogConditionalBranch>,
    /// Macros defined by `define`.
    macros: Arc<BTreeMap<String, VerilogMacroDefinition>>,
    /// Name of an active `define` whose body continues on the next line.
    pending_define: Option<String>,
    /// Whether the initial wordlist 5 (`ppDefinitions`) definitions have been
    /// merged into [`Self::macros`].
    initial_definitions_loaded: bool,
}

impl VerilogPreprocessorState {
    /// Whether the current line is inside an inactive conditional branch.
    pub fn is_inactive(&self) -> bool {
        self.branches.iter().any(|branch| !branch.active)
    }

    /// Whether `name` is currently defined.
    pub fn is_macro_defined(&self, name: &str) -> bool {
        self.macros.contains_key(name)
    }

    /// Look up a tracked `define` macro.
    pub fn macro_definition(&self, name: &str) -> Option<&VerilogMacroDefinition> {
        self.macros.get(name)
    }

    /// Number of currently open conditional sections.
    pub fn nesting_depth(&self) -> usize {
        self.branches.len()
    }

    fn start_section(&mut self, on: bool) {
        self.branches.push(VerilogConditionalBranch {
            active: on,
            taken: on,
        });
    }

    fn end_section(&mut self) {
        self.branches.pop();
    }

    fn current_if_taken(&self) -> bool {
        self.branches.last().is_some_and(|branch| branch.taken)
    }

    fn invert_current(&mut self) {
        if let Some(branch) = self.branches.last_mut() {
            branch.active = !branch.active;
            branch.taken = true;
        }
    }

    fn define_macro(&mut self, name: String, definition: VerilogMacroDefinition) {
        Arc::make_mut(&mut self.macros).insert(name, definition);
    }

    fn undef_macro(&mut self, name: &str) {
        Arc::make_mut(&mut self.macros).remove(name);
    }

    fn undefine_all(&mut self) {
        Arc::make_mut(&mut self.macros).clear();
    }
}

/// An open `define ... endef` block tracked by the Makefile lexer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MakeDefineFrame {
    /// Variable name following `define`, if one was present.
    pub name: String,
    /// Collected body text with trailing-backslash logical continuations
    /// joined like GNU make. Shared copy-on-write so cloning a frame does not
    /// copy the accumulated body.
    pub body: Arc<String>,
}

/// Context mode tracked by `LexHaskell` (`HaskellLineInfo::mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HaskellKeywordMode {
    /// Default code (`HA_MODE_DEFAULT`).
    #[default]
    Default,
    /// After `import`, before the module name (`HA_MODE_IMPORT1`).
    Import1,
    /// After the imported module name (`HA_MODE_IMPORT2`).
    Import2,
    /// After `as` in an import (`HA_MODE_IMPORT3`).
    Import3,
    /// After `module`, before the module name (`HA_MODE_MODULE`).
    Module,
    /// After `foreign`, before FFI keywords (`HA_MODE_FFI`).
    Ffi,
    /// After `type` or `data`, before `family` (`HA_MODE_TYPE`).
    Type,
}

/// Haskell line state carried across lines (`LexHaskell` line state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HaskellLineState {
    /// Open `{-` nesting depth (`HaskellLineInfo::nestLevel`).
    pub nest_level: u32,
    /// Inside a `{-# ... #-}` pragma (`HaskellLineInfo::pragma`).
    pub pragma: bool,
    /// Context mode for contextual `MODULE`/`KEYWORD` styling.
    pub mode: HaskellKeywordMode,
    /// Inside a string continued by a trailing backslash.
    pub string_continued: bool,
    /// Continuing a `#` preprocessor line with a trailing backslash.
    pub preprocessor_continued: bool,
}

/// Rust string literal family carried across lines (`LexRust` `StringType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RustStringType {
    /// A regular `"…"` string (`SCE_RUST_STRING`).
    #[default]
    String,
    /// A byte string `b"…"` (`SCE_RUST_BYTESTRING`).
    ByteString,
    /// A C string `c"…"` (`SCE_RUST_CSTRING`).
    CString,
    /// A raw string `r"…"` / `r#"…"#` (`SCE_RUST_STRINGR`).
    RawString,
    /// A raw byte string `br"…"` / `br#"…"#` (`SCE_RUST_BYTESTRINGR`).
    RawByteString,
    /// A raw C string `cr"…"` / `cr#"…"#` (`SCE_RUST_CSTRINGR`).
    RawCString,
}

/// Rust: an open multi-line string resumed on the next line (`LexRust`
/// `initStyle` plus the Scintilla line state that carries the raw hash count).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RustStringState {
    /// An unclosed regular / byte / C string (`ResumeString`).
    Quoted(RustStringType),
    /// An unclosed raw string with its open `#` delimiter count.
    Raw { hashes: u8, kind: RustStringType },
}

/// Lexer state carried from one line to the next.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LexState {
    /// Inside a block comment that continues onto this line.
    pub in_block_comment: bool,
    /// Inside a multi-line string; the delimiter character.
    pub in_string: Option<char>,
    /// The multi-line string uses a triple-quote delimiter (Python).
    pub in_triple: bool,
    /// Active heredoc (`<<EOF … EOF`), if any.
    pub heredoc: HeredocState,
    /// bash: additional heredoc openers on the same command line queued
    /// behind the active [`Self::heredoc`].
    pub bash_heredoc_queue: HeredocQueue,
    /// Perl: additional heredoc openers on the same line queued behind the
    /// active [`Self::heredoc`].
    pub perl_heredoc_queue: HeredocQueue,
    /// bash: parenthesis depth of an unclosed `$((...))` / `((...))`
    /// arithmetic expansion carried across lines.
    pub bash_arith_depth: usize,
    /// bash: open `$(...)` / `${...}` expansions carried across lines.
    pub bash_expansion: BashExpansionState,
    /// bash: open backtick substitution nested in an interpolated literal.
    bash_backtick_outer: BashBacktickOuter,
    /// bash: quote character currently open inside a backtick substitution.
    bash_backtick_quote: Option<char>,
    /// bash: whether `bash_backtick_quote` is an ANSI-C `$'...'` / `$"..."` quote.
    bash_backtick_ansi_quote: bool,
    /// Embedded language active in markup.
    pub embedded: Embedded,
    /// Lua long bracket level: 0 = none, `N` = `[` + (N-1) `=` + `[`.
    /// Inside a long bracket, [`Self::in_block_comment`] distinguishes a
    /// block comment (`--[[…]]`) from a literal string (`[[…]]`).
    pub in_long_bracket: u8,
    /// Lua: whether a quoted string is in `\z` whitespace-skipping mode.
    pub lua_string_ws: bool,
    /// Lua: whether the previous line was a doc comment (`---`), so a
    /// following `--` line stays `COMMENT DOC`.
    pub lua_doc_comment: bool,
    /// Inside a multi-line C# verbatim string (`@"…"`), where `""` is an
    /// escaped quote and backslashes are literal.
    pub in_verbatim: bool,
    /// Inside a multi-line raw string (Rust `r#"…"#` / Swift `#"…"#`); the
    /// number of `#` in the delimiter.
    pub raw_hashes: Option<u8>,
    /// Whether the raw string uses a `"""` delimiter (Swift).
    pub raw_triple: bool,
    /// Nesting depth of an open nested block comment (`{- -}` / `/+ +/`),
    /// 0 when not inside one.
    pub comment_depth: u8,
    /// Inside a Ruby `=begin … =end` or Perl POD (`=pod … =cut`) block.
    pub in_doc_comment: bool,
    /// CSS block stack: `true` for declaration blocks, `false` for rule-list
    /// blocks opened by grouping at-rules such as `@media`.
    pub css_blocks: Vec<bool>,
    /// Whether a CSS declaration value (`after :`) is being tokenized.
    pub css_in_value: bool,
    /// Whether the current CSS block was opened by a grouping at-rule
    /// (`@media`, `@supports`, ...).
    pub css_group_at_rule: bool,
    /// Whether the current CSS statement is an at-rule prelude (until `{`/`;`).
    pub css_at_prelude: bool,
    /// Parenthesis nesting depth in CSS selectors / at-rule preludes.
    pub css_paren_depth: u16,
    /// Inside a multi-line XML CDATA section.
    pub in_cdata: bool,
    /// Open bracket depth while continuing a multi-line `<!...>` declaration
    /// (for example a DOCTYPE internal subset).
    pub markup_declaration_depth: Option<u8>,
    /// Whether the current multi-line Python string is an f-string.
    pub in_f_string: bool,
    /// While inside a Python `class` / `def` name continuation (`\` line
    /// continuation), the token kind to apply to the next identifier.
    pub python_pending_name: Option<TokenKind>,
    /// Bracket nesting depth in Python source, used to tell a decorator line
    /// from an `@` operator on a continued expression line.
    pub python_paren_depth: u16,
    /// Whether the previous Python line ended with a backslash continuation.
    pub python_backslash_continuation: bool,
    /// PHP: brace depth inside a multi-line complex string interpolation
    /// (`{$...}` / `${...}`), 0 when not inside one.
    pub php_complex_depth: u8,
    /// PHP: quote character inside a multi-line complex interpolation, if any.
    pub php_complex_quote: Option<char>,
    /// R: active raw string delimiter `(quote, closing_delimiter, dashes)`.
    pub r_raw: Option<(char, char, usize)>,
    /// R: inside a multi-line backtick-quoted identifier.
    pub r_backtick: bool,
    /// Ruby: pending class/module/def name token after a continuation.
    pub ruby_pending_name: Option<TokenKind>,
    /// YAML: parent indentation while inside a block scalar (`|` / `>`)
    /// body, `None` outside one. Continuation lines stay `TEXT` while they are
    /// blank or indented deeper than the parent line.
    pub yaml_block_indent: Option<usize>,
    /// YAML: stack of open flow collections (`[` / `{`) carried across lines.
    pub yaml_flow_stack: Vec<YamlFlowContext>,
    /// YAML: pending block explicit key (`? key`) whose value separator may
    /// appear on a following line.
    pub yaml_explicit_key: Option<YamlExplicitKey>,
    /// YAML: indent of a block mapping key or sequence item whose inline value
    /// is empty; a following deeper-indented line begins its value node.
    pub yaml_pending_value_indent: Option<usize>,
    /// YAML: whether the open block-line flow collection was started as a
    /// tentative multi-line compound key (`[a,`), so a closing line without
    /// `:` can downgrade it to a value sequence.
    pub yaml_tentative_flow_key: bool,
    /// YAML: whether the active multi-line quoted scalar is a value-side
    /// string (`STRING`) rather than a key token (`IDENTIFIER`).
    pub yaml_string_is_value: bool,
    /// YAML: number of following lines inspected by
    /// [`Lexer::tokenize_line_with_lookahead`] when resolving whether a
    /// block-level open flow sequence is a mapping key or a value (0 when no
    /// lookahead was used).
    pub yaml_lookahead_span: u32,
    /// TOML: open `[` / `{` bracket and brace depth for multi-line arrays and
    /// inline tables, 0 outside them.
    pub toml_brace_depth: u8,
    /// TOML: after a line-ending backslash in a multi-line basic string,
    /// leading whitespace on the next line is trimmed and not part of the
    /// string token.
    pub toml_trim_indent: bool,
    /// Makefile: inside a multi-line `define ... endef` block.
    pub in_make_define: bool,
    /// Makefile: nesting depth of open `define` blocks (0 outside).
    pub make_define_depth: u32,
    /// Makefile: recipe prefix set by `.RECIPEPREFIX` (`None` = tab).
    pub make_recipe_prefix: Option<char>,
    /// Makefile: the previous recipe line ended with an odd number of
    /// backslashes, so this line continues the recipe.
    pub make_recipe_continue: bool,
    /// Makefile: tracked simple variable values used to expand assignment
    /// values such as `.RECIPEPREFIX = $(TAB)` and `define` bodies. Shared
    /// copy-on-write so cloning the state does not copy the variable table.
    pub make_variables: Arc<BTreeMap<String, String>>,
    /// Makefile: open `define` blocks, outermost first, with their names and
    /// accumulated body text (body strings shared via
    /// [`MakeDefineFrame::body`]; cloning the stack copies only the frame
    /// headers, not the body text).
    pub make_define_stack: Vec<MakeDefineFrame>,
    /// Makefile: the previous `define` body line ended with an odd number of
    /// backslashes, so this line continues the same logical line.
    pub make_define_continue: bool,
    /// Batch: the previous line ended with a `^` continuation while regular
    /// keyword/command checking was disabled (`echo`, `set`, ...), so this
    /// line continues in default-text mode.
    pub batch_continued_line: bool,
    /// Batch: a `set` command's first assignment `=` is still pending and
    /// must be highlighted as an operator (`LexBatch` `isNotAssigned`).
    /// Carried across `^` continuation lines; cleared when the assignment is
    /// consumed, another command/operator starts, `==` is seen, or the logical
    /// line ends without a continuation.
    pub batch_set_assignment: bool,
    /// CMake: inside a bracket comment `#[[...]]` / `#[=[...]=]`; the value
    /// is the number of `=` characters in the opening delimiter (arbitrary
    /// length; CMake brackets do not nest).
    pub cmake_bracket_comment: Option<usize>,
    /// CMake: a `#` line comment continues on the next line because this one
    /// ended with a backslash.
    pub cmake_comment_continue: bool,
    /// PowerShell: active here-string delimiter (`"` for `@"…"@`, `'` for
    /// `@'…'@`).
    pub powershell_here_quote: Option<char>,
    /// Perl: active multi-line quote-like literal, if any.
    pub perl_quote: Option<PerlQuoteState>,
    /// Perl: inside a `__DATA__` / `__END__` data section.
    pub perl_data_section: bool,
    /// LaTeX: persistent math mode (`0` = none, `1` = inline `$...$` /
    /// `\(...\)`, `2` = display `$$...$$` / `\[...\]` / math environments).
    pub latex_math_mode: u8,
    /// LaTeX: inside `\begin{comment} ... \end{comment}`.
    pub latex_block_comment: bool,
    /// LaTeX: inside `\begin{verbatim}` / `\begin{lstlisting}`.
    pub latex_verbatim_env: bool,
    /// LaTeX: inside a multi-line command optional argument (`[...]`).
    pub latex_cmdopt: bool,
    /// LaTeX: number of following lines that [`Lexer::tokenize_line_with_lookahead`]
    /// inspected when deciding this line's tokens and state (0 when the line
    /// was tokenized from its own text only). Incremental caches can use this
    /// to rewind to the originating line when one of those lines changes.
    pub latex_lookahead_span: u32,
    /// MATLAB: nesting depth of `%{ ... %}` block comments (0 outside).
    pub matlab_comment_depth: u32,
    /// MATLAB: open bracket/brace/parenthesis depth for classifying `end`
    /// inside indexing expressions as `NUMBER`.
    pub matlab_allow_end_op: usize,
    /// MATLAB: keyword nesting level used to recognise class member keywords
    /// (`properties` / `methods` / `events`).
    pub matlab_fold_level: i32,
    /// MATLAB: awaiting an `arguments` block after a `function` declaration.
    pub matlab_expecting_arguments_block: bool,
    /// MATLAB: inside an `arguments ... end` block.
    pub matlab_in_arguments_scope: bool,
    /// MATLAB: inside a `classdef ... end` class scope.
    pub matlab_in_class_scope: bool,
    /// MATLAB (Octave mode): a double-quoted string continues on this line
    /// because the previous line ended with a trailing backslash escape.
    pub matlab_octave_string_continued: bool,
    /// Fortran: the previous free-form line ended with `&`, so a leading `&`
    /// on this line is a continuation marker.
    pub fortran_continued_line: bool,
    /// Fortran: quote delimiter of a string carried across a continuation
    /// line (`&` continuation in free form or column 6 marker in fixed form).
    pub fortran_string: Option<char>,
    /// Erlang: active multi-line quoted literal, if any.
    pub erlang_quote: Option<ErlangQuoteState>,
    /// Erlang: the previous line left Lexilla in `UNKNOWN: ERROR` with no
    /// parse state (`foo: bar` colon-space). Upstream keeps that style across
    /// following lines, so each non-empty line stays `Error` until the state
    /// is recreated or reset for an embedded-language boundary.
    pub erlang_unknown_carry: bool,
    /// VHDL: inside a `/* ... */` block comment that continues on this line.
    pub vhdl_block_comment: bool,
    /// Haskell: multi-line comment, pragma, mode and continuation state.
    pub haskell_state: HaskellLineState,
    /// Tcl: multi-line comment/quote/comment-box line state.
    pub tcl_line_state: TclLineState,
    /// Tcl: inside a `${...}` substitution brace carried across lines.
    pub tcl_sub_brace: bool,
    /// Tcl: command position is expected (`LS_COMMAND_EXPECTED`).
    pub tcl_command_expected: bool,
    /// Tcl: a `$...(...)` substitution continues on this line because
    /// LexTCL's `(` handler skipped the line-end character.
    pub tcl_in_substitution: bool,
    /// Tcl: `subParen` flag for a `$arr(idx)` substitution.
    pub tcl_sub_paren: bool,
    /// Verilog: inside a multi-line `(* ... *)` attribute.
    pub verilog_attribute: bool,
    /// Verilog: inside a `` `protected `` ... `` `endprotected `` region.
    pub verilog_protected: bool,
    /// Verilog: the next identifier follows a `.` operator (upstream `kwDot`),
    /// so it must not be classified as a keyword.
    pub verilog_after_dot: bool,
    /// Verilog: conditional-compilation stack and tracked `define` macros
    /// (upstream `trackPreprocessor` / `updatePreprocessor` state).
    pub verilog_pp_state: VerilogPreprocessorState,
    /// Verilog: the next line continues a preprocessor line ending in `\`.
    pub verilog_pp_continuation: bool,
    /// Verilog: active `input` / `output` / `inout` port declaration
    /// (`lexer.verilog.portstyling`).
    pub verilog_port_style: VerilogPortStyle,
    /// SQL: multi-line comment/string/quoted-identifier state carried across
    /// lines (`LexSQL`).
    pub sql_line_state: SqlLineState,
    /// Pascal: multi-line comment/directive/string state carried across lines
    /// (`LexPascal`).
    pub pascal_line_state: PascalLineState,
    /// Pascal: inside an `asm ... end` block (`stateInAsm`).
    pub pascal_in_asm: bool,
    /// Pascal: inside a `property` declaration with smart highlighting
    /// (`stateInProperty`).
    pub pascal_in_property: bool,
    /// Pascal: inside an `exports` clause with smart highlighting
    /// (`stateInExport`).
    pub pascal_in_export: bool,
    /// VB: inside a multi-line string carried across lines
    /// (`lexer.vb.strings.multiline`).
    pub vb_multiline_string: bool,
    /// CoffeeScript: multi-line lexer and interpolation state.
    pub coffeescript: CoffeeScriptState,
    /// Caml: open `(* ... *)` comment nesting depth (0 outside, 1 for the
    /// outer comment, higher for nested comments).
    pub caml_comment_depth: u32,
    /// Caml: inside a multi-line OCaml string literal.
    pub caml_in_string: bool,
    /// Caml: SML `\ ... \` whitespace escape carried across lines, with the
    /// outer literal kind whose style resumes after the closing `\`.
    pub caml_sml_white: Option<CamlWhiteOuter>,
    /// Rust: open `/* ... */` comment nesting depth (0 outside, 1 for the
    /// outer comment, higher for nested comments).
    pub rust_block_comment_depth: u32,
    /// Rust: whether the open block comment is a doc comment (`/**` / `/*!`).
    pub rust_block_comment_doc: bool,
    /// Rust: an unclosed string literal carried across lines.
    pub rust_string: Option<RustStringState>,
    /// Markdown: active fenced code block (` ``` ` / `~~~`), if any.
    pub markdown_fence: Option<MarkdownFenceState>,
    /// Markdown: active 4-space/tab indented code block carried across lines.
    pub markdown_indented_code: bool,
    /// Markdown: active multi-line HTML tag, if any.
    pub markdown_html_tag: Option<MarkdownHtmlTagState>,
    /// Markdown: inside a multi-line HTML comment (`<!-- ... -->`).
    pub markdown_html_comment: bool,
    /// Markdown: the previous line had non-whitespace content (used to tell
    /// Setext heading underlines from thematic breaks).
    pub markdown_prev_content: bool,
    /// Markdown: the previous line was paragraph content, so an indented
    /// code block must not interrupt it (CommonMark).
    pub markdown_prev_paragraph: bool,
    /// Markdown: whether the previous line was a block boundary or content
    /// line (explicit CommonMark boundary tracking for indented code).
    pub markdown_block_state: MarkdownBlockState,
    /// Markdown: active block quote nesting depth (`>` markers), 0 outside.
    pub markdown_quote_depth: usize,
    /// Markdown: content-column indentation of the active list item inside
    /// the current block quote, relative to the quote content start.
    pub markdown_quote_list_indent: Option<usize>,
    /// Markdown: stack of list content columns scoped to the current block
    /// quote, outermost first.
    pub markdown_quote_list_indent_stack: Vec<usize>,
    /// Markdown: content-column indentation of the active list item, if any.
    pub markdown_list_indent: Option<usize>,
    /// Markdown: stack of active list content columns, outermost first.
    pub markdown_list_indent_stack: Vec<usize>,
    /// User Defined Language: active delimiter group index + 1 (`1`..=`8`),
    /// `None` outside a delimiter.
    pub udl_delimiter: Option<u8>,
    /// User Defined Language: nested delimiter/comment stack, outermost first.
    /// Carries LexUser nesting state across lines.
    pub udl_frames: Vec<UdlNestedFrame>,
    /// User Defined Language: the first character of this line is escaped by
    /// an upstream `((EOL ...))` escape entry at the previous line end.
    pub udl_skip_next_char: bool,
    /// User Defined Language: a multi-part keyword or its prefix extension
    /// continues on the next line.
    pub(crate) udl_multipart_pending: Option<UdlMultipartPending>,
}

/// Pending state for a multi-part UDL keyword continued across a line break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UdlMultipartPending {
    /// Some parts matched at the end of the previous line; keep matching
    /// `candidates` (indices into the lexer's multi-part keyword list) at
    /// `next_part` on the following line.
    Parts {
        candidates: Vec<usize>,
        next_part: usize,
    },
    /// A prefix-enabled multi-part keyword completed at the end of the
    /// previous line and its following word may start on this line.
    PrefixWord { kind: TokenKind },
}

/// One active User Defined Language nesting frame (upstream LexUser state
/// stack entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UdlNestedFrame {
    /// Inside delimiter group `1`..=`8` (`entry` is the upstream open entry
    /// index used to select that entry's escape/close lists).
    Delimiter { group: u8, entry: usize },
    /// Inside a block comment.
    Comment,
    /// Inside a line comment (cleared at end of line unless continued).
    LineComment,
}

impl LexState {
    /// Clear sub-lexer state when entering or leaving an embedded language in
    /// markup, so stale string/comment/heredoc state cannot leak across tags.
    fn reset_embedded_code_state(&mut self) {
        self.in_block_comment = false;
        self.in_string = None;
        self.in_triple = false;
        self.in_f_string = false;
        self.heredoc = HeredocState::default();
        self.bash_heredoc_queue = HeredocQueue::default();
        self.perl_heredoc_queue = HeredocQueue::default();
        self.bash_arith_depth = 0;
        self.bash_expansion = BashExpansionState::default();
        self.bash_backtick_outer = BashBacktickOuter::None;
        self.bash_backtick_quote = None;
        self.bash_backtick_ansi_quote = false;
        self.in_long_bracket = 0;
        self.lua_string_ws = false;
        self.lua_doc_comment = false;
        self.in_verbatim = false;
        self.raw_hashes = None;
        self.raw_triple = false;
        self.comment_depth = 0;
        self.in_doc_comment = false;
        self.php_complex_depth = 0;
        self.php_complex_quote = None;
        self.r_raw = None;
        self.r_backtick = false;
        self.ruby_pending_name = None;
        self.css_blocks.clear();
        self.css_in_value = false;
        self.css_group_at_rule = false;
        self.css_at_prelude = false;
        self.css_paren_depth = 0;
        self.yaml_block_indent = None;
        self.yaml_flow_stack.clear();
        self.yaml_explicit_key = None;
        self.yaml_pending_value_indent = None;
        self.yaml_tentative_flow_key = false;
        self.yaml_string_is_value = false;
        self.yaml_lookahead_span = 0;
        self.toml_brace_depth = 0;
        self.toml_trim_indent = false;
        self.in_make_define = false;
        self.make_define_depth = 0;
        self.make_recipe_prefix = None;
        self.make_recipe_continue = false;
        self.make_variables = Arc::new(BTreeMap::new());
        self.make_define_stack.clear();
        self.make_define_continue = false;
        self.batch_continued_line = false;
        self.batch_set_assignment = false;
        self.cmake_bracket_comment = None;
        self.cmake_comment_continue = false;
        self.powershell_here_quote = None;
        self.perl_quote = None;
        self.perl_data_section = false;
        self.latex_math_mode = 0;
        self.latex_block_comment = false;
        self.latex_verbatim_env = false;
        self.latex_cmdopt = false;
        self.latex_lookahead_span = 0;
        self.matlab_comment_depth = 0;
        self.matlab_allow_end_op = 0;
        self.matlab_fold_level = 0;
        self.matlab_expecting_arguments_block = false;
        self.matlab_in_arguments_scope = false;
        self.matlab_in_class_scope = false;
        self.matlab_octave_string_continued = false;
        self.fortran_continued_line = false;
        self.fortran_string = None;
        self.erlang_quote = None;
        self.erlang_unknown_carry = false;
        self.vhdl_block_comment = false;
        self.haskell_state = HaskellLineState::default();
        self.tcl_line_state = TclLineState::Default;
        self.tcl_sub_brace = false;
        self.tcl_command_expected = false;
        self.tcl_in_substitution = false;
        self.tcl_sub_paren = false;
        self.verilog_attribute = false;
        self.verilog_protected = false;
        self.verilog_after_dot = false;
        self.verilog_pp_state = VerilogPreprocessorState::default();
        self.verilog_pp_continuation = false;
        self.verilog_port_style = VerilogPortStyle::Other;
        self.sql_line_state = SqlLineState::Default;
        self.pascal_line_state = PascalLineState::Default;
        self.pascal_in_asm = false;
        self.pascal_in_property = false;
        self.pascal_in_export = false;
        self.vb_multiline_string = false;
        self.coffeescript = CoffeeScriptState::default();
        self.caml_comment_depth = 0;
        self.caml_in_string = false;
        self.caml_sml_white = None;
        self.rust_block_comment_depth = 0;
        self.rust_block_comment_doc = false;
        self.rust_string = None;
        self.markdown_fence = None;
        self.markdown_indented_code = false;
        self.markdown_html_tag = None;
        self.markdown_html_comment = false;
        self.markdown_prev_content = false;
        self.markdown_prev_paragraph = false;
        self.markdown_block_state = MarkdownBlockState::Boundary;
        self.markdown_quote_depth = 0;
        self.markdown_quote_list_indent = None;
        self.markdown_quote_list_indent_stack.clear();
        self.markdown_list_indent = None;
        self.markdown_list_indent_stack.clear();
        self.udl_delimiter = None;
        self.udl_frames.clear();
        self.udl_skip_next_char = false;
        self.udl_multipart_pending = None;
    }
}

/// Which tokenizer family a language uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LexerKind {
    /// C / C++ / Java / JS / Rust / Go / CSS / …: `//`, `/* */`.
    CLike,
    /// Python: `#`, triple-quoted strings.
    Python,
    /// Shell: `#` comments.
    Hash,
    /// TOML: tables, keys, date/time literals, triple-quoted strings.
    Toml,
    /// Properties / INI: sections, key/assignment/value lines, comments.
    Props,
    /// Makefile: targets, variables, directives, recipe lines.
    Make,
    /// Batch: labels, commands, variables, operators, `REM` / `::` comments.
    Batch,
    /// CMake: commands, parameters, variables, quoted strings, comments.
    Cmake,
    /// HTML / XML: `<!-- -->` comments, tags.
    Markup,
    /// CSS: selectors, property/value declarations, at-rules.
    Css,
    /// Markdown.
    Markdown,
    /// YAML: keys, block scalars, anchors/aliases, document markers.
    Yaml,
    /// JSON / JSON5: property names, strings with escapes, JSON-LD keywords.
    Json,
    /// PowerShell: comments, here-strings, variables, cmdlets/keywords.
    PowerShell,
    /// Diff: file headers, hunk positions, added/deleted lines, comments.
    Diff,
    /// VB / VBScript: `'`/`Rem` comments, strings, dates, keywords, operators.
    Vb,
    /// LaTeX: commands, environments, math, verbatim, comments.
    Latex,
    /// MATLAB: `%` / `%{ ... %}` comments, transpose-aware strings, commands.
    Matlab,
    /// Fortran: free-form and fixed-form comments, strings, keywords, labels,
    /// operators, directives and continuation markers.
    Fortran,
    /// Lua: `--` / `--[[…]]` comments, long-bracket and quoted strings,
    /// numbers, dotted keyword chains, operators, labels and `goto` labels.
    Lua,
    /// Erlang: comments, atoms, variables, macros, records, numbers, strings,
    /// characters, directives and function/module/node names.
    Erlang,
    /// VHDL: `--` / `--!` / `/* ... */` comments, strings, character
    /// literals, based/suffixed numbers, keyword classes, extended
    /// identifiers and operators.
    Vhdl,
    /// Tcl: `#` comments, command-position keywords, variables, substitutions,
    /// braces, quoted strings, numbers and modifiers.
    Tcl,
    /// Verilog: `//` / `//!` / `/* */` comments, strings, based numbers,
    /// keywords/system tasks, compiler directives, attributes and operators.
    Verilog,
    /// SQL: `--` / `/* */` comments, quoted strings/identifiers, `q'...'`
    /// and dollar-quoted strings, numbers, keyword classes and operators.
    Sql,
    /// Pascal: `{ ... }` / `(* ... *)` / `//` comments, `{$...}`/`(*$...*)`
    /// directives, strings, characters, numbers, keywords, inline assembly
    /// and smart property/export highlighting (`LexPascal`).
    Pascal,
    /// CoffeeScript: `#` / `###` comments, strings, interpolation, regexes,
    /// keyword classes and `@` instance properties.
    CoffeeScript,
    /// Haskell: nested `{- -}` comments, pragmas, literals, keyword classes,
    /// module/import context styling, operators and CPP directives.
    Haskell,
    /// Caml (OCaml / Standard ML): nested `(* ... *)` comments, strings,
    /// character literals, tags, line directives, numbers, keyword classes
    /// and operators.
    Caml,
    /// Rust: nested `/* */` and `//` line/doc comments, lifetimes, macros,
    /// regular/byte/C strings, raw strings (`r#"…"#`), keyword classes and
    /// operators (`LexRust`).
    Rust,
}

static SQL_BACKSLASH_ESCAPE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

/// Configure whether SQL string literals treat backslash as an escape character.
pub fn set_sql_backslash_escape(enabled: bool) {
    SQL_BACKSLASH_ESCAPE.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn sql_backslash_escape_enabled() -> bool {
    SQL_BACKSLASH_ESCAPE.load(std::sync::atomic::Ordering::Relaxed)
}

static MATLAB_OCTAVE_MODE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Configure whether the MATLAB lexer uses Lexilla's Octave variant
/// (`ColouriseOctaveDoc` / `ColouriseMatlabOctaveDoc(..., false)`).
pub fn set_matlab_octave_mode(enabled: bool) {
    MATLAB_OCTAVE_MODE.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn matlab_octave_mode_enabled() -> bool {
    MATLAB_OCTAVE_MODE.load(std::sync::atomic::Ordering::Relaxed)
}

static VB_MULTILINE_STRINGS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Configure whether VB strings may continue across line ends
/// (`lexer.vb.strings.multiline`, upstream default off).
pub fn set_vb_multiline_strings(enabled: bool) {
    VB_MULTILINE_STRINGS.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn vb_multiline_strings_enabled() -> bool {
    VB_MULTILINE_STRINGS.load(std::sync::atomic::Ordering::Relaxed)
}

static PASCAL_SMART_HIGHLIGHTING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

/// Configure context-sensitive Pascal keyword highlighting for `property`
/// declarations and `exports` clauses
/// (`lexer.pascal.smart.highlighting`, upstream default on).
pub fn set_pascal_smart_highlighting(enabled: bool) {
    PASCAL_SMART_HIGHLIGHTING.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn pascal_smart_highlighting_enabled() -> bool {
    PASCAL_SMART_HIGHLIGHTING.load(std::sync::atomic::Ordering::Relaxed)
}

static HASKELL_ALLOW_HASH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static HASKELL_ALLOW_QUOTES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);
static HASKELL_ALLOW_QUESTIONMARK: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static HASKELL_IMPORT_SAFE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);
static HASKELL_CPP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Configure whether the Haskell lexer allows a trailing `#` on identifiers
/// and literals (`lexer.haskell.allow.hash`, GHC `MagicHash`, default on).
pub fn set_haskell_allow_hash(enabled: bool) {
    HASKELL_ALLOW_HASH.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn haskell_allow_hash_enabled() -> bool {
    HASKELL_ALLOW_HASH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Configure whether the Haskell lexer highlights Template Haskell name
/// quotations and promoted constructors (`lexer.haskell.allow.quotes`,
/// default on).
pub fn set_haskell_allow_quotes(enabled: bool) {
    HASKELL_ALLOW_QUOTES.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn haskell_allow_quotes_enabled() -> bool {
    HASKELL_ALLOW_QUOTES.load(std::sync::atomic::Ordering::Relaxed)
}

/// Configure whether `?` starts an implicit-parameter identifier
/// (`lexer.haskell.allow.questionmark`, default off).
pub fn set_haskell_allow_questionmark(enabled: bool) {
    HASKELL_ALLOW_QUESTIONMARK.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn haskell_allow_questionmark_enabled() -> bool {
    HASKELL_ALLOW_QUESTIONMARK.load(std::sync::atomic::Ordering::Relaxed)
}

/// Configure whether the `safe` keyword is highlighted inside imports
/// (`lexer.haskell.import.safe`, default on).
pub fn set_haskell_import_safe(enabled: bool) {
    HASKELL_IMPORT_SAFE.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn haskell_import_safe_enabled() -> bool {
    HASKELL_IMPORT_SAFE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Configure whether the Haskell lexer highlights C-preprocessor lines
/// (`lexer.haskell.cpp`, default on).
pub fn set_haskell_cpp(enabled: bool) {
    HASKELL_CPP.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn haskell_cpp_enabled() -> bool {
    HASKELL_CPP.load(std::sync::atomic::Ordering::Relaxed)
}

// Verilog preprocessor tracking/updating previously ran unconditionally.
// Keeping both true by default preserves that behaviour while exposing the
// upstream LexVerilog properties (`lexer.verilog.track.preprocessor` /
// `update.preprocessor`), which upstream defaults to false for backwards
// compatibility.
static VERILOG_TRACK_PREPROCESSOR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);
static VERILOG_UPDATE_PREPROCESSOR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);
static VERILOG_PORT_STYLING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static VERILOG_ALLUPPER_KEYWORDS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Configure whether the Verilog lexer tracks `` `ifdef `` / `` `else `` /
/// `` `endif `` conditional compilation (`lexer.verilog.track.preprocessor`).
pub fn set_verilog_track_preprocessor(enabled: bool) {
    VERILOG_TRACK_PREPROCESSOR.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn verilog_track_preprocessor_enabled() -> bool {
    VERILOG_TRACK_PREPROCESSOR.load(std::sync::atomic::Ordering::Relaxed)
}

/// Configure whether the Verilog lexer updates its macro table on `` `define ``
/// / `` `undef `` / `` `undefineall `` (`lexer.verilog.update.preprocessor`).
pub fn set_verilog_update_preprocessor(enabled: bool) {
    VERILOG_UPDATE_PREPROCESSOR.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn verilog_update_preprocessor_enabled() -> bool {
    VERILOG_UPDATE_PREPROCESSOR.load(std::sync::atomic::Ordering::Relaxed)
}

/// Configure whether the Verilog lexer styles `input` / `output` / `inout`
/// ports separately (`lexer.verilog.portstyling`).
pub fn set_verilog_port_styling(enabled: bool) {
    VERILOG_PORT_STYLING.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn verilog_port_styling_enabled() -> bool {
    VERILOG_PORT_STYLING.load(std::sync::atomic::Ordering::Relaxed)
}

/// Configure whether the Verilog lexer styles all-uppercase identifiers as
/// documentation keywords (`lexer.verilog.allupperkeywords`).
pub fn set_verilog_allupper_keywords(enabled: bool) {
    VERILOG_ALLUPPER_KEYWORDS.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn verilog_allupper_keywords_enabled() -> bool {
    VERILOG_ALLUPPER_KEYWORDS.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Debug, Clone, Default)]
struct UdlDelimiterEntryRule {
    open: Vec<String>,
    escape: Vec<String>,
    close: Vec<String>,
    open_at_eol: bool,
    escape_at_eol: bool,
    close_at_eol: bool,
}

#[derive(Debug, Clone, Default)]
struct UdlDelimiterRule {
    /// Per-open-entry rules aligned by upstream entry number.
    entries: Vec<UdlDelimiterEntryRule>,
    /// Upstream `WordsStyle` `nesting` bit mask for this delimiter style.
    nesting: u32,
}

impl UdlDelimiterRule {
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn entry(&self, index: usize) -> Option<&UdlDelimiterEntryRule> {
        self.entries.get(index).or_else(|| self.entries.first())
    }
}

#[derive(Debug, Clone, Default)]
struct UdlNumberRules {
    prefix1: Vec<String>,
    prefix2: Vec<String>,
    extras1: Vec<String>,
    extras2: Vec<String>,
    suffix1: Vec<String>,
    suffix2: Vec<String>,
    range: Vec<String>,
    decimal_separator: u8,
}

/// Accept both space-separated tokens (`2 3 4`) and a single packed token
/// (`234`) in number extras/suffix lists; upstream UDL files use either form.
fn expand_udl_number_tokens(tokens: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for token in tokens {
        if token.chars().count() > 1 {
            out.extend(token.chars().map(|ch| ch.to_string()));
        }
        out.push(token.clone());
    }
    out
}

impl UdlNumberRules {
    fn is_configured(&self) -> bool {
        self.decimal_separator != 0
            || !self.prefix1.is_empty()
            || !self.prefix2.is_empty()
            || !self.extras1.is_empty()
            || !self.extras2.is_empty()
            || !self.suffix1.is_empty()
            || !self.suffix2.is_empty()
            || !self.range.is_empty()
    }
}

/// Upstream LexUser nesting bit masks (`SCE_USER_MASK_NESTING_*`).
const UDL_MASK_DELIMITER1: u32 = 0x1;
const UDL_MASK_COMMENT: u32 = 0x100;
const UDL_MASK_COMMENT_LINE: u32 = 0x200;
const UDL_ALL_KEYWORDS_MASK: u32 = 0x0003_FC00;
const UDL_MASK_OPERATORS1: u32 = 0x100_0000;
const UDL_MASK_OPERATORS2: u32 = 0x200_0000;
const UDL_MASK_NUMBERS: u32 = 0x400_0000;

/// Nesting mask bit for keyword class `index` (`0` = Keywords1).
fn udl_keyword_mask(index: usize) -> u32 {
    0x400 << index
}

/// Nesting mask bit for delimiter group `index` (`0` = Delimiters1).
fn udl_delimiter_mask(index: usize) -> u32 {
    UDL_MASK_DELIMITER1 << index
}

#[derive(Debug, Clone)]
struct UdlMultipartKeyword {
    parts: Vec<String>,
    separators: Vec<crate::udl::UdlKeywordSeparator>,
    kind: TokenKind,
    keyword_index: usize,
}

#[derive(Debug, Clone)]
struct UdlLexerRules {
    /// Combined Operators1/Operators2 list used in normal UDL code.
    operators: Vec<String>,
    /// Operators1 list (upstream forward nesting mask `OPERATORS1`).
    operators1: Vec<String>,
    /// Operators2 list (upstream backward nesting mask `OPERATORS2`).
    operators2: Vec<String>,
    numbers: UdlNumberRules,
    delimiters: [UdlDelimiterRule; 8],
    keyword_prefix: [bool; 8],
    force_pure_lc: u8,
    multipart_keywords: Vec<UdlMultipartKeyword>,
    /// Upstream `WordsStyle` `nesting` masks for comments / line comments.
    comment_nesting: u32,
    line_comment_nesting: u32,
    /// Upstream `Comments` line continuation (`01`) literal markers.
    comment_line_continue: Vec<String>,
    /// Upstream `Comments` early line-comment close (`02`) literal markers.
    comment_line_close: Vec<String>,
}

fn expand_udl_comment_markers(raw: Option<String>) -> Vec<String> {
    let Some(text) = raw else {
        return Vec::new();
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let parts: Vec<String> = if let Some(inner) = trimmed
        .strip_prefix("((")
        .and_then(|rest| rest.strip_suffix("))"))
    {
        inner.split_whitespace().map(str::to_string).collect()
    } else {
        vec![trimmed.to_string()]
    };
    parts
        .into_iter()
        .filter(|token| !crate::udl::is_udl_eol_token(token))
        .collect()
}

impl UdlLexerRules {
    fn from_udl(udl: &crate::udl::UdlDef) -> Self {
        let specs = udl.delimiter_specs();
        let delimiters = std::array::from_fn(|index| UdlDelimiterRule {
            entries: specs[index]
                .entries
                .iter()
                .map(|entry| UdlDelimiterEntryRule {
                    open: entry.open.clone(),
                    escape: entry.escape.clone(),
                    close: entry.close.clone(),
                    open_at_eol: entry.open_at_eol,
                    escape_at_eol: entry.escape_at_eol,
                    close_at_eol: entry.close_at_eol,
                })
                .collect(),
            nesting: udl.style_nesting_mask(&format!("DELIMITERS{}", index + 1)),
        });
        let operators1 = udl.operators1();
        let operators2 = udl.operators2();
        let mut operators = operators1.clone();
        operators.extend(operators2.iter().cloned());
        Self {
            operators,
            operators1,
            operators2,
            numbers: UdlNumberRules {
                prefix1: udl.number_prefix1(),
                prefix2: udl.number_prefix2(),
                extras1: expand_udl_number_tokens(&udl.number_extras1()),
                extras2: expand_udl_number_tokens(&udl.number_extras2()),
                suffix1: expand_udl_number_tokens(&udl.number_suffix1()),
                suffix2: expand_udl_number_tokens(&udl.number_suffix2()),
                range: udl.number_range(),
                decimal_separator: udl.decimal_separator,
            },
            delimiters,
            keyword_prefix: udl.keyword_prefix,
            force_pure_lc: udl.force_pure_lc,
            multipart_keywords: Vec::new(),
            comment_nesting: udl.style_nesting_mask("COMMENTS"),
            line_comment_nesting: udl.style_nesting_mask("LINE COMMENTS"),
            comment_line_continue: udl
                .comment_line_continues()
                .into_iter()
                .flat_map(|marker| expand_udl_comment_markers(Some(marker)))
                .collect(),
            comment_line_close: udl
                .comment_line_closes()
                .into_iter()
                .flat_map(|marker| expand_udl_comment_markers(Some(marker)))
                .collect(),
        }
    }

    fn has_operators(&self) -> bool {
        !self.operators.is_empty()
    }
}

fn udl_keyword_kind(index: usize) -> TokenKind {
    match index {
        0 => TokenKind::Keyword,
        1 => TokenKind::Keyword2,
        2 => TokenKind::Type,
        3 => TokenKind::Type2,
        4 => TokenKind::Type3,
        5 => TokenKind::Type4,
        6 => TokenKind::Type5,
        _ => TokenKind::Type6,
    }
}

/// A configured lexer for one language.
pub struct Lexer {
    kind: LexerKind,
    keywords: HashSet<String>,
    keywords2: HashSet<String>,
    types: HashSet<String>,
    types2: HashSet<String>,
    types3: HashSet<String>,
    types4: HashSet<String>,
    types5: HashSet<String>,
    types6: HashSet<String>,
    types7: HashSet<String>,
    types8: HashSet<String>,
    preprocessor: HashSet<String>,
    comment_line: Option<String>,
    comment_start: Option<String>,
    comment_end: Option<String>,
    /// Whether `/…/` is a regular-expression literal (JS/TS/Ruby/Perl).
    slash_regex: bool,
    /// Whether `<<EOF … EOF` heredocs are recognised (Shell / Perl / Ruby).
    heredoc: bool,
    /// Whether `"""…"""` is a text block (Python / Java / Kotlin / …).
    triple_quote: bool,
    /// Whether `R"(…)"` raw strings are recognised (C++).
    cpp_raw_string: bool,
    /// Whether C# verbatim / interpolated strings are recognised (`cs`).
    csharp_strings: bool,
    /// Whether PHP heredocs (`<<<EOT`) are recognised (`php`).
    php_heredoc: bool,
    /// Whether Lua long strings (`[[…]]`) are recognised (`lua`).
    lua_long: bool,
    /// Whether SQL dollar-quoted strings (`$$…$$`, `$tag$…$tag$`) are
    /// recognised (`sql`).
    sql_dollar: bool,
    /// Whether backslash escapes quotes in SQL strings.
    sql_backslash_escape: bool,
    /// Whether VB strings continue across line ends (`lexer.vb.strings.multiline`).
    vb_multiline_strings: bool,
    /// Whether Pascal property/export keywords use contextual highlighting
    /// (`lexer.pascal.smart.highlighting`).
    pascal_smart_highlighting: bool,
    /// Whether Haskell identifiers/literals allow a trailing `#`
    /// (`lexer.haskell.allow.hash`).
    haskell_allow_hash: bool,
    /// Whether Haskell Template Haskell / DataKinds quotations are recognised
    /// (`lexer.haskell.allow.quotes`).
    haskell_allow_quotes: bool,
    /// Whether `?` starts an implicit-parameter identifier
    /// (`lexer.haskell.allow.questionmark`).
    haskell_allow_questionmark: bool,
    /// Whether the `safe` keyword is highlighted inside imports
    /// (`lexer.haskell.import.safe`).
    haskell_import_safe: bool,
    /// Whether Haskell C-preprocessor lines are highlighted
    /// (`lexer.haskell.cpp`).
    haskell_cpp: bool,
    /// Whether backtick raw strings (`` `…` ``) are recognised (Go / D).
    backtick_raw: bool,
    /// Whether Swift raw strings (`#"…"#`, `#"""…"""#`) are recognised.
    swift_raw: bool,
    /// Whether Ruby `%`-literals (`%w[…]`, `%q(…)`, `%r{…}`) are recognised.
    ruby_percent: bool,
    /// Whether Perl / Raku quote-like literals (`q{…}`, `qq{…}`, `m{…}`) are
    /// recognised (`perl` / `raku`).
    perl_quote: bool,
    /// Whether Haskell nested block comments (`{- … -}`) are recognised.
    haskell_comment: bool,
    /// Whether D nested block comments (`/+ … +/`) are recognised.
    d_nested_comment: bool,
    /// Whether Ruby `=begin … =end` embedded doc blocks are recognised.
    ruby_doc: bool,
    /// Whether keyword matching is case-insensitive (User Defined Language).
    case_ignored: bool,
    /// Whether Perl POD blocks (`=pod … =cut`) are recognised.
    perl_pod: bool,
    /// Whether D token strings (`q"(…)"`, `q"[…]") are recognised.
    d_token_string: bool,
    /// Whether backtick strings are JavaScript/TypeScript template literals.
    template_literal: bool,
    /// Dedicated CSS lexer for `<style>` content in markup documents.
    embedded_css: Option<Box<Lexer>>,
    /// Dedicated JavaScript lexer for `<script>` content in markup documents.
    embedded_js: Option<Box<Lexer>>,
    /// Dedicated PHP lexer for `<?php … ?>` content in markup documents.
    embedded_php: Option<Box<Lexer>>,
    /// Whether PHP-specific `#` comments and `$variables` are recognised.
    php_mode: bool,
    /// Keywords from `substyle1`..`substyle8`, indexed 0..8.
    substyles: [HashSet<String>; 8],
    /// Whether R-specific syntax (dot identifiers, raw strings, `%...%`
    /// infix operators, backtick identifiers) is recognised.
    r_mode: bool,
    /// Whether Ruby-specific syntax (names, symbols, variables, backticks) is
    /// recognised.
    ruby_mode: bool,
    /// Whether bash-specific syntax (parameters, dedicated heredoc styles,
    /// backtick command substitution) is recognised.
    bash_mode: bool,
    /// Whether Perl sigil variables (`$scalar`, `@array`, `%hash`, `*glob`)
    /// are recognised.
    perl_mode: bool,
    /// Whether JSON5 extensions (single-quoted strings and unquoted keys) are
    /// accepted by the JSON tokenizer.
    json5_mode: bool,
    /// Whether the Fortran lexer uses fixed-form columns (label 1-5,
    /// continuation 6, code 7-72, comment after 72).
    fixed_form: bool,
    /// Whether the MATLAB lexer uses Octave rules (`ColouriseOctaveDoc`).
    matlab_octave: bool,
    /// Verilog: track conditional compilation (`lexer.verilog.track.preprocessor`).
    verilog_track_preprocessor: bool,
    /// Verilog: update macro definitions (`lexer.verilog.update.preprocessor`).
    verilog_update_preprocessor: bool,
    /// Verilog: style `input` / `output` / `inout` ports
    /// (`lexer.verilog.portstyling`).
    verilog_port_styling: bool,
    /// Verilog: style all-uppercase identifiers as documentation keywords
    /// (`lexer.verilog.allupperkeywords`).
    verilog_allupper_keywords: bool,
    /// User Defined Language operators, numbers, delimiters and prefix flags.
    udl_rules: Option<Box<UdlLexerRules>>,
}

impl Lexer {
    /// Build a lexer for `language`, or `None` for plain text (no highlighting).
    pub fn for_language(language: Language) -> Option<Lexer> {
        let kind = lexer_kind(language)?;
        Self::build(language, kind, true)
    }

    /// Build the PHP code lexer (without HTML markup transitions), for PHP
    /// code snippets such as Markdown fences.
    pub fn for_php_code() -> Option<Lexer> {
        Lexer::build(Language::from_name("php"), LexerKind::CLike, false)
    }

    fn build(language: Language, kind: LexerKind, allow_embedded: bool) -> Option<Lexer> {
        let case_ignored = matches!(
            language.name(),
            "php" | "batch" | "vb" | "fortran" | "fortran77" | "vhdl" | "sql" | "pascal"
        );
        let mut keywords = HashSet::new();
        let mut keywords2 = HashSet::new();
        let mut types = HashSet::new();
        let mut types2 = HashSet::new();
        let mut types3 = HashSet::new();
        let mut types4 = HashSet::new();
        let mut types5 = HashSet::new();
        let mut types6 = HashSet::new();
        let mut types7 = HashSet::new();
        let mut types8 = HashSet::new();
        let mut substyles: [HashSet<String>; 8] = std::array::from_fn(|_| HashSet::new());
        for (class, words) in language.keywords() {
            let target = match class.as_str() {
                "instre1" => &mut keywords,
                "instre2" => &mut keywords2,
                "type1" => &mut types,
                "type2" => &mut types2,
                "type3" => &mut types3,
                "type4" => &mut types4,
                "type5" => &mut types5,
                "type6" => &mut types6,
                "type7" => &mut types7,
                "type8" => &mut types8,
                "substyle1" => &mut substyles[0],
                "substyle2" => &mut substyles[1],
                "substyle3" => &mut substyles[2],
                "substyle4" => &mut substyles[3],
                "substyle5" => &mut substyles[4],
                "substyle6" => &mut substyles[5],
                "substyle7" => &mut substyles[6],
                "substyle8" => &mut substyles[7],
                _ => continue,
            };
            for word in words.split_whitespace() {
                let word = if case_ignored {
                    word.to_ascii_lowercase()
                } else {
                    word.to_string()
                };
                target.insert(word);
            }
        }
        if language.name() == "json5" {
            for (class, words) in Language::from_name("json").keywords() {
                let target = match class.as_str() {
                    "instre1" => &mut keywords,
                    "instre2" => &mut keywords2,
                    _ => continue,
                };
                for word in words.split_whitespace() {
                    target.insert(word.to_string());
                }
            }
        }
        let embedded_css = if allow_embedded && kind == LexerKind::Markup {
            Lexer::for_language(Language::from_name("css")).map(Box::new)
        } else {
            None
        };
        let embedded_js = if allow_embedded && kind == LexerKind::Markup {
            Lexer::for_language(Language::from_name("javascript.js")).map(Box::new)
        } else {
            None
        };
        let embedded_php = if allow_embedded && kind == LexerKind::Markup {
            // The `php` document language uses Markup transitions; the
            // sub-lexer for `<?php … ?>` content is always C-like code.
            Lexer::build(Language::from_name("php"), LexerKind::CLike, false).map(Box::new)
        } else {
            None
        };
        Some(Lexer {
            kind,
            keywords,
            keywords2,
            types,
            types2,
            types3,
            types4,
            types5,
            types6,
            types7,
            types8,
            preprocessor: HashSet::new(),
            comment_line: language.comment_line().map(str::to_string),
            comment_start: language.comment_start().map(str::to_string),
            comment_end: language.comment_end().map(str::to_string),
            slash_regex: language.name().starts_with("javascript")
                || language.name().starts_with("typescript")
                || language.name().starts_with("ruby")
                || language.name().starts_with("perl"),
            heredoc: matches!(language.lexer(), "bash" | "perl" | "ruby"),
            triple_quote: {
                let name = language.name();
                name.starts_with("python")
                    || name.starts_with("java")
                    || name.starts_with("kotlin")
                    || name.starts_with("scala")
                    || name.starts_with("groovy")
                    || name.starts_with("cython")
                    || name.starts_with("cs")
                    || name.starts_with("swift")
                    || name.starts_with("gdscript")
                    || name.starts_with("nim")
            },
            cpp_raw_string: language.name() == "cpp",
            csharp_strings: language.name() == "cs",
            php_heredoc: language.name() == "php",
            lua_long: language.name().starts_with("lua"),
            sql_dollar: language.name().starts_with("sql") || language.name() == "mssql",
            sql_backslash_escape: sql_backslash_escape_enabled(),
            vb_multiline_strings: vb_multiline_strings_enabled(),
            pascal_smart_highlighting: pascal_smart_highlighting_enabled(),
            haskell_allow_hash: language.name() == "haskell" && haskell_allow_hash_enabled(),
            haskell_allow_quotes: language.name() == "haskell" && haskell_allow_quotes_enabled(),
            haskell_allow_questionmark: language.name() == "haskell"
                && haskell_allow_questionmark_enabled(),
            haskell_import_safe: language.name() == "haskell" && haskell_import_safe_enabled(),
            haskell_cpp: language.name() == "haskell" && haskell_cpp_enabled(),
            backtick_raw: matches!(
                language.name(),
                "go" | "d" | "javascript" | "typescript" | "javascript.js" | "php"
            ),
            swift_raw: language.name() == "swift",
            ruby_percent: language.name() == "ruby",
            perl_quote: matches!(language.name(), "perl" | "raku"),
            haskell_comment: language.name() == "haskell",
            d_nested_comment: language.name() == "d",
            ruby_doc: language.name() == "ruby",
            perl_pod: language.name() == "perl",
            d_token_string: language.name() == "d",
            template_literal: language.name().starts_with("javascript")
                || language.name().starts_with("typescript"),
            case_ignored,
            embedded_css,
            embedded_js,
            embedded_php,
            php_mode: language.name() == "php" && kind == LexerKind::CLike,
            substyles,
            r_mode: language.name() == "r",
            ruby_mode: language.name() == "ruby",
            bash_mode: language.lexer() == "bash" || language.name() == "bash",
            perl_mode: language.name() == "perl",
            json5_mode: language.name() == "json5",
            fixed_form: language.name() == "fortran77",
            matlab_octave: language.name() == "matlab" && matlab_octave_mode_enabled(),
            verilog_track_preprocessor: language.name() == "verilog"
                && verilog_track_preprocessor_enabled(),
            verilog_update_preprocessor: language.name() == "verilog"
                && verilog_update_preprocessor_enabled(),
            verilog_port_styling: language.name() == "verilog" && verilog_port_styling_enabled(),
            verilog_allupper_keywords: language.name() == "verilog"
                && verilog_allupper_keywords_enabled(),
            udl_rules: None,
        })
    }

    /// All words known to the lexer (keywords and type keywords), for
    /// autocomplete.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.keywords
            .iter()
            .chain(self.keywords2.iter())
            .chain(self.types.iter())
            .chain(self.types2.iter())
            .chain(self.types3.iter())
            .chain(self.types4.iter())
            .chain(self.types5.iter())
            .chain(self.types6.iter())
            .chain(self.types7.iter())
            .chain(self.types8.iter())
            .map(String::as_str)
    }

    /// Whether a UDL line comment may start at `pos` under `forcePureLC`.
    fn udl_line_comment_allowed(&self, chars: &[char], pos: usize) -> bool {
        let Some(rules) = self.udl_rules.as_deref() else {
            return true;
        };
        match rules.force_pure_lc {
            1 => pos == 0,
            2 => chars[..pos].iter().all(|ch| is_udl_whitespace(*ch)),
            _ => true,
        }
    }

    /// Prefix-keyword match for UDL classes with `<Prefix KeywordsN="yes">`.
    fn udl_prefix_keyword_kind(&self, word: &str) -> Option<TokenKind> {
        let rules = self.udl_rules.as_deref()?;
        let lookup = if self.case_ignored {
            word.to_ascii_lowercase()
        } else {
            word.to_string()
        };
        let sets = [
            &self.keywords,
            &self.keywords2,
            &self.types,
            &self.types2,
            &self.types3,
            &self.types4,
            &self.types5,
            &self.types6,
        ];
        for (index, set) in sets.iter().enumerate() {
            if !rules.keyword_prefix[index] {
                continue;
            }
            if set
                .iter()
                .any(|keyword| lookup.starts_with(keyword.as_str()))
            {
                return Some(match index {
                    0 => TokenKind::Keyword,
                    1 => TokenKind::Keyword2,
                    2 => TokenKind::Type,
                    3 => TokenKind::Type2,
                    4 => TokenKind::Type3,
                    5 => TokenKind::Type4,
                    6 => TokenKind::Type5,
                    _ => TokenKind::Type6,
                });
            }
        }
        None
    }

    /// Build a lexer from a User Defined Language (UDL) definition.
    pub fn for_udl(udl: &crate::udl::UdlDef) -> Lexer {
        let case_ignored = udl.case_ignored;
        let mut keyword_sets: [HashSet<String>; 8] = std::array::from_fn(|_| HashSet::new());
        let mut multipart_keywords = Vec::new();
        for (class, words) in udl.keyword_classes() {
            let lower = class.to_ascii_lowercase();
            let Some(rest) = lower.strip_prefix("keywords") else {
                continue;
            };
            let Ok(index) = rest.parse::<usize>() else {
                continue;
            };
            if !(1..=8).contains(&index) {
                continue;
            }
            for pattern in crate::udl::parse_udl_keyword_patterns(&words) {
                if pattern.is_multipart() {
                    multipart_keywords.push(UdlMultipartKeyword {
                        parts: pattern.parts,
                        separators: pattern.separators,
                        kind: udl_keyword_kind(index - 1),
                        keyword_index: index - 1,
                    });
                } else if let Some(word) = pattern.parts.first() {
                    let word = if case_ignored {
                        word.to_ascii_lowercase()
                    } else {
                        word.clone()
                    };
                    keyword_sets[index - 1].insert(word);
                }
            }
        }
        let [
            keywords,
            keywords2,
            types,
            types2,
            types3,
            types4,
            types5,
            types6,
        ] = keyword_sets;
        let mut udl_rules = UdlLexerRules::from_udl(udl);
        udl_rules.multipart_keywords = multipart_keywords;
        Lexer {
            kind: LexerKind::CLike,
            keywords,
            keywords2,
            types,
            types2,
            types3,
            types4,
            types5,
            types6,
            types7: HashSet::new(),
            types8: HashSet::new(),
            preprocessor: HashSet::new(),
            comment_line: udl.comment_line(),
            comment_start: udl.comment_start(),
            comment_end: udl.comment_end(),
            slash_regex: false,
            heredoc: false,
            triple_quote: false,
            cpp_raw_string: false,
            csharp_strings: false,
            php_heredoc: false,
            lua_long: false,
            sql_dollar: false,
            sql_backslash_escape: true,
            vb_multiline_strings: false,
            pascal_smart_highlighting: false,
            haskell_allow_hash: false,
            haskell_allow_quotes: false,
            haskell_allow_questionmark: false,
            haskell_import_safe: false,
            haskell_cpp: false,
            backtick_raw: false,
            swift_raw: false,
            ruby_percent: false,
            perl_quote: false,
            haskell_comment: false,
            d_nested_comment: false,
            ruby_doc: false,
            perl_pod: false,
            d_token_string: false,
            template_literal: false,
            case_ignored,
            embedded_css: None,
            embedded_js: None,
            embedded_php: None,
            php_mode: false,
            substyles: std::array::from_fn(|_| HashSet::new()),
            r_mode: false,
            ruby_mode: false,
            bash_mode: false,
            perl_mode: false,
            json5_mode: false,
            fixed_form: false,
            matlab_octave: false,
            verilog_track_preprocessor: false,
            verilog_update_preprocessor: false,
            verilog_port_styling: false,
            verilog_allupper_keywords: false,
            udl_rules: Some(Box::new(udl_rules)),
        }
    }

    /// Tokenize one line (without its newline). `state` is the state at the
    /// start of the line; the returned state applies to the next line.
    pub fn tokenize_line(&self, line: &str, state: LexState) -> (Vec<Token>, LexState) {
        match self.kind {
            LexerKind::Markdown => self.tokenize_markdown(line, state),
            LexerKind::Markup => self.tokenize_markup(line, state),
            LexerKind::Css => self.tokenize_css(line, state),
            LexerKind::Yaml => self.tokenize_yaml(line, state),
            LexerKind::Json => self.tokenize_json(line, state),
            LexerKind::Toml => self.tokenize_toml(line, state),
            LexerKind::Props => self.tokenize_props(line, state),
            LexerKind::Make => self.tokenize_make(line, state),
            LexerKind::Batch => self.tokenize_batch(line, state),
            LexerKind::Cmake => self.tokenize_cmake(line, state),
            LexerKind::PowerShell => self.tokenize_powershell(line, state),
            LexerKind::Diff => self.tokenize_diff(line, state),
            LexerKind::Vb => self.tokenize_vb(line, state),
            LexerKind::Latex => self.tokenize_latex(line, state, None),
            LexerKind::Matlab => self.tokenize_matlab(line, state),
            LexerKind::Fortran => self.tokenize_fortran(line, state),
            LexerKind::Lua => self.tokenize_lua(line, state),
            LexerKind::Erlang => self.tokenize_erlang(line, state),
            LexerKind::Vhdl => self.tokenize_vhdl(line, state),
            LexerKind::Tcl => self.tokenize_tcl(line, state),
            LexerKind::Verilog => self.tokenize_verilog(line, state),
            LexerKind::Sql => self.tokenize_sql(line, state),
            LexerKind::Pascal => self.tokenize_pascal(line, state),
            LexerKind::CoffeeScript => self.tokenize_coffeescript(line, state),
            LexerKind::Haskell => self.tokenize_haskell(line, state),
            LexerKind::Caml => self.tokenize_caml(line, state),
            LexerKind::Rust => self.tokenize_rust(line, state),
            _ => self.tokenize_code(line, state),
        }
    }

    /// Tokenize one line while consulting following lines for constructs
    /// whose styling depends on future text (LaTeX command optional arguments,
    /// mirroring Lexilla's document-wide `latexIsCmdOpt`, and YAML block-level
    /// multi-line flow sequences whose key/value role depends on the closing
    /// line's `:` separator).
    ///
    /// `lookahead(offset)` returns the text of the `offset`-th line after
    /// `line` (0 is the next line), without line terminators, or `None` when
    /// that line does not exist. For lexers without lookahead-dependent
    /// constructs this is identical to [`Self::tokenize_line`]. The returned
    /// [`LexState::latex_lookahead_span`] / [`LexState::yaml_lookahead_span`]
    /// record how many following lines influenced the result.
    pub fn tokenize_line_with_lookahead<F>(
        &self,
        line: &str,
        state: LexState,
        mut lookahead: F,
    ) -> (Vec<Token>, LexState)
    where
        F: FnMut(usize) -> Option<String>,
    {
        match self.kind {
            LexerKind::Latex => self.tokenize_latex(line, state, Some(&mut lookahead)),
            LexerKind::Yaml => self.tokenize_yaml_line(line, state, Some(&mut lookahead)),
            _ => self.tokenize_line(line, state),
        }
    }
}
/// special cases (Python, Markdown, comment-less data formats).
fn lexer_kind(language: Language) -> Option<LexerKind> {
    let name = language.name();
    // Language-specific overrides take priority.
    if let Some(kind) = langs::explicit_kind(name) {
        return Some(kind);
    }
    if let Some(start) = language.comment_start() {
        if start.starts_with("<!--") {
            return Some(LexerKind::Markup);
        }
        // C-like block comments and their relatives.
        for prefix in ["/*", "{-", "(*", "--[[", "{"] {
            if start.starts_with(prefix) {
                return Some(LexerKind::CLike);
            }
        }
    }
    if let Some(line) = language.comment_line() {
        if line.starts_with("//") {
            return Some(LexerKind::CLike);
        }
        // Non-`//` line comments: use CLike for languages whose
        // string/number conventions match C-like.
        if langs::is_cl_like_override(name) {
            return Some(LexerKind::CLike);
        }
        return Some(LexerKind::Hash);
    }
    // No comment syntax: still tokenize for known data formats and
    // registered comment-less languages.
    if langs::is_no_comment_but_highlight(name) || matches!(name, "xml" | "html") {
        return Some(LexerKind::CLike);
    }
    None
}

/// Whether the identifier at `start` follows a `.` method separator
/// (skipping spaces/tabs, matching LexRuby's `followsDot`).
fn ruby_follows_dot(chars: &[char], start: usize) -> bool {
    let mut k = start;
    while k > 0 {
        let ch = chars[k - 1];
        if ch == ' ' || ch == '\t' {
            k -= 1;
        } else {
            return ch == '.';
        }
    }
    false
}

/// Whether `word` is an R dot-dot-dot identifier (`...`, `..1`, ...).
fn is_r_dot_identifier(word: &str) -> bool {
    word == "..."
        || (word.len() > 2
            && word.starts_with("..")
            && word[2..].bytes().all(|b| b.is_ascii_digit()))
}

/// Parse an R raw string opener at `quote_index` (the quote after `r`/`R`).
/// Returns `(closing_delimiter, dash_count, content_start)`.
fn scan_r_raw_opener(chars: &[char], quote_index: usize) -> Option<(char, usize, usize)> {
    let mut j = quote_index + 1;
    let mut dashes = 0usize;
    while chars.get(j) == Some(&'-') {
        dashes += 1;
        j += 1;
    }
    let close = match chars.get(j) {
        Some('(') => ')',
        Some('[') => ']',
        Some('{') => '}',
        _ => return None,
    };
    Some((close, dashes, j + 1))
}

/// Find the close of an R raw string from `start`.
fn find_r_raw_close(
    chars: &[char],
    start: usize,
    quote: char,
    close: char,
    dashes: usize,
) -> Option<usize> {
    let n = chars.len();
    let mut j = start;
    while j < n {
        if chars[j] == close {
            let mut k = j + 1;
            let mut seen = 0usize;
            while k < n && seen < dashes && chars[k] == '-' {
                seen += 1;
                k += 1;
            }
            if seen == dashes && chars.get(k) == Some(&quote) {
                return Some(k + 1);
            }
        }
        j += 1;
    }
    None
}

/// Scan a C++ raw string literal starting at the `"` after `R`. Returns the
/// end index, or `None` when it is malformed or unterminated.
fn scan_cpp_raw(chars: &[char], quote: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = quote + 1;
    let delim_start = j;
    while j < n && chars[j] != '(' {
        j += 1;
    }
    if j >= n {
        return None;
    }
    let delim: Vec<char> = chars[delim_start..j].to_vec();
    if delim.len() > 16 || !delim.iter().all(|c| c.is_ascii_alphanumeric() || *c == '_') {
        return None;
    }
    j += 1;
    while j < n {
        if chars[j] == ')' {
            let after = j + 1;
            if after + delim.len() < n
                && chars[after..after + delim.len()] == delim[..]
                && chars[after + delim.len()] == '"'
            {
                return Some(after + delim.len() + 1);
            }
        }
        j += 1;
    }
    None
}

/// Scan a C# verbatim string starting at the opening `"` (`""` is an escaped
/// quote, backslashes are literal). Returns the end index, or `None` when the
/// line ends before the closing quote.
/// Scan a C# verbatim string body from `start` (just past the opening quote).
/// `""` is an escaped quote; backslashes are literal. Returns `(end, closed)`.
fn scan_verbatim_body(chars: &[char], start: usize) -> (usize, bool) {
    let n = chars.len();
    let mut j = start;
    while j < n {
        if chars[j] == '"' {
            if j + 1 < n && chars[j + 1] == '"' {
                j += 2;
                continue;
            }
            return (j + 1, true);
        }
        j += 1;
    }
    (n, false)
}

/// Parse a Lua long-bracket opener at `i` (`[[`, `[=[`, `[==[`, …). Returns
/// `(level, body_start)` where level is the number of `=` signs plus one.
fn scan_long_bracket_open(chars: &[char], i: usize) -> Option<(u8, usize)> {
    let n = chars.len();
    let mut j = i + 1;
    let mut eq = 0u8;
    while j < n && chars[j] == '=' {
        eq = eq.saturating_add(1);
        if eq > 254 {
            return None;
        }
        j += 1;
    }
    if j < n && chars[j] == '[' {
        Some((eq + 1, j + 1))
    } else {
        None
    }
}

/// Find the close of a Lua long string (`]` + (level-1) `=` + `]`) from `from`.
fn find_long_bracket_close(chars: &[char], from: usize, level: u8) -> Option<usize> {
    let n = chars.len();
    let eq = (level - 1) as usize;
    let mut j = from;
    while j < n {
        if chars[j] == ']' {
            let mut k = j + 1;
            let mut seen = 0usize;
            while k < n && chars[k] == '=' && seen < eq {
                seen += 1;
                k += 1;
            }
            if seen == eq && k < n && chars[k] == ']' {
                return Some(k + 1);
            }
        }
        j += 1;
    }
    None
}

/// Outcome of scanning a Lua quoted string segment on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LuaStringOutcome {
    /// The closing quote was consumed.
    Closed,
    /// A backslash line continuation or `\z` whitespace run carries the
    /// string to the next line.
    Continued,
    /// The line ended with no closing quote or continuation (`STRING EOL`).
    Eol,
}

fn is_lua_word_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || !ch.is_ascii()
}

fn is_lua_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || !ch.is_ascii()
}

fn is_lua_number_char(ch: char) -> bool {
    ch.is_ascii_digit()
        || matches!(
            ch,
            '.' | '-' | '+' | 'a'..='f' | 'A'..='F' | 'p' | 'P'
        )
}

fn is_lua_exponent_char(ch: char) -> bool {
    matches!(ch, 'e' | 'E' | 'p' | 'P')
}

fn is_lua_space(ch: char) -> bool {
    ch == ' ' || ('\t'..='\r').contains(&ch)
}

fn is_lua_operator(ch: char) -> bool {
    "*/-+()={}~[];<>,.^%:#&|".contains(ch)
}

/// Scan a Lua quoted string body from `from`, stopping at `quote`,
/// backslash-newline continuation, a `\z` whitespace run reaching end of
/// line, or an unclosed end of line.
fn scan_lua_quoted_string(
    chars: &[char],
    from: usize,
    quote: char,
    mut ws: bool,
) -> (usize, LuaStringOutcome, bool) {
    let n = chars.len();
    let mut j = from;
    while j < n {
        let ch = chars[j];
        if ch == '\\' && (j + 1 == n || matches!(chars[j + 1], '\r' | '\n')) {
            return (n, LuaStringOutcome::Continued, ws);
        }
        if ws {
            if is_lua_space(ch) {
                j += 1;
                continue;
            }
            ws = false;
        }
        if ch == '\\' {
            let Some(&next) = chars.get(j + 1) else {
                return (n, LuaStringOutcome::Continued, ws);
            };
            if matches!(next, '"' | '\'' | '\\') {
                j += 2;
            } else if next == 'z' {
                j += 2;
                ws = true;
            } else {
                j += 1;
            }
        } else if ch == quote {
            return (j + 1, LuaStringOutcome::Closed, false);
        } else {
            j += 1;
        }
    }
    if ws {
        (n, LuaStringOutcome::Continued, true)
    } else {
        (n, LuaStringOutcome::Eol, false)
    }
}

/// Scan a SQL dollar-quoted string at `i` (`$$…$$` or `$tag$…$tag$`).
/// Returns the end index, or `None` when it is unterminated on this line.
fn scan_dollar_quote(chars: &[char], i: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = i + 1;
    while j < n && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
        j += 1;
    }
    if j >= n || chars[j] != '$' {
        return None;
    }
    let tag: Vec<char> = chars[i..=j].to_vec();
    let body = j + 1;
    let mut k = body;
    while k + tag.len() <= n {
        if chars[k..k + tag.len()] == tag[..] {
            return Some(k + tag.len());
        }
        k += 1;
    }
    None
}

/// Scan a delimited literal body starting at `start` (just past the opening
/// delimiter `open`). Bracket delimiters nest; other delimiters match
/// themselves. Returns the index just past the closing delimiter, or `None`
/// when it is unterminated on this line.
fn scan_delimited(chars: &[char], start: usize, open: char) -> Option<usize> {
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        c => c,
    };
    let nested = matches!(open, '(' | '[' | '{' | '<');
    let n = chars.len();
    let mut depth = 1usize;
    let mut j = start;
    let mut escaped = false;
    while j < n {
        let c = chars[j];
        if escaped {
            escaped = false;
            j += 1;
            continue;
        }
        if c == '\\' {
            escaped = true;
            j += 1;
            continue;
        }
        if nested && c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(j + 1);
            }
        }
        j += 1;
    }
    None
}

/// Scan a Swift raw string opener at `i` (the first `#`). Returns
/// `(end, closed, hashes, triple)`.
fn scan_swift_raw(chars: &[char], i: usize) -> Option<(usize, bool, u8, bool)> {
    let n = chars.len();
    let mut j = i;
    let mut hashes = 0u8;
    while j < n && chars[j] == '#' {
        hashes = hashes.saturating_add(1);
        j += 1;
    }
    if j >= n || chars[j] != '"' {
        return None;
    }
    let triple = starts_with(chars, j, "\"\"\"");
    let body = if triple { j + 3 } else { j + 1 };
    match find_raw_close(chars, body, hashes, triple) {
        Some(end) => Some((end, true, hashes, triple)),
        None => Some((n, false, hashes, triple)),
    }
}

/// Scan a D token string body starting at the delimiter char (just after
/// `q"`). Returns the end index (past the closing `"`) when the string
/// closes on this line. Bracket delimiters nest; alphabetic delimiters
/// (the multi-line heredoc form) are not handled here.
fn scan_d_token_string(chars: &[char], delim_at: usize) -> Option<usize> {
    let n = chars.len();
    let open = *chars.get(delim_at)?;
    if open.is_alphanumeric() || open == '"' {
        return None;
    }
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        _ => open,
    };
    let nested = matches!(open, '(' | '[' | '{' | '<');
    let mut k = delim_at + 1;
    let mut depth = 1u32;
    while k < n {
        let c = chars[k];
        if nested && c == open {
            depth += 1;
            k += 1;
        } else if c == close {
            depth -= 1;
            k += 1;
            if depth == 0 {
                return (chars.get(k) == Some(&'"')).then_some(k + 1);
            }
        } else {
            k += 1;
        }
    }
    None
}

/// Find the close of a raw string from `start`: `"` (or `"""` when
/// `triple`) followed by `hashes` `#`.
fn find_raw_close(chars: &[char], start: usize, hashes: u8, triple: bool) -> Option<usize> {
    let n = chars.len();
    let mut k = start;
    while k < n {
        if chars[k] == '"' {
            let quote_len = if triple {
                if !starts_with(chars, k, "\"\"\"") {
                    k += 1;
                    continue;
                }
                3
            } else {
                1
            };
            let mut m = k + quote_len;
            let mut seen = 0u8;
            while m < n && seen < hashes && chars[m] == '#' {
                seen += 1;
                m += 1;
            }
            if seen == hashes {
                return Some(m);
            }
        }
        k += 1;
    }
    None
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_operator(c: char) -> bool {
    matches!(
        c,
        '+' | '-'
            | '*'
            | '/'
            | '%'
            | '='
            | '!'
            | '<'
            | '>'
            | '&'
            | '|'
            | '^'
            | '~'
            | '?'
            | ':'
            | '.'
            | ','
            | ';'
            | '('
            | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | '@'
            | '$'
            | '\\'
    )
}

fn starts_with(chars: &[char], at: usize, needle: &str) -> bool {
    let needle: Vec<char> = needle.chars().collect();
    !needle.is_empty() && chars[at..].starts_with(&needle)
}

fn starts_with_ascii_case_insensitive(chars: &[char], at: usize, needle: &str) -> bool {
    let needle: Vec<char> = needle.chars().collect();
    chars.get(at..at + needle.len()).is_some_and(|slice| {
        slice
            .iter()
            .zip(&needle)
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
    })
}

fn find_seq_ascii_case_insensitive(chars: &[char], from: usize, needle: &str) -> Option<usize> {
    let needle: Vec<char> = needle.chars().collect();
    if needle.is_empty() {
        return Some(from);
    }
    if from + needle.len() > chars.len() {
        return None;
    }
    (from..=chars.len() - needle.len()).find(|&pos| {
        chars[pos..pos + needle.len()]
            .iter()
            .zip(&needle)
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
    })
}

fn find_seq(chars: &[char], from: usize, needle: &str) -> Option<usize> {
    let needle: Vec<char> = needle.chars().collect();
    if needle.is_empty() || from >= chars.len() {
        return None;
    }
    (from..=chars.len().saturating_sub(needle.len())).find(|&i| chars[i..].starts_with(&needle))
}
