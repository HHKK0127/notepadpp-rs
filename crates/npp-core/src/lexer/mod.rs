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

use std::collections::HashSet;

use crate::language::Language;
pub mod langs;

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
    /// A numeric literal.
    Number,
    /// A string literal.
    String,
    /// A long-bracket string literal (Lua `[[…]]` / `[=[…]=]`, `LITERAL STRING`).
    LiteralString,
    /// A secondary string style (Fortran double-quoted `STRING2`).
    String2,
    /// A JSON/JSON5 property name string (`"key"` followed by `:`).
    PropertyName,
    /// An escape sequence inside a JSON string (`\"`, `\n`, `\uXXXX`).
    EscapeSequence,
    /// An unterminated JSON string literal (`STRING EOL`).
    StringEol,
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
    /// An operator or delimiter.
    Operator,
    /// A Fortran dot operator (`.and.`, `.or.`, `.eq.`, `OPERATOR2`).
    Operator2,
    /// A Fortran continuation marker (`&` or fixed-form column 6).
    Continuation,
    /// A block comment.
    Comment,
    /// A line comment.
    CommentLine,
    /// A VHDL `--!` line comment (`COMMENT LINE BANG`).
    CommentLineBang,
    /// A documentation comment.
    CommentDoc,
    /// A regular-expression literal (JavaScript / TypeScript).
    Regex,
    /// A function name (PowerShell `FUNCTION` word list).
    Function,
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
    /// A Perl scalar variable (`$name`, `$_`, `$1`, `$Foo::Bar`).
    PerlScalar,
    /// A Perl array variable (`@name`, `@_`).
    PerlArray,
    /// A Perl hash variable (`%name`, `%ENV`).
    PerlHash,
    /// A Perl symbol table / typeglob (`*glob`, `*STDOUT`).
    PerlSymbolTable,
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
    /// A PowerShell comment-based help keyword (`.SYNOPSIS`).
    CommentDocKeyword,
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
                "KEYWORDS 2",
                "MATH INSTRUCTION",
                "BUILTINS",
                "INSTRUCTION WORD 2",
                "BASE PKG FUNCTION",
                "KEYWORD 2",
                "KEYWORD",
                "KEYWORDS",
                "CMDLET",
            ],
            TokenKind::Type => &[
                "TYPE WORD",
                "TYPES",
                "TYPE",
                "KEYWORDS",
                "REC PKG FUNCTION",
                "ALIAS",
            ],
            TokenKind::Type2 => &[
                "DIRECTIVE",
                "KEYWORDS 3",
                "TYPE WORD 2",
                "KEYWORD 3",
                "TYPE WORD",
                "KEYWORDS",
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
            TokenKind::Number => &["NUMBER", "NUMBERS"],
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
            TokenKind::PropertyName => &["PROPERTY NAME"],
            TokenKind::EscapeSequence => &["ESCAPE SEQUENCE"],
            TokenKind::StringEol => &["STRING EOL"],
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
            TokenKind::Operator => &["OPERATOR", "OPERATORS", "DELIMITER", "SYMBOLS"],
            TokenKind::Operator2 => &["OPERATOR2", "OPERATOR"],
            TokenKind::Continuation => &["CONTINUATION"],
            TokenKind::Comment => &[
                "COMMENT",
                "COMMENT BLOCK",
                "BLOCK COMMENT",
                "DEFAULT COMMENT",
            ],
            TokenKind::CommentLine => &["COMMENT LINE", "LINE COMMENT", "COMMENT"],
            TokenKind::CommentLineBang => &["COMMENT LINE BANG", "COMMENT"],
            TokenKind::CommentDoc => &["COMMENT DOC", "COMMENT DOCUMENTATION", "COMMENT"],
            TokenKind::Regex => &["REGEX", "REGULAR EXPRESSION", "STRING"],
            TokenKind::Function => &["FUNCTION", "FUNCTIONS"],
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
            TokenKind::ModuleName => &["MODULE NAME"],
            TokenKind::Global => &["GLOBAL"],
            TokenKind::InstanceVar => &["INSTANCE VAR"],
            TokenKind::ClassVar => &["CLASS VAR"],
            TokenKind::Symbol => &["SYMBOL"],
            TokenKind::Lifetime => &["LIFETIME"],
            TokenKind::Macro => &["MACRO"],
            TokenKind::PerlScalar => &["SCALAR"],
            TokenKind::PerlArray => &["ARRAY"],
            TokenKind::PerlHash => &["HASH"],
            TokenKind::PerlSymbolTable => &["SYMBOL TABLE"],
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
            TokenKind::CommentDocKeyword => &["COMMENT DOC KEYWORD"],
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
            TokenKind::CommentBlock => &["COMMENT BLOCK"],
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
    /// TOML: open `[` / `{` bracket and brace depth for multi-line arrays and
    /// inline tables, 0 outside them.
    pub toml_brace_depth: u8,
    /// TOML: after a line-ending backslash in a multi-line basic string,
    /// leading whitespace on the next line is trimmed and not part of the
    /// string token.
    pub toml_trim_indent: bool,
    /// Makefile: inside a multi-line `define ... endef` block.
    pub in_make_define: bool,
    /// Batch: the previous line ended with a `^` continuation while regular
    /// keyword/command checking was disabled (`echo`, `set`, ...), so this
    /// line continues in default-text mode.
    pub batch_continued_line: bool,
    /// CMake: inside a bracket comment `#[[...]]` / `#[=[...]=]`; the value
    /// is the number of `=` characters in the opening delimiter.
    pub cmake_bracket_comment: Option<u8>,
    /// CMake: a `#` line comment continues on the next line because this one
    /// ended with a backslash.
    pub cmake_comment_continue: bool,
    /// PowerShell: active here-string delimiter (`"` for `@"…"@`, `'` for
    /// `@'…'@`).
    pub powershell_here_quote: Option<char>,
    /// Perl: active multi-line quote-like literal, if any.
    pub perl_quote: Option<PerlQuoteState>,
    /// LaTeX: persistent math mode (`0` = none, `1` = inline `$...$` /
    /// `\(...\)`, `2` = display `$$...$$` / `\[...\]` / math environments).
    pub latex_math_mode: u8,
    /// LaTeX: inside `\begin{comment} ... \end{comment}`.
    pub latex_block_comment: bool,
    /// LaTeX: inside `\begin{verbatim}` / `\begin{lstlisting}`.
    pub latex_verbatim_env: bool,
    /// LaTeX: inside a multi-line command optional argument (`[...]`).
    pub latex_cmdopt: bool,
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
    /// Fortran: the previous free-form line ended with `&`, so a leading `&`
    /// on this line is a continuation marker.
    pub fortran_continued_line: bool,
    /// Fortran: quote delimiter of a string carried across a continuation
    /// line (`&` continuation in free form or column 6 marker in fixed form).
    pub fortran_string: Option<char>,
    /// Erlang: active multi-line quoted literal, if any.
    pub erlang_quote: Option<ErlangQuoteState>,
    /// VHDL: inside a `/* ... */` block comment that continues on this line.
    pub vhdl_block_comment: bool,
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
        self.toml_brace_depth = 0;
        self.toml_trim_indent = false;
        self.in_make_define = false;
        self.batch_continued_line = false;
        self.cmake_bracket_comment = None;
        self.cmake_comment_continue = false;
        self.powershell_here_quote = None;
        self.perl_quote = None;
        self.latex_math_mode = 0;
        self.latex_block_comment = false;
        self.latex_verbatim_env = false;
        self.latex_cmdopt = false;
        self.matlab_comment_depth = 0;
        self.matlab_allow_end_op = 0;
        self.matlab_fold_level = 0;
        self.matlab_expecting_arguments_block = false;
        self.matlab_in_arguments_scope = false;
        self.matlab_in_class_scope = false;
        self.fortran_continued_line = false;
        self.fortran_string = None;
        self.erlang_quote = None;
        self.vhdl_block_comment = false;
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
    /// Whether Rust lifetimes (`'a`) are recognised (`rust`).
    rust_lifetime: bool,
    /// Whether Rust raw strings (`r"…"`, `r#"…"#`) are recognised (`rust`).
    rust_raw_string: bool,
    /// Whether Rust macro names (`name!`) are recognised (`rust`).
    rust_macro: bool,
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
            "php" | "batch" | "vb" | "fortran" | "fortran77" | "vhdl"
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
            rust_lifetime: language.name() == "rust",
            rust_raw_string: language.name() == "rust",
            rust_macro: language.name() == "rust",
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

    /// Build a lexer from a User Defined Language (UDL) definition.
    pub fn for_udl(udl: &crate::udl::UdlDef) -> Lexer {
        let case_ignored = udl.case_ignored;
        let mut keywords = HashSet::new();
        for (class, words) in &udl.keywords {
            if class.to_ascii_lowercase().starts_with("keywords") {
                for word in words.split_whitespace() {
                    if case_ignored {
                        keywords.insert(word.to_ascii_lowercase());
                    } else {
                        keywords.insert(word.to_string());
                    }
                }
            }
        }
        Lexer {
            kind: LexerKind::CLike,
            keywords,
            keywords2: HashSet::new(),
            types: HashSet::new(),
            types2: HashSet::new(),
            types3: HashSet::new(),
            types4: HashSet::new(),
            types5: HashSet::new(),
            types6: HashSet::new(),
            types7: HashSet::new(),
            types8: HashSet::new(),
            preprocessor: HashSet::new(),
            comment_line: udl.comment_line.clone(),
            comment_start: udl.comment_start.clone(),
            comment_end: udl.comment_end.clone(),
            slash_regex: false,
            heredoc: false,
            triple_quote: false,
            cpp_raw_string: false,
            csharp_strings: false,
            php_heredoc: false,
            lua_long: false,
            sql_dollar: false,
            sql_backslash_escape: true,
            rust_lifetime: false,
            rust_raw_string: false,
            rust_macro: false,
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
        }
    }

    /// Tokenize one line (without its newline). `state` is the state at the
    /// start of the line; the returned state applies to the next line.
    pub fn tokenize_line(&self, line: &str, state: LexState) -> (Vec<Token>, LexState) {
        match self.kind {
            LexerKind::Markdown => self.tokenize_markdown(line),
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
            LexerKind::Latex => self.tokenize_latex(line, state),
            LexerKind::Matlab => self.tokenize_matlab(line, state),
            LexerKind::Fortran => self.tokenize_fortran(line, state),
            LexerKind::Lua => self.tokenize_lua(line, state),
            LexerKind::Erlang => self.tokenize_erlang(line, state),
            LexerKind::Vhdl => self.tokenize_vhdl(line, state),
            _ => self.tokenize_code(line, state),
        }
    }

    fn tokenize_code(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let initial_in_string = state.in_string;
        let initial_expansion_frames = state.bash_expansion.frames.clone();
        // When this line continues a bash expansion, arithmetic depth checks
        // start only after the expansion closes on this line.
        let bash_arith_from = if initial_expansion_frames.is_empty() {
            0
        } else {
            let mut frames = initial_expansion_frames.clone();
            let scan = scan_bash_expansion(&chars, 0, &mut frames);
            if scan.closed { scan.end } else { n }
        };
        let mut tokens = Vec::new();
        let mut i = 0;
        // Whether the previous significant token ends a value (so `/` is
        // division, not a regex literal).
        let mut prev_value = false;
        // The next Python identifier after `class` / `def`.
        let mut pending_python_name = state.python_pending_name.take();
        // The next Ruby identifier after `class` / `module` / `def`.
        let mut pending_ruby_name = state.ruby_pending_name.take();
        let python_continued_line =
            self.kind == LexerKind::Python && state.python_backslash_continuation;
        state.python_backslash_continuation = false;
        let mut python_line_comment = false;
        // Whether a heredoc carried over from the previous line still needs
        // its body/terminator line. Set false after an opener on this line so
        // same-line trailing code (`cat <<EOF > out`) is tokenized normally.
        let mut heredoc_at_line_start = state.heredoc.is_active();

        // Continue a Ruby `=begin … =end` / Perl POD (`=pod … =cut`) block:
        // every line is a comment until the terminator line.
        if state.in_doc_comment {
            let ends = if self.ruby_doc {
                is_marker_line(&chars, "=end")
            } else {
                is_marker_line(&chars, "=cut")
            };
            if n > 0 {
                tokens.push(Token::new(0, n, TokenKind::Comment));
            }
            if ends {
                state.in_doc_comment = false;
            }
            return (tokens, state);
        }
        // Ruby `=begin` / Perl POD opener at the start of a line.
        if i == 0
            && ((self.ruby_doc && starts_with_word(&chars, 0, "=begin"))
                || (self.perl_pod && is_pod_start(&chars)))
        {
            if n > 0 {
                tokens.push(Token::new(0, n, TokenKind::Comment));
            }
            state.in_doc_comment = true;
            return (tokens, state);
        }
        // Shebang line (`#!/usr/bin/env python`) at the very first line.
        if i == 0 && n >= 2 && chars[0] == '#' && chars[1] == '!' {
            tokens.push(Token::new(0, n, TokenKind::CommentLine));
            return (tokens, state);
        }

        while i < n {
            // Continue a Lua long string (`[[…]]` / `[==[…]==]`).
            if state.in_long_bracket > 0 {
                let level = state.in_long_bracket;
                match find_long_bracket_close(&chars, i, level) {
                    Some(e) => {
                        tokens.push(Token::new(i, e, TokenKind::String));
                        i = e;
                        state.in_long_bracket = 0;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::String));
                        i = n;
                    }
                }
                continue;
            }
            // Continue a heredoc from a previous line: the whole line is a
            // string until the terminator line. PHP flexible heredocs may
            // continue with code after the terminator on the same line.
            if state.heredoc.is_active() && heredoc_at_line_start {
                if let Some(end) = state.heredoc.terminator_end(&chars) {
                    if end > 0 {
                        let kind = if self.bash_mode {
                            TokenKind::HereDelim
                        } else {
                            TokenKind::String
                        };
                        tokens.push(Token::new(0, end, kind));
                    }
                    if self.bash_mode {
                        if state.bash_expansion.outer == BashExpansionOuter::Heredoc {
                            state.bash_expansion.clear();
                        }
                        if state.bash_backtick_outer == BashBacktickOuter::Heredoc {
                            state.bash_backtick_outer = BashBacktickOuter::None;
                        }
                    }
                    state.heredoc = if self.bash_mode {
                        state.bash_heredoc_queue.pop_next().unwrap_or_default()
                    } else if self.perl_mode {
                        state.perl_heredoc_queue.pop_next().unwrap_or_default()
                    } else {
                        HeredocState::default()
                    };
                    state.php_complex_depth = 0;
                    state.php_complex_quote = None;
                    heredoc_at_line_start = false;
                    i = end;
                    continue;
                }
                if self.bash_mode {
                    if state.heredoc.interpolates() {
                        scan_bash_interpolated(
                            &chars,
                            0,
                            0,
                            n,
                            TokenKind::HereQ,
                            None,
                            BashInterpolatedContext::Heredoc,
                            &mut state,
                            &mut tokens,
                        );
                    } else if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::HereQ));
                    }
                    return (tokens, state);
                }
                if n > 0 {
                    if self.php_mode && state.heredoc.interpolates() {
                        scan_php_interpolated(&chars, 0, n, None, false, &mut state, &mut tokens);
                    } else if self.perl_mode && state.heredoc.interpolates() {
                        let var_kind = state
                            .heredoc
                            .perl_var_kind()
                            .unwrap_or(TokenKind::PerlVarInHeredocDoubleQuote);
                        emit_perl_interpolated_region(
                            &chars,
                            0,
                            0,
                            n,
                            None,
                            PerlInterpolation {
                                var_kind,
                                literal_kind: TokenKind::String,
                                is_pattern: false,
                            },
                            &mut tokens,
                        );
                    } else {
                        tokens.push(Token::new(0, n, TokenKind::String));
                    }
                }
                return (tokens, state);
            }
            // Continue a multi-line Perl quote-like literal (`q{...}`,
            // `s/.../.../`) from a previous line.
            if self.perl_quote
                && let Some(mut quote) = state.perl_quote.take()
            {
                let base = tokens.len();
                let (end, finished) = emit_perl_quote_like(&chars, 0, 0, &mut quote, &mut tokens);
                if !matches!(quote.operator, PerlQuoteOperator::Single) {
                    merge_adjacent_same_tokens(&mut tokens, base);
                }
                if !finished {
                    state.perl_quote = Some(quote);
                }
                i = end;
                prev_value = true;
                continue;
            }
            // Continue a bash `$(...)` / `${...}` expansion from a previous
            // line. The continuation stays one token of the outer type until
            // the matching delimiter closes or a `#` comment starts; then
            // normal tokenization resumes on the rest of the line.
            if self.bash_mode
                && !state.bash_expansion.is_empty()
                && let Some(kind) = state.bash_expansion.token_kind()
            {
                let (end, closed) = push_bash_expansion_tokens(
                    &chars,
                    i,
                    i,
                    kind,
                    &mut state.bash_expansion.frames,
                    &mut tokens,
                );
                if closed {
                    state.bash_expansion.clear();
                }
                i = end;
                prev_value = true;
                continue;
            }
            // Continue an R backtick-quoted identifier.
            if self.r_mode && state.r_backtick {
                let mut j = 0;
                let mut closed = false;
                while j < n {
                    if chars[j] == '\\' {
                        j = (j + 2).min(n);
                        continue;
                    }
                    if chars[j] == '`' {
                        j += 1;
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                if j > 0 {
                    tokens.push(Token::new(0, j, TokenKind::Backtick));
                }
                if closed {
                    state.r_backtick = false;
                }
                i = j;
                prev_value = true;
                continue;
            }
            // Continue an R raw string.
            if let Some((quote, close, dashes)) = state.r_raw {
                let kind = if quote == '"' {
                    TokenKind::RawStringDouble
                } else {
                    TokenKind::RawStringSingle
                };
                match find_r_raw_close(&chars, 0, quote, close, dashes) {
                    Some(end) => {
                        if end > 0 {
                            tokens.push(Token::new(0, end, kind));
                        }
                        state.r_raw = None;
                        i = end;
                        prev_value = true;
                    }
                    None => {
                        if n > 0 {
                            tokens.push(Token::new(0, n, kind));
                        }
                        i = n;
                    }
                }
                continue;
            }
            // Continue a block comment from a previous line.
            if state.in_block_comment {
                if state.comment_depth > 0 {
                    // Nested block comment (`{- -}` / `/+ +/`).
                    let (open, close) = if self.haskell_comment {
                        ("{-", "-}")
                    } else {
                        ("/+", "+/")
                    };
                    let (closed_at, depth) =
                        scan_nested_comment(&chars, i, open, close, state.comment_depth);
                    match closed_at {
                        Some(e) => {
                            tokens.push(Token::new(i, e, TokenKind::Comment));
                            i = e;
                            state.in_block_comment = false;
                            state.comment_depth = 0;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::Comment));
                            i = n;
                            state.comment_depth = depth;
                        }
                    }
                } else {
                    match self
                        .comment_end
                        .as_deref()
                        .and_then(|end| find_seq(&chars, i, end))
                    {
                        Some(pos) => {
                            let e = pos + self.comment_end.as_ref().unwrap().chars().count();
                            tokens.push(Token::new(i, e, TokenKind::Comment));
                            i = e;
                            state.in_block_comment = false;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::Comment));
                            i = n;
                        }
                    }
                }
                continue;
            }
            // Continue a multi-line raw string (Rust `r#"…"#` / Swift `#"…"#`).
            if let Some(hashes) = state.raw_hashes {
                match find_raw_close(&chars, 0, hashes, state.raw_triple) {
                    Some(e) => {
                        tokens.push(Token::new(0, e, TokenKind::String));
                        i = e;
                        state.raw_hashes = None;
                        state.raw_triple = false;
                    }
                    None => {
                        tokens.push(Token::new(0, n, TokenKind::String));
                        i = n;
                    }
                }
                continue;
            }
            // Continue a multi-line C# verbatim string.
            if state.in_verbatim {
                let (end, closed) = scan_verbatim_body(&chars, 0);
                tokens.push(Token::new(0, end, TokenKind::String));
                i = end;
                prev_value = true;
                if closed {
                    state.in_verbatim = false;
                }
                continue;
            }
            // Continue a multi-line string.
            if let Some(quote) = state.in_string {
                if self.php_mode && quote == '"' && !state.in_triple {
                    let (end, closed) = scan_php_interpolated(
                        &chars,
                        i,
                        n,
                        Some('"'),
                        false,
                        &mut state,
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if closed {
                        state.in_string = None;
                        state.in_triple = false;
                        state.in_f_string = false;
                        state.php_complex_depth = 0;
                        state.php_complex_quote = None;
                    }
                    continue;
                }
                if self.perl_mode && !state.in_triple && matches!(quote, '"' | '`') {
                    let var_kind = if quote == '"' {
                        TokenKind::PerlVarInString
                    } else {
                        TokenKind::PerlVarInBackticks
                    };
                    let (end, closed) = emit_perl_interpolated_region(
                        &chars,
                        0,
                        0,
                        n,
                        Some((None, quote)),
                        PerlInterpolation {
                            var_kind,
                            literal_kind: TokenKind::String,
                            is_pattern: false,
                        },
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if closed {
                        state.in_string = None;
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if self.bash_mode && quote == '"' && !state.in_triple {
                    let (end, closed) = scan_bash_interpolated(
                        &chars,
                        i,
                        i,
                        n,
                        TokenKind::String,
                        Some('"'),
                        BashInterpolatedContext::DoubleQuotedString,
                        &mut state,
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if closed {
                        state.in_string = None;
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if self.bash_mode && quote == '`' && !state.in_triple {
                    let scan = scan_bash_backtick(
                        &chars,
                        i,
                        n,
                        &mut state.bash_backtick_quote,
                        &mut state.bash_backtick_ansi_quote,
                    );
                    if let Some(comment_start) = scan.comment_start {
                        push_bash_token(&mut tokens, i, comment_start, TokenKind::Backtick);
                        push_bash_token(&mut tokens, comment_start, n, TokenKind::CommentLine);
                        i = n;
                    } else {
                        push_bash_token(&mut tokens, i, scan.end, TokenKind::Backtick);
                        if scan.closed {
                            state.in_string = None;
                            state.in_triple = false;
                            state.in_f_string = false;
                        }
                        i = scan.end;
                    }
                    prev_value = true;
                    continue;
                }
                let (end, closed) = self.scan_string_body(&chars, i, quote, state.in_triple);
                let kind = if self.kind == LexerKind::Python {
                    python_string_kind(quote, state.in_triple, state.in_f_string)
                } else if quote == '`' && (self.ruby_mode || self.bash_mode) {
                    TokenKind::Backtick
                } else if quote == '\'' && self.ruby_mode {
                    TokenKind::Char
                } else if quote == '`' && self.template_literal {
                    TokenKind::TemplateString
                } else {
                    TokenKind::String
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                prev_value = true;
                if closed {
                    state.in_string = None;
                    state.in_triple = false;
                    state.in_f_string = false;
                }
                continue;
            }

            let c = chars[i];
            if c == '\n' || c == '\r' {
                i += 1;
                continue;
            }
            let trailing_backslash = c == '\\' && i + 1 == n;
            if pending_python_name.is_some()
                && !c.is_whitespace()
                && !trailing_backslash
                && !is_ident_start(c)
            {
                pending_python_name = None;
            }
            if pending_ruby_name.is_some()
                && !c.is_whitespace()
                && !trailing_backslash
                && !is_ident_start(c)
            {
                pending_ruby_name = None;
            }
            if self.kind == LexerKind::Python
                && c == '@'
                && state.python_paren_depth == 0
                && !python_continued_line
                && chars[..i].iter().all(|ch| ch.is_whitespace())
            {
                let mut start = i + 1;
                while start < n && chars[start].is_whitespace() {
                    start += 1;
                }
                if start < n && is_ident_start(chars[start]) {
                    let mut j = start;
                    let mut valid = true;
                    loop {
                        j += 1;
                        while j < n && is_ident_continue(chars[j]) {
                            j += 1;
                        }
                        if j < n && chars[j] == '.' {
                            j += 1;
                            if j >= n || !is_ident_start(chars[j]) {
                                valid = false;
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    if valid {
                        tokens.push(Token::new(i, j, TokenKind::Decorator));
                        i = j;
                        prev_value = false;
                        continue;
                    }
                } else if start < n && is_decorator_expression_start(chars[start]) {
                    // PEP 614: decorators may be arbitrary expressions such
                    // as `@(factory())` or `@items[0]`; mark the `@` itself.
                    tokens.push(Token::new(i, i + 1, TokenKind::Decorator));
                    i += 1;
                    prev_value = false;
                    continue;
                }
            }

            // Nested block comments (Haskell `{- -}` / D `/+ +/`).
            let nested_opener = if self.haskell_comment && starts_with(&chars, i, "{-") {
                Some(("{-", "-}"))
            } else if self.d_nested_comment && starts_with(&chars, i, "/+") {
                Some(("/+", "+/"))
            } else {
                None
            };
            if let Some((open, close)) = nested_opener {
                let e = i + open.chars().count();
                let (closed_at, depth) = scan_nested_comment(&chars, e, open, close, 1);
                match closed_at {
                    Some(ee) => {
                        tokens.push(Token::new(i, ee, TokenKind::Comment));
                        i = ee;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        i = n;
                        state.in_block_comment = true;
                        state.comment_depth = depth;
                    }
                }
                continue;
            }

            // Documentation comment (line form: `///` / `//!` / `##` / `###`).
            if let Some(cl) = &self.comment_line
                && !cl.is_empty()
            {
                let doc_marker = cl.clone() + &cl.chars().last().unwrap().to_string();
                if starts_with(&chars, i, &doc_marker) {
                    tokens.push(Token::new(i, n, TokenKind::CommentDoc));
                    if self.kind == LexerKind::Python {
                        python_line_comment = true;
                    }
                    i = n;
                    continue;
                }
            }
            // Documentation comment (block form: `/** */`).
            if let Some(cs) = &self.comment_start
                && let Some(ce) = &self.comment_end
                && cs == "/*"
                && ce == "*/"
                && starts_with(&chars, i, "/**")
            {
                let e = i + 3;
                match find_seq(&chars, e, "*/") {
                    Some(pos) => {
                        let ee = pos + 2;
                        tokens.push(Token::new(i, ee, TokenKind::CommentDoc));
                        i = ee;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::CommentDoc));
                        i = n;
                    }
                }
                continue;
            }

            // Block comment start (checked before the line comment so a
            // longer opener like Lua's `--[[` wins over `--`).
            if let Some(cs) = &self.comment_start
                && !cs.is_empty()
                && starts_with(&chars, i, cs)
            {
                let e = i + cs.chars().count();
                match self
                    .comment_end
                    .as_deref()
                    .and_then(|end| find_seq(&chars, e, end))
                {
                    Some(pos) => {
                        let ee = pos + self.comment_end.as_ref().unwrap().chars().count();
                        tokens.push(Token::new(i, ee, TokenKind::Comment));
                        i = ee;
                    }
                    None => {
                        tokens.push(Token::new(i, e, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = e;
                    }
                }
                continue;
            }
            // Line comment.
            if let Some(cl) = &self.comment_line
                && !cl.is_empty()
                && starts_with(&chars, i, cl)
            {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                if self.kind == LexerKind::Python {
                    python_line_comment = true;
                }
                i = n;
                continue;
            }

            // C# verbatim / interpolated strings (`@"…"`, `$"…"`, `$@"…"`).
            if self.csharp_strings && (c == '@' || c == '$') {
                let mut k = i;
                while k < n && (chars[k] == '@' || chars[k] == '$') {
                    k += 1;
                }
                if k < n && chars[k] == '"' {
                    // C# raw string (`"""…"""`), optionally interpolated
                    // (`$"""…"""`): the delimiter is three quotes and it may
                    // span lines.
                    if starts_with(&chars, k, "\"\"\"") {
                        let (end, closed) = self.scan_triple(&chars, k + 3, '"');
                        tokens.push(Token::new(i, end, TokenKind::String));
                        i = end;
                        prev_value = true;
                        if !closed {
                            state.in_string = Some('"');
                            state.in_triple = true;
                            state.in_f_string = false;
                        }
                        continue;
                    }
                    let (end, closed) = scan_verbatim_body(&chars, k + 1);
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_verbatim = true;
                    }
                    continue;
                }
            }

            // SQL dollar-quoted string (`$$…$$` / `$tag$…$tag$`).
            if self.sql_dollar
                && c == '$'
                && let Some(end) = scan_dollar_quote(&chars, i)
            {
                tokens.push(Token::new(i, end, TokenKind::String));
                i = end;
                prev_value = true;
                continue;
            }

            // Rust lifetime (`'a`, `'static`): a quote followed by an
            // identifier that is not closed by another quote.
            if self.rust_lifetime
                && c == '\''
                && chars.get(i + 1).copied().is_some_and(is_ident_start)
                && chars.get(i + 2) != Some(&'\'')
            {
                let mut j = i + 1;
                while j < n && is_ident_continue(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Lifetime));
                i = j;
                prev_value = true;
                continue;
            }

            // Ruby `%`-literal (`%w[…]`, `%q(…)`, `%r{…}`, `%i[…]`).
            if self.ruby_percent
                && c == '%'
                && i + 2 < n
                && matches!(
                    chars[i + 1],
                    'q' | 'Q' | 'w' | 'W' | 'i' | 'I' | 'r' | 's' | 'x'
                )
                && !chars[i + 2].is_alphanumeric()
                && !chars[i + 2].is_whitespace()
                && let Some(end) = scan_delimited(&chars, i + 3, chars[i + 2])
            {
                let kind = if chars[i + 1] == 'r' {
                    TokenKind::Regex
                } else {
                    TokenKind::String
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                prev_value = true;
                continue;
            }

            // R numeric literal starting with `.5`.
            if self.r_mode && c == '.' && chars.get(i + 1).is_some_and(|ch| ch.is_ascii_digit()) {
                let j = scan_number(&chars, i);
                tokens.push(Token::new(i, j, TokenKind::Number));
                i = j;
                prev_value = true;
                continue;
            }
            // R backtick-quoted identifiers.
            if self.r_mode && c == '`' {
                let mut j = i + 1;
                let mut closed = false;
                while j < n {
                    if chars[j] == '\\' {
                        j = (j + 2).min(n);
                        continue;
                    }
                    if chars[j] == '`' {
                        j += 1;
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Backtick));
                if !closed {
                    state.r_backtick = true;
                }
                i = j;
                prev_value = true;
                continue;
            }

            // Ruby globals, instance/class variables, and symbols.
            if self.ruby_mode {
                if c == '@' {
                    let double = chars.get(i + 1) == Some(&'@');
                    let start = i + if double { 2 } else { 1 };
                    if chars.get(start).is_some_and(|ch| is_ident_start(*ch)) {
                        let mut j = start + 1;
                        while j < n && is_ident_continue(chars[j]) {
                            j += 1;
                        }
                        let kind = if double {
                            TokenKind::ClassVar
                        } else {
                            TokenKind::InstanceVar
                        };
                        tokens.push(Token::new(i, j, kind));
                        i = j;
                        prev_value = true;
                        continue;
                    }
                }
                if c == '$' {
                    let next = chars.get(i + 1).copied();
                    if next.is_some_and(|ch| is_ident_start(ch) || ch.is_ascii_digit()) {
                        let mut j = i + 2;
                        while j < n && is_ident_continue(chars[j]) {
                            j += 1;
                        }
                        tokens.push(Token::new(i, j, TokenKind::Global));
                        i = j;
                        prev_value = true;
                        continue;
                    }
                    if let Some(ch) = next {
                        if ch == '-' && chars.get(i + 2).is_some_and(|ch| is_ident_continue(*ch)) {
                            tokens.push(Token::new(i, i + 3, TokenKind::Global));
                            i += 3;
                            prev_value = true;
                            continue;
                        }
                        if matches!(
                            ch,
                            '~' | '*'
                                | '$'
                                | '?'
                                | '!'
                                | '@'
                                | '/'
                                | '\\'
                                | ';'
                                | ','
                                | '.'
                                | '='
                                | ':'
                                | '<'
                                | '>'
                                | '"'
                                | '&'
                                | '`'
                                | '\''
                                | '+'
                                | '_'
                        ) {
                            tokens.push(Token::new(i, i + 2, TokenKind::Global));
                            i += 2;
                            prev_value = true;
                            continue;
                        }
                    }
                }
                if c == ':' && chars.get(i + 1) != Some(&':') {
                    let next = chars.get(i + 1).copied();
                    if let Some(ch) = next {
                        if is_ident_start(ch) {
                            let mut j = i + 2;
                            while j < n && is_ident_continue(chars[j]) {
                                j += 1;
                            }
                            if matches!(chars.get(j), Some('?') | Some('!')) {
                                j += 1;
                            }
                            tokens.push(Token::new(i, j, TokenKind::Symbol));
                            i = j;
                            prev_value = true;
                            continue;
                        }
                        if matches!(ch, '@' | '$') {
                            let mut start = i + 2;
                            if ch == '@' && chars.get(start) == Some(&'@') {
                                start += 1;
                            }
                            if chars.get(start).is_some_and(|ch| is_ident_start(*ch)) {
                                let mut j = start + 1;
                                while j < n && is_ident_continue(chars[j]) {
                                    j += 1;
                                }
                                tokens.push(Token::new(i, j, TokenKind::Symbol));
                                i = j;
                                prev_value = true;
                                continue;
                            }
                        }
                    }
                }
            }

            // Perl sigil variables (`$scalar`, `@array`, `%hash`, `*glob`).
            if self.perl_mode
                && let Some((end, kind)) = scan_perl_variable(&chars, i, prev_value)
            {
                tokens.push(Token::new(i, end, kind));
                i = end;
                prev_value = true;
                continue;
            }

            // Strings / chars / template literals.
            let is_template =
                c == '`' && (self.slash_regex || self.backtick_raw || self.kind == LexerKind::Hash);
            if c == '"' || c == '\'' || is_template {
                if self.perl_mode && matches!(c, '"' | '`') {
                    let var_kind = if c == '"' {
                        TokenKind::PerlVarInString
                    } else {
                        TokenKind::PerlVarInBackticks
                    };
                    let (end, closed) = emit_perl_interpolated_region(
                        &chars,
                        i,
                        i + 1,
                        n,
                        Some((None, c)),
                        PerlInterpolation {
                            var_kind,
                            literal_kind: TokenKind::String,
                            is_pattern: false,
                        },
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some(c);
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if self.php_mode && c == '"' {
                    let (end, closed) = scan_php_interpolated(
                        &chars,
                        i,
                        n,
                        Some('"'),
                        true,
                        &mut state,
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some('"');
                        state.in_triple = false;
                        state.in_f_string = false;
                    } else {
                        state.php_complex_depth = 0;
                        state.php_complex_quote = None;
                    }
                    continue;
                }
                if self.bash_mode && c == '"' {
                    let (end, closed) = scan_bash_interpolated(
                        &chars,
                        i,
                        i + 1,
                        n,
                        TokenKind::String,
                        Some('"'),
                        BashInterpolatedContext::DoubleQuotedString,
                        &mut state,
                        &mut tokens,
                    );
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some('"');
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if self.bash_mode && c == '`' {
                    let scan = scan_bash_backtick(
                        &chars,
                        i + 1,
                        n,
                        &mut state.bash_backtick_quote,
                        &mut state.bash_backtick_ansi_quote,
                    );
                    if let Some(comment_start) = scan.comment_start {
                        push_bash_token(&mut tokens, i, comment_start, TokenKind::Backtick);
                        push_bash_token(&mut tokens, comment_start, n, TokenKind::CommentLine);
                        state.in_string = Some('`');
                        state.in_triple = false;
                        state.in_f_string = false;
                        i = n;
                    } else {
                        tokens.push(Token::new(i, scan.end, TokenKind::Backtick));
                        i = scan.end;
                        if !scan.closed {
                            state.in_string = Some('`');
                            state.in_triple = false;
                            state.in_f_string = false;
                        }
                    }
                    prev_value = true;
                    continue;
                }
                if self.triple_quote && starts_with(&chars, i, &c.to_string().repeat(3)) {
                    let e = i + 3;
                    let (end, closed) = self.scan_triple(&chars, e, c);
                    let kind = if self.kind == LexerKind::Python {
                        python_string_kind(c, true, false)
                    } else {
                        TokenKind::String
                    };
                    tokens.push(Token::new(i, end, kind));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some(c);
                        state.in_triple = true;
                        state.in_f_string = false;
                    }
                    continue;
                }
                let (end, closed) = self.scan_string(&chars, i, c, false);
                let kind = if c == '`' && (self.ruby_mode || self.bash_mode) {
                    TokenKind::Backtick
                } else if is_template && self.template_literal {
                    TokenKind::TemplateString
                } else if c == '\'' && self.ruby_mode {
                    TokenKind::Char
                } else if self.kind == LexerKind::Python {
                    if c == '\'' {
                        TokenKind::Char
                    } else {
                        TokenKind::String
                    }
                } else if c == '\'' && self.kind == LexerKind::CLike {
                    TokenKind::Char
                } else {
                    TokenKind::String
                };
                // C++ user-defined literal suffix (`"hello"_s`).
                let end = if kind == TokenKind::String && self.kind == LexerKind::CLike && closed {
                    scan_udl_suffix(&chars, end)
                } else {
                    end
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                prev_value = true;
                if !closed {
                    state.in_string = Some(c);
                    state.in_triple = false;
                    state.in_f_string = false;
                }
                continue;
            }

            // Numbers (decimal / hex / binary / octal, exponents, suffixes).
            if c.is_ascii_digit() {
                let j = scan_number(&chars, i);
                tokens.push(Token::new(i, j, TokenKind::Number));
                i = j;
                prev_value = true;
                continue;
            }

            // Identifiers and keywords.
            let dot_ident_start = self.r_mode
                && c == '.'
                && chars
                    .get(i + 1)
                    .is_some_and(|ch| is_ident_start(*ch) || *ch == '.');
            if is_ident_start(c) || dot_ident_start {
                // A Perl quote-like operator followed directly by a delimiter
                // must stop before the legacy `'` package separator (e.g.
                // `q'foo'` is the q operator, not package `q::foo`).
                let perl_quote_operator_end = if self.perl_quote {
                    ["qq", "qw", "qr", "qx", "tr", "q", "m", "s", "y"]
                        .iter()
                        .find_map(|op| {
                            let end = i + op.len();
                            if end < n
                                && chars[i..end].iter().copied().eq(op.chars())
                                && !chars[end].is_alphanumeric()
                                && !chars[end].is_whitespace()
                            {
                                Some(end)
                            } else {
                                None
                            }
                        })
                } else {
                    None
                };
                let mut j = if let Some(end) = perl_quote_operator_end {
                    end
                } else if self.perl_mode {
                    scan_perl_qualified_identifier(&chars, i).unwrap_or(i + 1)
                } else {
                    let mut j = i + 1;
                    while j < n && (is_ident_continue(chars[j]) || (self.r_mode && chars[j] == '.'))
                    {
                        j += 1;
                    }
                    j
                };
                let mut word: String = chars[i..j].iter().collect();
                // Rust raw identifier (`r#foo`): consume as one identifier so
                // the `#` is not misread as a preprocessor directive.
                let mut rust_raw_ident = false;
                if self.rust_macro
                    && word == "r"
                    && chars.get(j) == Some(&'#')
                    && chars.get(j + 1).is_some_and(|ch| is_ident_start(*ch))
                {
                    let mut k = j + 2;
                    while k < n && is_ident_continue(chars[k]) {
                        k += 1;
                    }
                    j = k;
                    word = chars[i..j].iter().collect();
                    rust_raw_ident = true;
                }
                // R raw string literal (`r"(...)"`, `R'--[...]--'`).
                if self.r_mode
                    && matches!(word.as_str(), "r" | "R")
                    && j < n
                    && matches!(chars[j], '"' | '\'')
                    && let Some((close, dashes, content_start)) = scan_r_raw_opener(&chars, j)
                {
                    let quote = chars[j];
                    let kind = if quote == '"' {
                        TokenKind::RawStringDouble
                    } else {
                        TokenKind::RawStringSingle
                    };
                    match find_r_raw_close(&chars, content_start, quote, close, dashes) {
                        Some(end) => {
                            tokens.push(Token::new(i, end, kind));
                            i = end;
                            prev_value = true;
                        }
                        None => {
                            tokens.push(Token::new(i, n, kind));
                            state.r_raw = Some((quote, close, dashes));
                            i = n;
                            prev_value = true;
                        }
                    }
                    continue;
                }
                // C++ raw string literal `R"delim(… )delim"`.
                if self.cpp_raw_string
                    && word == "R"
                    && j < n
                    && chars[j] == '"'
                    && let Some(end) = scan_cpp_raw(&chars, j)
                {
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    continue;
                }
                // Perl quote-like literals (`q{…}`, `qq{…}`, `qw{…}`,
                // `qr{…}`, `qx{…}`, `m{…}`, and two-part `s///`, `tr///`,
                // `y///`). Literals left open at end of line carry state to
                // the next line.
                if self.perl_quote
                    && matches!(
                        word.as_str(),
                        "q" | "qq" | "qw" | "qr" | "qx" | "m" | "s" | "tr" | "y"
                    )
                    && j < n
                    && !chars[j].is_alphanumeric()
                    && !chars[j].is_whitespace()
                {
                    let operator = match word.as_str() {
                        "s" => PerlQuoteOperator::Substitution,
                        "tr" | "y" => PerlQuoteOperator::Transliteration,
                        _ => PerlQuoteOperator::Single,
                    };
                    let open = chars[j];
                    let literal_kind = if matches!(word.as_str(), "qr" | "m") {
                        TokenKind::Regex
                    } else {
                        TokenKind::String
                    };
                    let (var_kind, is_pattern) = match word.as_str() {
                        "s" => (
                            (open != '\'').then_some(TokenKind::PerlVarInRegexSubstitution),
                            true,
                        ),
                        "tr" | "y" => (None, false),
                        "qq" => (Some(TokenKind::PerlVarInStringQq), false),
                        "qx" if open != '\'' => (Some(TokenKind::PerlVarInStringQx), false),
                        "qr" if open != '\'' => (Some(TokenKind::PerlVarInStringQr), true),
                        "m" if open != '\'' => (Some(TokenKind::PerlVarInRegex), true),
                        _ => (None, false),
                    };
                    let (open_nest, close) = perl_delimiter_pair(open);
                    let mut quote = PerlQuoteState {
                        operator,
                        phase: PerlQuotePhase::Body,
                        part: PerlQuotePart::First,
                        open,
                        open_nest,
                        close,
                        depth: 1,
                        literal_kind,
                        var_kind,
                        is_pattern,
                    };
                    let base = tokens.len();
                    let (end, finished) =
                        emit_perl_quote_like(&chars, i, j + 1, &mut quote, &mut tokens);
                    if !matches!(operator, PerlQuoteOperator::Single) {
                        merge_adjacent_same_tokens(&mut tokens, base);
                    }
                    if !finished {
                        state.perl_quote = Some(quote);
                    }
                    i = end;
                    prev_value = true;
                    continue;
                }
                // Rust raw strings (`r"…"`, `r#"…"#`, `br#"…"#`).
                if self.rust_raw_string
                    && matches!(word.as_str(), "r" | "br")
                    && let Some((end, closed, hashes)) = scan_rust_raw(&chars, j)
                {
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.raw_hashes = Some(hashes);
                        state.raw_triple = false;
                    }
                    continue;
                }
                // D token strings (`q"(…)"`, `q"[…]")`).
                if self.d_token_string
                    && word == "q"
                    && chars.get(j) == Some(&'"')
                    && let Some(end) = scan_d_token_string(&chars, j + 1)
                {
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    continue;
                }
                // Rust macro names (`println!`, `vec!`, `macro_rules!`):
                // matching LexRust, an identifier immediately followed by
                // `!` is a macro (including the `!`). `!=` is an operator.
                if self.rust_macro
                    && !rust_raw_ident
                    && chars.get(j) == Some(&'!')
                    && chars.get(j + 1) != Some(&'=')
                {
                    let end = j + 1;
                    tokens.push(Token::new(i, end, TokenKind::Macro));
                    prev_value = true;
                    i = end;
                    continue;
                }
                // Python string prefixes (`f"…"`, `r'…'`, `b"…"`, `rb"…"`).
                if self.kind == LexerKind::Python
                    && j < n
                    && (chars[j] == '"' || chars[j] == '\'')
                    && is_py_string_prefix(&word)
                {
                    let q = chars[j];
                    let triple = starts_with(&chars, j, &q.to_string().repeat(3));
                    let is_f = word.to_ascii_lowercase().contains('f');
                    let (end, closed) = self.scan_string(&chars, j, q, triple);
                    tokens.push(Token::new(i, end, python_string_kind(q, triple, is_f)));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some(q);
                        state.in_triple = triple;
                        state.in_f_string = is_f;
                    }
                    continue;
                }
                let ruby_after_dot = self.ruby_mode && ruby_follows_dot(&chars, i);
                let pending = if self.kind == LexerKind::Python {
                    pending_python_name.take()
                } else if self.ruby_mode {
                    // `def self.foo` / `def obj.foo`: the receiver is not the
                    // method name being defined.
                    if pending_ruby_name == Some(TokenKind::DefName)
                        && (chars.get(j) == Some(&'.')
                            || (chars.get(j) == Some(&':') && chars.get(j + 1) == Some(&':')))
                    {
                        pending_ruby_name = None;
                        None
                    } else {
                        pending_ruby_name.take()
                    }
                } else {
                    None
                };
                let kind = if let Some(kind) = pending {
                    kind
                } else if ruby_after_dot {
                    TokenKind::Default
                } else {
                    let lookup = if self.case_ignored {
                        word.to_ascii_lowercase()
                    } else {
                        word.clone()
                    };
                    if self.keywords.contains(&lookup) {
                        TokenKind::Keyword
                    } else if self.keywords2.contains(&lookup) {
                        TokenKind::Keyword2
                    } else if self.types.contains(&lookup) {
                        TokenKind::Type
                    } else if self.types2.contains(&lookup) {
                        TokenKind::Type2
                    } else if self.types3.contains(&lookup) {
                        TokenKind::Type3
                    } else if self.types4.contains(&lookup) {
                        TokenKind::Type4
                    } else if self.types5.contains(&lookup) {
                        TokenKind::Type5
                    } else if self.types6.contains(&lookup) {
                        TokenKind::Type6
                    } else if self.types7.contains(&lookup) {
                        TokenKind::Type7
                    } else if self.types8.contains(&lookup) {
                        TokenKind::Type8
                    } else if let Some(index) =
                        self.substyles.iter().position(|set| set.contains(&lookup))
                    {
                        TokenKind::Substyle(index as u8 + 1)
                    } else if self.r_mode && is_r_dot_identifier(&word) {
                        TokenKind::Keyword
                    } else if word.starts_with('#') || self.preprocessor.contains(&word) {
                        TokenKind::Preprocessor
                    } else {
                        TokenKind::Default
                    }
                };
                if self.kind == LexerKind::Python && kind == TokenKind::Keyword {
                    pending_python_name = match word.as_str() {
                        "class" => Some(TokenKind::ClassName),
                        "def" => Some(TokenKind::DefName),
                        _ => pending_python_name,
                    };
                }
                if self.ruby_mode && kind == TokenKind::Keyword {
                    pending_ruby_name = match word.as_str() {
                        "class" => Some(TokenKind::ClassName),
                        "module" => Some(TokenKind::ModuleName),
                        "def" => Some(TokenKind::DefName),
                        _ => pending_ruby_name,
                    };
                }
                prev_value = match kind {
                    TokenKind::Keyword | TokenKind::Keyword2 => is_value_keyword(&word),
                    TokenKind::Preprocessor => false,
                    _ => true,
                };
                if kind != TokenKind::Default {
                    tokens.push(Token::new(i, j, kind));
                }
                i = j;
                continue;
            }

            // Swift raw strings (`#"…"#`, `#"""…"""#`).
            if self.swift_raw
                && c == '#'
                && let Some((end, closed, hashes, triple)) = scan_swift_raw(&chars, i)
            {
                tokens.push(Token::new(i, end, TokenKind::String));
                i = end;
                prev_value = true;
                if !closed {
                    state.raw_hashes = Some(hashes);
                    state.raw_triple = triple;
                }
                continue;
            }

            // Preprocessor directives (`#include`, …) for C-like languages.
            if c == '#' && self.kind == LexerKind::CLike {
                if self.php_mode {
                    // PHP 8 attributes use `#[...]`; other `#` starts a line
                    // comment.
                    if chars.get(i + 1) == Some(&'[') {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        prev_value = false;
                        i += 1;
                        continue;
                    }
                    tokens.push(Token::new(i, n, TokenKind::CommentLine));
                    i = n;
                    continue;
                }
                let mut j = i + 1;
                while j < n && chars[j].is_alphabetic() {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Preprocessor));
                let directive: String = chars[i + 1..j].iter().collect();
                prev_value = false;
                i = j;
                // Header name in `#include <…>` / `#include "…"`.
                if directive == "include" || directive == "include_next" {
                    let mut k = j;
                    while k < n && chars[k] == ' ' {
                        k += 1;
                    }
                    if k < n && chars[k] == '<' {
                        let mut e = k + 1;
                        while e < n && chars[e] != '>' {
                            e += 1;
                        }
                        if e < n {
                            e += 1;
                        }
                        tokens.push(Token::new(k, e, TokenKind::Preprocessor));
                        i = e;
                    } else if k < n && chars[k] == '"' {
                        let (e, _) = self.scan_string(&chars, k, '"', false);
                        tokens.push(Token::new(k, e, TokenKind::Preprocessor));
                        i = e;
                    }
                }
                continue;
            }

            // Regular-expression literal (`/…/flags`) for JavaScript / TypeScript.
            if self.slash_regex
                && c == '/'
                && !prev_value
                && let Some(end) = scan_regex(&chars, i)
            {
                if self.perl_mode {
                    emit_perl_regex_tokens(
                        &chars,
                        i,
                        end,
                        TokenKind::PerlVarInRegex,
                        TokenKind::Regex,
                        &mut tokens,
                    );
                } else {
                    tokens.push(Token::new(i, end, TokenKind::Regex));
                }
                i = end;
                prev_value = true;
                continue;
            }

            // Lua long string / long bracket (`[[…]]`, `[==[…]==]`).
            if self.lua_long
                && c == '['
                && let Some((level, body_start)) = scan_long_bracket_open(&chars, i)
            {
                match find_long_bracket_close(&chars, body_start, level) {
                    Some(e) => {
                        tokens.push(Token::new(i, e, TokenKind::String));
                        i = e;
                        prev_value = true;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::String));
                        state.in_long_bracket = level;
                        i = n;
                    }
                }
                continue;
            }

            // Heredoc opener (`<<EOF`, `<<-EOF`, `<<'EOF'`, PHP `<<<EOT`).
            // Bash `<<<` is a here-string and `<<` inside `$((...))` / `((...))`
            // is a shift operator, not a heredoc opener.
            let heredoc_ok = (self.heredoc
                && chars.get(i + 1) == Some(&'<')
                && !(self.bash_mode
                    && (chars.get(i + 2) == Some(&'<')
                        || bash_arithmetic_depth_after_offset(
                            state.bash_arith_depth,
                            initial_in_string,
                            &chars,
                            bash_arith_from,
                            i,
                        ) > 0)))
                || (self.php_heredoc && starts_with(&chars, i, "<<<"));
            if heredoc_ok
                && c == '<'
                && let Some((term, dash, end, quote, quoted)) =
                    scan_heredoc(&chars, i, self.bash_mode)
                && let Some(heredoc) = HeredocState::new(
                    &term,
                    dash,
                    self.php_heredoc,
                    if self.bash_mode {
                        !quoted
                    } else if self.perl_mode {
                        quote != Some('\'')
                    } else {
                        self.php_heredoc && quote != Some('\'')
                    },
                )
            {
                let heredoc = if self.perl_mode && heredoc.interpolates() {
                    let var_kind = if quote == Some('`') {
                        TokenKind::PerlVarInHeredocBacktick
                    } else {
                        TokenKind::PerlVarInHeredocDoubleQuote
                    };
                    heredoc.with_perl_var_kind(var_kind)
                } else {
                    heredoc
                };
                // Upstream LexBash styles the whole opener (including quoted
                // delimiters such as `<<'EOF'` / `<<"EOF"`) as HERE DELIM.
                let kind = if self.bash_mode {
                    TokenKind::HereDelim
                } else {
                    TokenKind::Operator
                };
                tokens.push(Token::new(i, end, kind));
                if self.bash_mode && state.heredoc.is_active() {
                    state.bash_heredoc_queue.push(heredoc);
                } else if self.perl_mode && state.heredoc.is_active() {
                    state.perl_heredoc_queue.push(heredoc);
                } else {
                    state.heredoc = heredoc;
                }
                prev_value = false;
                i = end;
                continue;
            }

            // In bash, handle a backslash separately so `\$` / `\\$`
            // parity is preserved instead of consuming `$` into an operator
            // run.
            if self.bash_mode && c == '\\' {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                prev_value = false;
                continue;
            }

            // Bash parameter expansions and `$`-prefixed constructs.
            if self.bash_mode && c == '$' {
                if preceded_by_odd_backslashes(&chars, i) {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    i += 1;
                    prev_value = false;
                    continue;
                }
                let next = chars.get(i + 1).copied();
                if next == Some('{') {
                    let mut frames = vec![BashExpansionFrame {
                        kind: BashExpansionKind::BraceParameter,
                        depth: 1,
                        quote: None,
                        ansi_quote: false,
                        backtick_quote: None,
                    }];
                    let (end, closed) = push_bash_expansion_tokens(
                        &chars,
                        i,
                        i + 2,
                        TokenKind::Param,
                        &mut frames,
                        &mut tokens,
                    );
                    if closed {
                        state.bash_expansion.clear();
                    } else {
                        state.bash_expansion.frames = frames;
                        state.bash_expansion.outer = BashExpansionOuter::TopLevel;
                    }
                    i = end;
                    prev_value = true;
                    continue;
                }
                // `$((...))` is arithmetic; `$(...)` is command substitution
                // (styled as BACKTICKS by upstream LexBash).
                if next == Some('(') && chars.get(i + 2) != Some(&'(') {
                    let mut frames = vec![BashExpansionFrame {
                        kind: BashExpansionKind::CommandSubstitution,
                        depth: 1,
                        quote: None,
                        ansi_quote: false,
                        backtick_quote: None,
                    }];
                    let (end, closed) = push_bash_expansion_tokens(
                        &chars,
                        i,
                        i + 2,
                        TokenKind::Backtick,
                        &mut frames,
                        &mut tokens,
                    );
                    if closed {
                        state.bash_expansion.clear();
                    } else {
                        state.bash_expansion.frames = frames;
                        state.bash_expansion.outer = BashExpansionOuter::TopLevel;
                    }
                    i = end;
                    prev_value = true;
                    continue;
                }
                if matches!(next, Some('\'') | Some('"')) {
                    let quote = next.unwrap();
                    let (end, closed) = self.scan_string(&chars, i + 1, quote, false);
                    tokens.push(Token::new(i, end, TokenKind::String));
                    i = end;
                    prev_value = true;
                    if !closed {
                        state.in_string = Some(quote);
                        state.in_triple = false;
                        state.in_f_string = false;
                    }
                    continue;
                }
                if let Some(j) = bash_scalar_end(&chars, i) {
                    tokens.push(Token::new(i, j, TokenKind::Scalar));
                    i = j;
                    prev_value = true;
                    continue;
                }
                // A standalone `$` is not a parameter expansion.
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                prev_value = false;
                continue;
            }

            // PHP variables (`$name`, `$$name`).
            if self.php_mode && c == '$' {
                let mut ident = i;
                while ident < n && chars[ident] == '$' {
                    ident += 1;
                }
                if ident > i && ident < n && is_ident_start(chars[ident]) {
                    let mut j = ident + 1;
                    while j < n && is_ident_continue(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Variable));
                    prev_value = true;
                    i = j;
                    continue;
                }
            }

            // R infix operators (`%in%`, `%>%`, ...).
            if self.r_mode && c == '%' {
                if let Some(rel) = chars[i + 1..n].iter().position(|ch| *ch == '%') {
                    let end = i + 1 + rel + 1;
                    tokens.push(Token::new(i, end, TokenKind::Infix));
                    i = end;
                    prev_value = true;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::InfixEol));
                    i = n;
                    prev_value = false;
                }
                continue;
            }

            // Operators / delimiters.
            if is_operator(c) {
                let mut j = i + 1;
                while j < n && is_operator(chars[j]) {
                    if self.perl_mode && scan_perl_variable(&chars, j, false).is_some() {
                        break;
                    }
                    // Keep a Perl heredoc opener (`(<<A`, `,<<B`) separate from
                    // a preceding operator run so it starts its own token.
                    if self.perl_mode && chars[j] == '<' && chars.get(j + 1) == Some(&'<') {
                        break;
                    }
                    if self.bash_mode && bash_dollar_token_starts_at(&chars, j) {
                        break;
                    }
                    j += 1;
                }
                let last = chars[j - 1];
                if self.kind == LexerKind::Python {
                    for ch in &chars[i..j] {
                        match ch {
                            '(' | '[' | '{' => {
                                state.python_paren_depth =
                                    state.python_paren_depth.saturating_add(1);
                            }
                            ')' | ']' | '}' => {
                                state.python_paren_depth =
                                    state.python_paren_depth.saturating_sub(1);
                            }
                            _ => {}
                        }
                    }
                }
                tokens.push(Token::new(i, j, TokenKind::Operator));
                prev_value = last == ')' || last == ']' || (self.perl_mode && last == '}');
                i = j;
                continue;
            }

            i += 1;
        }
        if pending_python_name.is_some() && chars.last() == Some(&'\\') {
            state.python_pending_name = pending_python_name;
        }
        if pending_ruby_name.is_some() && chars.last() == Some(&'\\') {
            state.ruby_pending_name = pending_ruby_name;
        }
        if self.kind == LexerKind::Python
            && chars.last() == Some(&'\\')
            && state.in_string.is_none()
            && !state.in_block_comment
            && !python_line_comment
        {
            state.python_backslash_continuation = true;
        }
        if self.bash_mode {
            state.bash_arith_depth = bash_arithmetic_depth_after_offset(
                state.bash_arith_depth,
                initial_in_string,
                &chars,
                bash_arith_from,
                n,
            );
        }

        (tokens, state)
    }

    /// Tokenize one line of YAML (keys, comments, quoted strings, block
    /// scalars, anchors, document markers, and plain/typed scalar values).
    fn tokenize_yaml(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        let mut tokens = Vec::new();

        // Continue a quoted scalar from the previous line.
        if let Some(quote) = state.in_string {
            let in_explicit_key = state.yaml_explicit_key.is_some();
            let (token_end, closed) = scan_yaml_quote_body(&chars, 0, quote, end);
            if token_end > 0 {
                let kind = if in_explicit_key {
                    TokenKind::Identifier
                } else {
                    TokenKind::String
                };
                tokens.push(Token::new(0, token_end, kind));
            }
            if closed {
                state.in_string = None;
                scan_yaml_inline(
                    &self.keywords,
                    &chars,
                    token_end,
                    end,
                    yaml_space_count(&chars, end),
                    false,
                    false,
                    &mut state,
                    &mut tokens,
                );
            }
            return (tokens, state);
        }

        // Continue a block scalar body while lines stay blank or deeper than
        // the parent line's indentation.
        if let Some(parent_indent) = state.yaml_block_indent {
            let indent = yaml_space_count(&chars, end);
            let blank = chars[..end].iter().all(|ch| ch.is_whitespace());
            if indent > parent_indent || blank {
                if end > 0 {
                    tokens.push(Token::new(0, end, TokenKind::Text));
                }
                return (tokens, state);
            }
            state.yaml_block_indent = None;
        }

        // Continue an open flow collection (`{...}` / `[...]`) on this line.
        if !state.yaml_flow_stack.is_empty() {
            let indent = yaml_space_count(&chars, end);
            if indent >= end {
                return (tokens, state);
            }
            if chars[indent] == '\t' {
                tokens.push(Token::new(0, end, TokenKind::Error));
                return (tokens, state);
            }
            if chars[indent] == '#' {
                tokens.push(Token::new(indent, end, TokenKind::Comment));
                return (tokens, state);
            }
            scan_yaml_inline(
                &self.keywords,
                &chars,
                indent,
                end,
                indent,
                false,
                false,
                &mut state,
                &mut tokens,
            );
            return (tokens, state);
        }

        let document_marker = (starts_with(&chars, 0, "---") || starts_with(&chars, 0, "..."))
            && chars
                .get(3)
                .is_none_or(|ch| ch.is_whitespace() || *ch == '#');
        if document_marker {
            state.yaml_explicit_key = None;
            if end > 0 {
                tokens.push(Token::new(0, end, TokenKind::Document));
            }
            return (tokens, state);
        }

        let indent = yaml_space_count(&chars, end);
        if indent >= end {
            return (tokens, state);
        }
        if chars[indent] == '\t' {
            tokens.push(Token::new(0, end, TokenKind::Error));
            return (tokens, state);
        }
        if chars[indent] == '#' {
            tokens.push(Token::new(indent, end, TokenKind::Comment));
            return (tokens, state);
        }

        // Finish a block explicit key entry whose `?` indicator appeared on an
        // earlier line. Indented lines are key body/continuation, while a `:`
        // at the indicator column is the explicit value separator.
        if let Some(explicit) = state.yaml_explicit_key {
            if indent > explicit.indent {
                scan_yaml_explicit_key(
                    &self.keywords,
                    &chars,
                    indent,
                    end,
                    indent,
                    &mut state,
                    &mut tokens,
                );
                state.yaml_explicit_key = Some(YamlExplicitKey {
                    indent: explicit.indent,
                    has_key: true,
                });
                return (tokens, state);
            }
            if indent == explicit.indent
                && chars[indent] == ':'
                && yaml_colon_ends_token(&chars, indent, end)
            {
                state.yaml_explicit_key = None;
                tokens.push(Token::new(indent, indent + 1, TokenKind::Operator));
                scan_yaml_inline(
                    &self.keywords,
                    &chars,
                    indent + 1,
                    end,
                    explicit.indent,
                    true,
                    false,
                    &mut state,
                    &mut tokens,
                );
                return (tokens, state);
            }
            state.yaml_explicit_key = None;
        }

        // Leading sequence indicators (`- item`, `- - item`).
        let mut i = indent;
        loop {
            if i < end && chars[i] == '-' && (i + 1 >= end || chars[i + 1].is_whitespace()) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                while i < end && chars[i].is_whitespace() {
                    i += 1;
                }
                continue;
            }
            break;
        }
        if i >= end {
            return (tokens, state);
        }
        if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
            tokens.push(Token::new(i, end, TokenKind::Comment));
            return (tokens, state);
        }

        // Explicit key indicator (`? key`).
        let explicit_indent = i;
        let explicit_key = chars[i] == '?' && (i + 1 >= end || chars[i + 1].is_whitespace());
        if explicit_key {
            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
            i += 1;
            while i < end && chars[i].is_whitespace() {
                i += 1;
            }
            if i >= end {
                state.yaml_explicit_key = Some(YamlExplicitKey {
                    indent: explicit_indent,
                    has_key: false,
                });
                return (tokens, state);
            }
            if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
                tokens.push(Token::new(i, end, TokenKind::Comment));
                state.yaml_explicit_key = Some(YamlExplicitKey {
                    indent: explicit_indent,
                    has_key: false,
                });
                return (tokens, state);
            }
        }

        if let Some(colon) = find_yaml_key_colon(&chars, i, end) {
            emit_yaml_block_key(&self.keywords, &chars, i, colon, &mut state, &mut tokens);
            tokens.push(Token::new(colon, colon + 1, TokenKind::Operator));
            scan_yaml_inline(
                &self.keywords,
                &chars,
                colon + 1,
                end,
                i,
                true,
                false,
                &mut state,
                &mut tokens,
            );
        } else if explicit_key {
            scan_yaml_explicit_key(
                &self.keywords,
                &chars,
                i,
                end,
                explicit_indent,
                &mut state,
                &mut tokens,
            );
            state.yaml_explicit_key = Some(YamlExplicitKey {
                indent: explicit_indent,
                has_key: true,
            });
        } else {
            let key_flow_candidate = yaml_block_flow_key_candidate(&chars, i, end);
            scan_yaml_inline(
                &self.keywords,
                &chars,
                i,
                end,
                indent,
                true,
                key_flow_candidate,
                &mut state,
                &mut tokens,
            );
        }

        (tokens, state)
    }

    /// Continue a multi-line string on a new line starting at `start`
    /// (without skipping an opening quote). Returns `(end, closed)`.
    fn scan_string_body(
        &self,
        chars: &[char],
        start: usize,
        quote: char,
        triple: bool,
    ) -> (usize, bool) {
        if triple {
            return self.scan_triple(chars, start, quote);
        }
        let n = chars.len();
        let mut j = start;
        let sql_mode = self.sql_dollar;
        while j < n {
            if chars[j] == '\\' && (!sql_mode || self.sql_backslash_escape) {
                j += 2;
                continue;
            }
            if chars[j] == quote {
                return (j + 1, true);
            }
            j += 1;
        }
        (n, false)
    }

    /// Scan a single-line string starting at `start` (which holds the opening
    /// quote). Returns `(end, closed)`.
    fn scan_string(
        &self,
        chars: &[char],
        start: usize,
        quote: char,
        triple: bool,
    ) -> (usize, bool) {
        if triple {
            return self.scan_triple(chars, start + 3, quote);
        }
        let n = chars.len();
        let mut j = start + 1;
        let sql_mode = self.sql_dollar;
        while j < n {
            if chars[j] == '\\' && (!sql_mode || self.sql_backslash_escape) {
                j += 2;
                continue;
            }
            if chars[j] == quote {
                return (j + 1, true);
            }
            j += 1;
        }
        (n, false)
    }

    /// Scan to the closing triple quote (Python).
    fn scan_triple(&self, chars: &[char], start: usize, quote: char) -> (usize, bool) {
        let n = chars.len();
        let mut j = start;
        while j + 2 < n {
            if chars[j] == quote && chars[j + 1] == quote && chars[j + 2] == quote {
                return (j + 3, true);
            }
            if chars[j] == '\\' {
                j += 2;
                continue;
            }
            j += 1;
        }
        // Check the final triple at the very end.
        if n >= 3 && chars[n - 3] == quote && chars[n - 2] == quote && chars[n - 1] == quote {
            return (n, true);
        }
        (n, false)
    }

    /// Tokenize one line of TOML following Lexilla's `LexTOML`.
    ///
    /// Table headers, dotted/quoted keys, basic/literal/triple strings,
    /// escape sequences, numbers, date/time literals, comments, and operators
    /// are distinguished. The bracket/brace depth is carried in
    /// [`LexState::toml_brace_depth`] so keys in multi-line arrays and inline
    /// tables still tokenize correctly on continuation lines.
    fn tokenize_toml(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.trim_end_matches(['\r', '\n']).chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;
        let mut depth = state.toml_brace_depth as usize;
        let mut seen_visible = false;

        // Continue a multi-line triple-quoted string from the previous line.
        if state.in_triple {
            if let Some(quote) = state.in_string {
                let kind = if quote == '"' {
                    TokenKind::TripleDouble
                } else {
                    TokenKind::TripleSingle
                };
                let mut start = 0usize;
                if state.toml_trim_indent {
                    while start < n && matches!(chars[start], ' ' | '\t') {
                        start += 1;
                    }
                    if start >= n {
                        state.toml_brace_depth = depth.min(u8::MAX as usize) as u8;
                        return (tokens, state);
                    }
                    state.toml_trim_indent = false;
                }
                let (next, closed) =
                    scan_toml_triple_string(&chars, start, start, quote, kind, &mut tokens);
                if chars[..next].iter().any(|ch| !ch.is_whitespace()) {
                    seen_visible = true;
                }
                i = next;
                if closed {
                    state.in_string = None;
                    state.in_triple = false;
                } else {
                    state.toml_trim_indent = quote == '"' && toml_ends_with_continuation(&chars);
                    state.toml_brace_depth = depth.min(u8::MAX as usize) as u8;
                    return (tokens, state);
                }
            } else {
                state.in_triple = false;
            }
        } else {
            state.toml_trim_indent = false;
        }

        while i < n {
            let c = chars[i];
            if matches!(c, ' ' | '\t' | '\r' | '\n') {
                i += 1;
                continue;
            }
            if c == '#' {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                break;
            }
            // A line whose first non-whitespace character is `[` starts a
            // table header (`[table]` / `[[array.of.tables]]`).
            if !seen_visible && depth == 0 && c == '[' {
                let end = scan_toml_table_header(&chars, i);
                tokens.push(Token::new(i, end, TokenKind::Table));
                i = end;
                seen_visible = true;
                continue;
            }
            // The first token on a top-level line is a (possibly dotted or
            // quoted) key.
            if !seen_visible && depth == 0 {
                if c == '"' || c == '\'' || is_toml_unquoted_key_char(c) {
                    let end = scan_toml_dotted_key(&chars, i, &mut tokens);
                    i = end;
                    seen_visible = true;
                    continue;
                }
                // Malformed line start (for example `~~~~ = true`): LexTOML
                // keeps ERROR until the next comment or the end of the line.
                let err_end = chars[i..]
                    .iter()
                    .position(|&ch| ch == '#')
                    .map_or(n, |offset| i + offset);
                let mut token_end = err_end;
                while token_end > i && chars[token_end - 1].is_whitespace() {
                    token_end -= 1;
                }
                tokens.push(Token::new(i, token_end, TokenKind::Error));
                i = err_end;
                seen_visible = true;
                continue;
            }
            if c == '"' || c == '\'' {
                let quote = c;
                let triple = chars
                    .get(i..i + 3)
                    .is_some_and(|slice| slice.iter().all(|&ch| ch == quote));
                if triple {
                    let kind = if quote == '"' {
                        TokenKind::TripleDouble
                    } else {
                        TokenKind::TripleSingle
                    };
                    let (end, closed) =
                        scan_toml_triple_string(&chars, i, i + 3, quote, kind, &mut tokens);
                    i = end;
                    seen_visible = true;
                    if closed {
                        continue;
                    }
                    state.in_string = Some(quote);
                    state.in_triple = true;
                    state.toml_trim_indent = quote == '"' && toml_ends_with_continuation(&chars);
                    state.toml_brace_depth = depth.min(u8::MAX as usize) as u8;
                    return (tokens, state);
                }
                let Some(close) = find_toml_single_line_close(&chars, i, quote) else {
                    tokens.push(Token::new(i, n, TokenKind::StringEol));
                    i = n;
                    seen_visible = true;
                    continue;
                };
                let end = close + 1;
                // Inside an array or inline table, a quoted string followed
                // by `=`, `.`, or `-` is a quoted key.
                if depth > 0 && toml_key_follows(&chars, end) {
                    tokens.push(Token::new(i, end, TokenKind::Key));
                } else if quote == '"' {
                    emit_toml_string_tokens(&chars, i, end, TokenKind::String, &mut tokens);
                } else {
                    tokens.push(Token::new(i, end, TokenKind::Char));
                }
                i = end;
                seen_visible = true;
                continue;
            }
            if c.is_ascii_digit() {
                let (mut end, mut kind) = scan_toml_number_or_datetime(&chars, i);
                while end > i && chars[end - 1].is_whitespace() {
                    end -= 1;
                }
                if depth > 0 && toml_key_follows(&chars, end) {
                    kind = TokenKind::Key;
                }
                tokens.push(Token::new(i, end, kind));
                i = end;
                seen_visible = true;
                continue;
            }
            if is_ident_start(c) {
                let start = i;
                let mut j = i + 1;
                while j < n && is_ident_continue(chars[j]) {
                    j += 1;
                }
                if depth > 0 {
                    // Allow hyphenated bare keys inside inline tables.
                    while j + 1 < n && chars[j] == '-' && is_toml_unquoted_key_char(chars[j + 1]) {
                        j += 2;
                        while j < n && is_ident_continue(chars[j]) {
                            j += 1;
                        }
                    }
                }
                let mut kind = TokenKind::Identifier;
                if depth > 0 && toml_key_follows(&chars, j) {
                    kind = TokenKind::Key;
                } else {
                    let word: String = chars[start..j].iter().collect();
                    if self.keywords.contains(&word.to_ascii_lowercase()) {
                        kind = TokenKind::Keyword;
                    }
                }
                tokens.push(Token::new(start, j, kind));
                i = j;
                seen_visible = true;
                continue;
            }
            if is_toml_operator(c) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                match c {
                    '[' | '{' => depth += 1,
                    ']' | '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                i += 1;
                seen_visible = true;
                continue;
            }
            // Unexpected characters in a value position are marked as ERROR.
            let start = i;
            while i < n {
                let ch = chars[i];
                if ch.is_whitespace()
                    || ch == '#'
                    || ch == '"'
                    || ch == '\''
                    || ch.is_ascii_digit()
                    || is_ident_start(ch)
                    || is_toml_operator(ch)
                {
                    break;
                }
                i += 1;
            }
            if i == start {
                i += 1;
            }
            tokens.push(Token::new(start, i, TokenKind::Error));
            seen_visible = true;
        }

        state.toml_brace_depth = depth.min(u8::MAX as usize) as u8;
        (tokens, state)
    }

    /// Tokenize one line of JSON / JSON5 following Lexilla's `LexJSON`.
    ///
    /// Strings do not continue across lines: an unterminated string becomes
    /// `StringEol` and resets on the next line. Only block comments carry over
    /// (and only for languages that enable them, such as JSON5).
    fn tokenize_json(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        // Continue a block comment from a previous line.
        if state.in_block_comment {
            let end_seq = self.comment_end.as_deref().unwrap_or("*/");
            match find_seq(&chars, 0, end_seq) {
                Some(pos) => {
                    let end = pos + end_seq.chars().count();
                    tokens.push(Token::new(0, end, TokenKind::Comment));
                    state.in_block_comment = false;
                    i = end;
                }
                None => {
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                    return (tokens, state);
                }
            }
        }

        while i < n {
            let c = chars[i];
            if c == '\r' || c == '\n' || c.is_whitespace() {
                i += 1;
                continue;
            }
            if let Some(cl) = self.comment_line.as_deref()
                && !cl.is_empty()
                && starts_with(&chars, i, cl)
            {
                tokens.push(Token::new(i, n, TokenKind::CommentLine));
                i = n;
                continue;
            }
            if let Some(cs) = self.comment_start.as_deref()
                && let Some(ce) = self.comment_end.as_deref()
                && !cs.is_empty()
                && starts_with(&chars, i, cs)
            {
                let start = i + cs.chars().count();
                match find_seq(&chars, start, ce) {
                    Some(pos) => {
                        let end = pos + ce.chars().count();
                        tokens.push(Token::new(i, end, TokenKind::Comment));
                        i = end;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = n;
                    }
                }
                continue;
            }
            if c == '"' || (self.json5_mode && c == '\'') {
                let quote = c;
                if let Some(close) = json_string_close(&chars, i, quote) {
                    let property = json_is_property_name(&chars, i, quote);
                    if json_is_compact_iri(&chars, i + 1, close, quote, &self.keywords2) {
                        tokens.push(Token::new(i, close + 1, TokenKind::CompactIri));
                        i = close + 1;
                        continue;
                    }
                    let base = if property {
                        TokenKind::PropertyName
                    } else if quote == '\'' {
                        TokenKind::Char
                    } else {
                        TokenKind::String
                    };
                    i = self.tokenize_json_string(&chars, i, close, quote, base, &mut tokens);
                    continue;
                }
                // Strings do not span lines; the rest of the line is STRING EOL.
                tokens.push(Token::new(i, n, TokenKind::StringEol));
                i = n;
                continue;
            }
            if matches!(c, '{' | '}' | '[' | ']' | ':' | ',') {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if is_json_word_start(c) {
                let start = i;
                let mut j = i + 1;
                while j < n && is_json_word_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[start..j].iter().collect();
                if self.keywords.contains(word.as_str()) {
                    tokens.push(Token::new(start, j, TokenKind::Keyword));
                    i = j;
                    continue;
                }
                if self.json5_mode {
                    // JSON5 permits unquoted keys and identifiers.
                    i = j;
                    continue;
                }
                // Like LexJSON, an unrecognised bare token is ERROR until EOL.
                tokens.push(Token::new(start, n, TokenKind::Error));
                i = n;
                continue;
            }
            if let Some(end) = json_number_end(&chars, i) {
                tokens.push(Token::new(i, end, TokenKind::Number));
                i = end;
                continue;
            }
            // Like LexJSON, other unexpected characters are ERROR until EOL.
            tokens.push(Token::new(i, n, TokenKind::Error));
            i = n;
        }
        (tokens, state)
    }

    /// Tokenize a closed JSON string spanning `open..=close`, splitting out
    /// escape sequences, URIs and JSON-LD keywords. Returns the next character
    /// index (`chars.len()` after an invalid escape consumes the line).
    fn tokenize_json_string(
        &self,
        chars: &[char],
        open: usize,
        close: usize,
        quote: char,
        base: TokenKind,
        tokens: &mut Vec<Token>,
    ) -> usize {
        let mut segment_start = open;
        let mut j = open + 1;
        while j < close {
            let c = chars[j];
            if c == '\\' {
                match json_escape_len(chars, j, close, quote) {
                    Some(len) => {
                        if j > segment_start {
                            tokens.push(Token::new(segment_start, j, base));
                        }
                        tokens.push(Token::new(j, j + len, TokenKind::EscapeSequence));
                        j += len;
                        segment_start = j;
                    }
                    None => {
                        if j > segment_start {
                            tokens.push(Token::new(segment_start, j, base));
                        }
                        tokens.push(Token::new(j, chars.len(), TokenKind::Error));
                        return chars.len();
                    }
                }
                continue;
            }
            if json_uri_starts_at(chars, j) {
                let start = j;
                let mut end = j;
                while end < close && is_json_uri_char(chars[end]) {
                    end += 1;
                }
                if start > segment_start {
                    tokens.push(Token::new(segment_start, start, base));
                }
                tokens.push(Token::new(start, end, TokenKind::Uri));
                j = end;
                segment_start = end;
                continue;
            }
            if c == '@' {
                let mut end = j;
                let mut word = String::new();
                while end < close && end - j < 50 && is_json_ld_keyword_char(chars[end]) {
                    word.push(chars[end]);
                    end += 1;
                }
                if !word.is_empty() && self.keywords2.contains(word.as_str()) {
                    if j > segment_start {
                        tokens.push(Token::new(segment_start, j, base));
                    }
                    tokens.push(Token::new(j, end, TokenKind::Keyword2));
                    j = end;
                    segment_start = end;
                    continue;
                }
            }
            j += 1;
        }
        if close + 1 > segment_start {
            tokens.push(Token::new(segment_start, close + 1, base));
        }
        close + 1
    }

    fn tokenize_css(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;
        if state.in_block_comment {
            match find_seq(&chars, 0, "*/") {
                Some(pos) => {
                    let end = pos + 2;
                    tokens.push(Token::new(0, end, TokenKind::Comment));
                    state.in_block_comment = false;
                    i = end;
                }
                None => {
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                    return (tokens, state);
                }
            }
        }
        if let Some(quote) = state.in_string {
            let (end, closed) = self.scan_string_body(&chars, 0, quote, false);
            if end > 0 {
                tokens.push(Token::new(0, end, css_string_kind(quote)));
            }
            if closed || !css_string_continues(&chars) {
                state.in_string = None;
            }
            i = end;
        }
        while i < n {
            let c = chars[i];
            if c == '\n' || c == '\r' || c.is_whitespace() {
                i += 1;
                continue;
            }
            if c == '/' && i + 1 < n && chars[i + 1] == '*' {
                match find_seq(&chars, i + 2, "*/") {
                    Some(pos) => {
                        let end = pos + 2;
                        tokens.push(Token::new(i, end, TokenKind::Comment));
                        i = end;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = n;
                    }
                }
                continue;
            }
            if c == '"' || c == '\'' {
                let (end, closed) = self.scan_string(&chars, i, c, false);
                if end > i {
                    tokens.push(Token::new(i, end, css_string_kind(c)));
                }
                if !closed && css_string_continues(&chars) {
                    state.in_string = Some(c);
                }
                i = end.max(i + 1);
                continue;
            }
            let in_decl = state.css_blocks.last().copied().unwrap_or(false);
            let prelude = state.css_at_prelude && !in_decl;
            if c == '@' {
                let mut j = i + 1;
                while j < n && is_css_ident_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[i + 1..j]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                let kind = if word == "media" {
                    TokenKind::Media
                } else {
                    TokenKind::Directive
                };
                tokens.push(Token::new(i, j.max(i + 1), kind));
                state.css_at_prelude = true;
                if is_css_group_at_rule(&word) {
                    state.css_group_at_rule = true;
                }
                i = j.max(i + 1);
                continue;
            }
            if c == '{' {
                let declaration = !state.css_group_at_rule;
                state.css_blocks.push(declaration);
                state.css_group_at_rule = false;
                state.css_at_prelude = false;
                state.css_in_value = false;
                state.css_paren_depth = 0;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if c == '}' {
                state.css_blocks.pop();
                state.css_group_at_rule = false;
                state.css_at_prelude = false;
                state.css_in_value = false;
                state.css_paren_depth = 0;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if c == ';' {
                state.css_in_value = false;
                state.css_group_at_rule = false;
                state.css_at_prelude = false;
                state.css_paren_depth = 0;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if in_decl && c == ':' && !state.css_in_value {
                state.css_in_value = true;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if in_decl && state.css_in_value && c == '!' {
                let mut j = i + 1;
                while j < n && chars[j].is_whitespace() {
                    j += 1;
                }
                let word_start = j;
                while j < n && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let word: String = chars[word_start..j].iter().collect();
                if word.eq_ignore_ascii_case("important") {
                    tokens.push(Token::new(i, j, TokenKind::Important));
                    i = j;
                    continue;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if in_decl && state.css_in_value && c == '#' {
                let mut j = i + 1;
                while j < n && chars[j].is_ascii_hexdigit() {
                    j += 1;
                }
                if j > i + 1 {
                    tokens.push(Token::new(i, j, TokenKind::Value));
                    i = j;
                    continue;
                }
            }
            let number_start = (in_decl && state.css_in_value)
                || prelude
                || (!in_decl && state.css_paren_depth > 0);
            let unsigned_number = c.is_ascii_digit()
                || (c == '.' && i + 1 < n && chars[i + 1].is_ascii_digit())
                || ((c == '-' || c == '+')
                    && i + 1 < n
                    && (chars[i + 1].is_ascii_digit()
                        || (chars[i + 1] == '.' && i + 2 < n && chars[i + 2].is_ascii_digit())));
            if number_start && unsigned_number {
                let mut j = i;
                if chars[j] == '-' || chars[j] == '+' {
                    j += 1;
                }
                while j < n && chars[j].is_ascii_digit() {
                    j += 1;
                }
                if j < n && chars[j] == '.' {
                    j += 1;
                    while j < n && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                }
                if j < n && (chars[j] == 'e' || chars[j] == 'E') {
                    let mut exponent = j + 1;
                    if exponent < n && (chars[exponent] == '+' || chars[exponent] == '-') {
                        exponent += 1;
                    }
                    let digits_start = exponent;
                    while exponent < n && chars[exponent].is_ascii_digit() {
                        exponent += 1;
                    }
                    if exponent > digits_start {
                        j = exponent;
                    }
                }
                if j < n && chars[j] == '%' {
                    j += 1;
                } else {
                    while j < n && chars[j].is_ascii_alphabetic() {
                        j += 1;
                    }
                }
                tokens.push(Token::new(i, j, TokenKind::Value));
                i = j;
                continue;
            }
            if !in_decl && c == '.' && i + 1 < n && is_css_ident_start(chars[i + 1]) {
                let mut j = i + 1;
                while j < n && is_css_ident_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Class));
                i = j;
                continue;
            }
            if !in_decl && c == '#' && i + 1 < n && is_css_ident_start(chars[i + 1]) {
                let mut j = i + 1;
                while j < n && is_css_ident_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Id));
                i = j;
                continue;
            }
            if !in_decl && c == ':' && !prelude {
                let double = i + 1 < n && chars[i + 1] == ':';
                let name_start = i + if double { 2 } else { 1 };
                let mut j = name_start;
                if j < n && is_css_ident_start(chars[j]) {
                    while j < n && is_css_ident_char(chars[j]) {
                        j += 1;
                    }
                    let name: String = chars[name_start..j]
                        .iter()
                        .collect::<String>()
                        .to_ascii_lowercase();
                    // CSS's `type5` list holds legacy pseudo-elements and
                    // `type3` the known pseudo-elements.
                    let kind = if double {
                        if self.types3.contains(&name) {
                            TokenKind::PseudoElement
                        } else {
                            TokenKind::UnknownPseudo
                        }
                    } else if self.keywords2.contains(&name) {
                        TokenKind::Pseudo
                    } else if self.types5.contains(&name) {
                        TokenKind::LegacyPseudoElement
                    } else {
                        TokenKind::UnknownPseudo
                    };
                    tokens.push(Token::new(i, j, kind));
                    i = j;
                    continue;
                }
            }
            if !in_decl && c == '[' {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                let mut j = i + 1;
                let mut expect_value = false;
                while j < n && chars[j] != ']' {
                    let ch = chars[j];
                    if ch.is_whitespace() {
                        j += 1;
                        continue;
                    }
                    if ch == '"' || ch == '\'' {
                        let (end, _) = self.scan_string(&chars, j, ch, false);
                        let kind = if ch == '"' {
                            TokenKind::String
                        } else {
                            TokenKind::Char
                        };
                        if end > j {
                            tokens.push(Token::new(j, end, kind));
                        }
                        j = end.max(j + 1);
                        expect_value = false;
                        continue;
                    }
                    if matches!(ch, '=' | '~' | '|' | '^' | '$' | '*' | '!' | '<' | '>') {
                        let mut end = j + 1;
                        if end < n && chars[end] == '=' {
                            end += 1;
                        }
                        tokens.push(Token::new(j, end, TokenKind::Operator));
                        expect_value = chars[end - 1] == '=';
                        j = end;
                        continue;
                    }
                    if is_css_ident_start(ch) {
                        let start = j;
                        let mut end = j + 1;
                        while end < n && is_css_ident_char(chars[end]) {
                            end += 1;
                        }
                        let kind = if expect_value {
                            TokenKind::Value
                        } else {
                            TokenKind::Attribute
                        };
                        tokens.push(Token::new(start, end, kind));
                        j = end;
                        expect_value = false;
                        continue;
                    }
                    j += 1;
                }
                if j < n {
                    tokens.push(Token::new(j, j + 1, TokenKind::Operator));
                    j += 1;
                }
                i = j;
                continue;
            }
            let ident_start_ok = is_css_ident_start(c)
                && (c != '-' || (i + 1 < n && is_css_ident_start(chars[i + 1])));
            if ident_start_ok {
                let mut j = i + 1;
                while j < n && is_css_ident_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[i..j].iter().collect();
                let lower = word.to_ascii_lowercase();
                if word.starts_with("--") {
                    tokens.push(Token::new(i, j, TokenKind::Variable));
                } else if in_decl && !state.css_in_value {
                    let mut next = j;
                    while next < n && chars[next].is_whitespace() {
                        next += 1;
                    }
                    if next < n && chars[next] == ':' {
                        let kind = if self.keywords.contains(&lower) {
                            TokenKind::Identifier
                        } else {
                            TokenKind::UnknownIdentifier
                        };
                        tokens.push(Token::new(i, j, kind));
                    } else {
                        tokens.push(Token::new(i, j, TokenKind::Value));
                    }
                } else if in_decl && state.css_in_value {
                    tokens.push(Token::new(i, j, TokenKind::Value));
                } else if prelude {
                    let kind = if self.keywords.contains(&lower) {
                        TokenKind::Identifier
                    } else {
                        TokenKind::Value
                    };
                    tokens.push(Token::new(i, j, kind));
                } else if state.css_paren_depth > 0 {
                    tokens.push(Token::new(i, j, TokenKind::Value));
                } else {
                    tokens.push(Token::new(i, j, TokenKind::Tag));
                }
                i = j;
                continue;
            }
            if !in_decl && !prelude && c == '*' {
                tokens.push(Token::new(i, i + 1, TokenKind::Tag));
                i += 1;
                continue;
            }
            if matches!(
                c,
                '{' | '}'
                    | ':'
                    | ','
                    | ';'
                    | '.'
                    | '#'
                    | '!'
                    | '@'
                    | '*'
                    | '>'
                    | '+'
                    | '='
                    | '~'
                    | '|'
                    | '['
                    | ']'
                    | '('
                    | ')'
                    | '/'
                    | '-'
                    | '&'
                    | '$'
                    | '^'
            ) {
                if c == '(' {
                    state.css_paren_depth = state.css_paren_depth.saturating_add(1);
                } else if c == ')' {
                    state.css_paren_depth = state.css_paren_depth.saturating_sub(1);
                }
                let mut j = i + 1;
                if j < n
                    && chars[j] == '='
                    && matches!(c, '!' | '~' | '|' | '^' | '$' | '*' | '<' | '>' | '=')
                {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Operator));
                i = j;
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }

    fn tokenize_markup(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < n {
            // Inside an embedded language: tokenize the code, then the closer.
            if state.embedded != Embedded::None {
                let was_php = state.embedded == Embedded::Php;
                let marker: &str = match state.embedded {
                    Embedded::Script => "</script",
                    Embedded::Style => "</style",
                    Embedded::Php => "?>",
                    Embedded::None => unreachable!(),
                };
                let end = if was_php {
                    find_php_close_tag(&chars, i, &state)
                } else {
                    find_seq_ascii_case_insensitive(&chars, i, marker)
                }
                .unwrap_or(n);
                if end > i {
                    match state.embedded {
                        Embedded::Style => {
                            if let Some(css) = self.embedded_css.as_deref() {
                                tokenize_embedded_with(
                                    css,
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                    Embedded::Style,
                                );
                            } else {
                                self.tokenize_embedded_code(
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                );
                            }
                        }
                        Embedded::Script => {
                            if let Some(js) = self.embedded_js.as_deref() {
                                tokenize_embedded_with(
                                    js,
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                    Embedded::Script,
                                );
                            } else {
                                self.tokenize_embedded_code(
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                );
                            }
                        }
                        Embedded::Php => {
                            if let Some(php) = self.embedded_php.as_deref() {
                                tokenize_embedded_with(
                                    php,
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                    Embedded::Php,
                                );
                            } else {
                                self.tokenize_embedded_code(
                                    &chars,
                                    i,
                                    end,
                                    &mut state,
                                    &mut tokens,
                                );
                            }
                        }
                        Embedded::None => {
                            self.tokenize_embedded_code(&chars, i, end, &mut state, &mut tokens);
                        }
                    }
                }
                if end < n {
                    let e = if was_php {
                        end + 2
                    } else {
                        let mut j = end;
                        while j < n && chars[j] != '>' {
                            j += 1;
                        }
                        if j < n {
                            j += 1;
                        }
                        j
                    };
                    let kind = if was_php {
                        TokenKind::QuestionMark
                    } else {
                        TokenKind::TagEnd
                    };
                    let embedded = if was_php {
                        Embedded::Php
                    } else {
                        Embedded::None
                    };
                    tokens.push(Token {
                        start: end,
                        end: e,
                        kind,
                        embedded,
                    });
                    state.reset_embedded_code_state();
                    state.embedded = Embedded::None;
                    i = e;
                } else {
                    i = n;
                }
                continue;
            }
            if state.in_cdata {
                match find_seq(&chars, 0, "]]>") {
                    Some(pos) => {
                        let e = pos + 3;
                        tokens.push(Token::new(0, e, TokenKind::CData));
                        state.in_cdata = false;
                        i = e;
                    }
                    None => {
                        if n > 0 {
                            tokens.push(Token::new(0, n, TokenKind::CData));
                        }
                        i = n;
                    }
                }
                continue;
            }
            if let Some(mut depth) = state.markup_declaration_depth {
                let mut j = 0;
                while j < n {
                    match chars[j] {
                        '[' => depth = depth.saturating_add(1),
                        ']' => depth = depth.saturating_sub(1),
                        '>' if depth == 0 => {
                            j += 1;
                            break;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if j > 0 {
                    tokens.push(Token::new(0, j, TokenKind::Directive));
                }
                state.markup_declaration_depth = if depth == 0 && j > 0 && chars[j - 1] == '>' {
                    None
                } else {
                    Some(depth)
                };
                i = j;
                continue;
            }
            if state.in_block_comment {
                match find_seq(&chars, i, "-->") {
                    Some(pos) => {
                        let e = pos + 3;
                        tokens.push(Token::new(i, e, TokenKind::Comment));
                        i = e;
                        state.in_block_comment = false;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        i = n;
                    }
                }
                continue;
            }
            if starts_with(&chars, i, "<!--") {
                match find_seq(&chars, i + 4, "-->") {
                    Some(pos) => {
                        let e = pos + 3;
                        tokens.push(Token::new(i, e, TokenKind::Comment));
                        i = e;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = n;
                    }
                }
                continue;
            }
            if starts_with(&chars, i, "<![CDATA[") {
                match find_seq(&chars, i + 9, "]]>") {
                    Some(pos) => {
                        let end = pos + 3;
                        tokens.push(Token::new(i, end, TokenKind::CData));
                        i = end;
                    }
                    None => {
                        tokens.push(Token::new(i, n, TokenKind::CData));
                        state.in_cdata = true;
                        i = n;
                    }
                }
                continue;
            }
            if chars[i] == '<' {
                if starts_with(&chars, i, "<!") {
                    let mut depth = 0u8;
                    let mut j = i + 2;
                    let mut ended = false;
                    while j < n {
                        match chars[j] {
                            '[' => depth = depth.saturating_add(1),
                            ']' => depth = depth.saturating_sub(1),
                            '>' if depth == 0 => {
                                j += 1;
                                ended = true;
                                break;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Directive));
                    if !ended {
                        state.markup_declaration_depth = Some(depth);
                    }
                    i = j;
                    continue;
                }
                // PHP opening tag (but `<?xml` / processing instructions are
                // markup directives, not PHP).
                if starts_with(&chars, i, "<?") {
                    let is_php = starts_with_ascii_case_insensitive(&chars, i, "<?php")
                        || starts_with(&chars, i, "<?=");
                    if is_php {
                        let e = i + if starts_with_ascii_case_insensitive(&chars, i, "<?php") {
                            5
                        } else {
                            3
                        };
                        tokens.push(Token {
                            start: i,
                            end: e,
                            kind: TokenKind::QuestionMark,
                            embedded: Embedded::Php,
                        });
                        state.reset_embedded_code_state();
                        state.embedded = Embedded::Php;
                        i = e;
                        continue;
                    }
                    let end = find_seq(&chars, i + 2, "?>")
                        .map(|pos| pos + 2)
                        .unwrap_or_else(|| {
                            let mut j = i + 2;
                            while j < n && chars[j] != '>' {
                                j += 1;
                            }
                            if j < n { j + 1 } else { n }
                        });
                    tokens.push(Token::new(i, end, TokenKind::Directive));
                    i = end;
                    continue;
                }
                let is_close = chars.get(i + 1) == Some(&'/');
                let name_start = i + if is_close { 2 } else { 1 };
                if name_start >= n || !is_tag_name_start(chars[name_start]) {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    i += 1;
                    continue;
                }
                let mut k = name_start;
                while k < n && is_tag_name_char(chars[k]) {
                    k += 1;
                }
                let name: String = chars[name_start..k].iter().collect();
                if is_close {
                    let mut j = k;
                    while j < n && chars[j] != '>' {
                        j += 1;
                    }
                    if j < n {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::TagEnd));
                    i = j;
                    continue;
                }
                tokens.push(Token::new(i, k, TokenKind::Tag));
                i = k;
                let mut self_closing = false;
                let mut expect_value = false;
                while i < n {
                    let c = chars[i];
                    if c == '\n' || c == '\r' {
                        i += 1;
                        continue;
                    }
                    if c.is_whitespace() {
                        i += 1;
                        continue;
                    }
                    if c == '>' {
                        tokens.push(Token::new(i, i + 1, TokenKind::Tag));
                        i += 1;
                        break;
                    }
                    if c == '/' && i + 1 < n && chars[i + 1] == '>' {
                        tokens.push(Token::new(i, i + 2, TokenKind::Tag));
                        self_closing = true;
                        i += 2;
                        break;
                    }
                    if c == '=' {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        expect_value = true;
                        i += 1;
                        continue;
                    }
                    if c == '"' || c == '\'' {
                        let (end, _) = self.scan_string(&chars, i, c, false);
                        let kind = if c == '"' {
                            TokenKind::String
                        } else {
                            TokenKind::Char
                        };
                        if end > i {
                            tokens.push(Token::new(i, end, kind));
                        }
                        i = end.max(i + 1);
                        expect_value = false;
                        continue;
                    }
                    if c == '/' {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        i += 1;
                        expect_value = false;
                        continue;
                    }
                    let start = i;
                    let mut end = i + 1;
                    while end < n {
                        let ch = chars[end];
                        if ch.is_whitespace() || matches!(ch, '=' | '>' | '<' | '"' | '\'') {
                            break;
                        }
                        if ch == '/' && end + 1 < n && chars[end + 1] == '>' {
                            break;
                        }
                        end += 1;
                    }
                    let kind = if expect_value {
                        TokenKind::Value
                    } else {
                        TokenKind::Attribute
                    };
                    tokens.push(Token::new(start, end, kind));
                    i = end;
                    expect_value = false;
                }
                if !self_closing {
                    match name.to_ascii_lowercase().as_str() {
                        "script" => {
                            state.reset_embedded_code_state();
                            state.embedded = Embedded::Script;
                        }
                        "style" => {
                            state.reset_embedded_code_state();
                            state.embedded = Embedded::Style;
                        }
                        _ => {}
                    }
                }
                continue;
            }
            if chars[i] == '&' {
                let mut j = i + 1;
                if j < n && chars[j] == '#' {
                    j += 1;
                    if j < n && (chars[j] == 'x' || chars[j] == 'X') {
                        j += 1;
                    }
                }
                let name_start = j;
                while j < n && chars[j].is_ascii_alphanumeric() {
                    j += 1;
                }
                if j > name_start && j < n && chars[j] == ';' && j - i <= 32 {
                    tokens.push(Token::new(i, j + 1, TokenKind::Entity));
                    i = j + 1;
                } else {
                    i += 1;
                }
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }

    /// Tokenize embedded code (`<script>` / `<style>` / `<?php ?>`) with
    /// comment / string / number rules; block comments carry across lines.
    fn tokenize_embedded_code(
        &self,
        chars: &[char],
        start: usize,
        end: usize,
        state: &mut LexState,
        tokens: &mut Vec<Token>,
    ) {
        let embedded = state.embedded;
        let first_token = tokens.len();
        let seg = &chars[..end];
        let mut i = start;
        while i < end {
            if state.in_block_comment {
                match find_seq(seg, i, "*/") {
                    Some(pos) => {
                        tokens.push(Token::new(i, pos + 2, TokenKind::Comment));
                        i = pos + 2;
                        state.in_block_comment = false;
                    }
                    None => {
                        tokens.push(Token::new(i, end, TokenKind::Comment));
                        i = end;
                    }
                }
                continue;
            }
            let c = chars[i];
            if c == '/' && i + 1 < end && chars[i + 1] == '*' {
                match find_seq(seg, i + 2, "*/") {
                    Some(pos) => {
                        tokens.push(Token::new(i, pos + 2, TokenKind::Comment));
                        i = pos + 2;
                    }
                    None => {
                        tokens.push(Token::new(i, end, TokenKind::Comment));
                        state.in_block_comment = true;
                        i = end;
                    }
                }
                continue;
            }
            if c == '/'
                && i + 1 < end
                && chars[i + 1] == '/'
                && matches!(embedded, Embedded::Script | Embedded::Php)
            {
                tokens.push(Token::new(i, end, TokenKind::CommentLine));
                i = end;
                continue;
            }
            if c == '#' && embedded == Embedded::Php {
                tokens.push(Token::new(i, end, TokenKind::CommentLine));
                i = end;
                continue;
            }
            if c == '"' || c == '\'' {
                let (e, _) = self.scan_string(seg, i, c, false);
                tokens.push(Token::new(i, e, TokenKind::String));
                i = e;
                continue;
            }
            if c.is_ascii_digit() {
                let e = scan_number(seg, i);
                tokens.push(Token::new(i, e, TokenKind::Number));
                i = e;
                continue;
            }
            i += 1;
        }
        for token in &mut tokens[first_token..] {
            token.embedded = embedded;
        }
    }

    fn tokenize_markdown(&self, line: &str) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        // Headings: leading `#`+ → the whole line is a heading.
        let trimmed = chars.iter().take_while(|c| **c == ' ').count();
        if chars.get(trimmed) == Some(&'#') {
            tokens.push(Token::new(0, n, TokenKind::Keyword));
            return (tokens, LexState::default());
        }
        let mut i = 0;
        while i < n {
            match chars[i] {
                '`' => {
                    let mut j = i + 1;
                    while j < n && chars[j] != '`' {
                        j += 1;
                    }
                    if j < n {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::String));
                    i = j;
                }
                '*' | '_' => {
                    let mut j = i;
                    while j < n && (chars[j] == '*' || chars[j] == '_') {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Operator));
                    i = j;
                }
                _ => i += 1,
            }
        }
        (tokens, LexState::default())
    }

    /// Tokenize one makefile line following Lexilla's `LexMake` token classes.
    /// Targets use `TARGET`, assignments and variable references use
    /// `IDENTIFIER`, directives use `PREPROCESSOR`, delimiters use `OPERATOR`,
    /// and unclosed variable references become `IDEOL`.
    fn tokenize_make(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        let mut tokens = Vec::new();
        if end == 0 {
            return (tokens, state);
        }

        // Continue a `define ... endef` block; its body behaves like recipe
        // text (only variable references are highlighted).
        if state.in_make_define {
            let mut i = 0;
            while i < end && chars[i].is_whitespace() {
                i += 1;
            }
            if let Some((word_end, "endef")) = make_directive_at(&chars, i, end) {
                tokens.push(Token::new(i, word_end, TokenKind::Preprocessor));
                state.in_make_define = false;
                scan_make_rest(&chars, word_end, end, &mut tokens);
            } else {
                scan_make_references(&chars, 0, end, &mut tokens);
            }
            return (tokens, state);
        }

        // A leading tab marks a recipe line in make syntax; `LexMake` leaves
        // it unclassified except for variable references (and `IDEOL` for an
        // unclosed reference).
        if chars.first() == Some(&'\t') {
            scan_make_references(&chars, 0, end, &mut tokens);
            return (tokens, state);
        }

        let mut i = 0;
        while i < end && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= end {
            return (tokens, state);
        }
        if chars[i] == '#' {
            tokens.push(Token::new(i, end, TokenKind::Comment));
            return (tokens, state);
        }
        if chars[i] == '!' {
            tokens.push(Token::new(i, end, TokenKind::Preprocessor));
            return (tokens, state);
        }

        let mut allow_lhs = true;
        if let Some((word_end, word)) = make_directive_at(&chars, i, end) {
            tokens.push(Token::new(i, word_end, TokenKind::Preprocessor));
            i = word_end;
            let mut control_word = word;
            if matches!(word, "else" | "override" | "export") {
                let mut next = i;
                while next < end && chars[next].is_whitespace() {
                    next += 1;
                }
                if let Some((next_end, next_word)) = make_directive_at(&chars, next, end)
                    && match word {
                        "else" => matches!(next_word, "ifeq" | "ifneq" | "ifdef" | "ifndef"),
                        "override" | "export" => next_word == "define",
                        _ => false,
                    }
                {
                    tokens.push(Token::new(next, next_end, TokenKind::Preprocessor));
                    i = next_end;
                    control_word = next_word;
                }
            }
            if control_word == "define" {
                state.in_make_define = true;
            } else if control_word == "endef" {
                state.in_make_define = false;
            }
            allow_lhs = matches!(
                control_word,
                "export" | "override" | "unexport" | "private" | "define"
            );
        }

        if allow_lhs && let Some(delimiter) = find_make_lhs_delimiter(&chars, i, end) {
            if delimiter.lhs_end > delimiter.lhs_start {
                if delimiter.target {
                    scan_make_target_lhs(
                        &chars,
                        delimiter.lhs_start,
                        delimiter.lhs_end,
                        &mut tokens,
                    );
                } else {
                    tokens.push(Token::new(
                        delimiter.lhs_start,
                        delimiter.lhs_end,
                        TokenKind::Identifier,
                    ));
                }
            }
            tokens.push(Token::new(
                delimiter.pos,
                delimiter.op_end,
                TokenKind::Operator,
            ));
            i = delimiter.op_end;
        }

        scan_make_rest(&chars, i, end, &mut tokens);
        (tokens, state)
    }

    /// Tokenize one line of a diff / patch file following Lexilla's
    /// `LexDiff` (`StyleForLine`).
    ///
    /// Like upstream, each line receives a single style covering the whole
    /// line and no state is carried across lines. `diff ` / `Index: ` lines
    /// are `COMMAND`, `---` / `+++` / `***` / `====` / `? ` file markers are
    /// `HEADER`, hunk positions (`@@ ... @@`, context-diff position markers,
    /// `@...`, and lines starting with a digit) are `POSITION`, `-` / `<`
    /// lines are `DELETED`, `+` / `>` lines are `ADDED`, `!` lines (upstream
    /// `CHANGED`) are `COMMAND`, and other non-space-prefixed lines (such as
    /// `Only in ...` or `Binary files ... differ`) are `COMMENT`. Context
    /// lines starting with a space stay in the default style.
    fn tokenize_diff(&self, line: &str, state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        let mut tokens = Vec::new();
        if end == 0 {
            return (tokens, state);
        }
        let text: String = chars[..end].iter().collect();
        let kind = diff_line_kind(&text);
        if kind != TokenKind::Default {
            tokens.push(Token::new(0, end, kind));
        }
        (tokens, state)
    }

    /// Tokenize one line of a LaTeX document following Lexilla's
    /// `LexLaTeX`.
    ///
    /// `%` starts a line comment (`COMMENT`), `\command` is a `COMMAND`,
    /// `\#` / `\$` / `\%` / `\ ` (and the other special characters) are
    /// `SPECIAL CHAR`, and other `\x` pairs are `SHORT COMMAND` (`\(` /
    /// `\)` toggle inline math, `\[` / `\]` and `$$` toggle display math).
    /// `\begin{env}` / `\end{env}` emit `TAG OPENING` / `TAG CLOSING`;
    /// `math`, the standard math environments, `comment`, `verbatim`, and
    /// `lstlisting` switch the persistent state carried in [`LexState`].
    /// Command optional arguments (`[...]`) are `COMMAND OPTIONAL ARGUMENT`
    /// and inline `\verb<delim>...<delim>` bodies are `VERBATIM SEGMENT`.
    /// Invalid tags and unterminated `\verb` segments or trailing
    /// backslashes are `Error` (`SYNTAX ERROR`).
    fn tokenize_latex(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = {
            let all: Vec<char> = line.chars().collect();
            let end = all
                .iter()
                .rposition(|ch| !matches!(ch, '\r' | '\n'))
                .map_or(0, |pos| pos + 1);
            all[..end].to_vec()
        };
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut mode = state.latex_math_mode.min(2);
        let mut i = 0usize;

        // Continue a `\begin{comment}` block from a previous line.
        if state.latex_block_comment {
            match consume_latex_block_region(
                &chars,
                0,
                &["comment"],
                TokenKind::CommentBlock,
                &mut tokens,
            ) {
                Some(next) => {
                    state.latex_block_comment = false;
                    i = next;
                }
                None => {
                    state.latex_math_mode = mode;
                    return (tokens, state);
                }
            }
        }
        // Continue a `\begin{verbatim}` / `\begin{lstlisting}` block.
        if state.latex_verbatim_env {
            match consume_latex_block_region(
                &chars,
                0,
                &["verbatim", "lstlisting"],
                TokenKind::VerbatimSegment,
                &mut tokens,
            ) {
                Some(next) => {
                    state.latex_verbatim_env = false;
                    i = next;
                }
                None => {
                    state.latex_math_mode = mode;
                    return (tokens, state);
                }
            }
        }
        // Continue a multi-line command optional argument until `]`. A
        // special character before `]` cancels the optional argument and the
        // line is re-tokenized normally (tokens already emitted for earlier
        // lines cannot be reverted in a line-by-line lexer).
        if state.latex_cmdopt {
            let close = (i..n).find(|&j| chars[j] == ']');
            let invalid =
                (i..close.unwrap_or(n)).any(|j| chars[j] > ' ' && latex_is_special(chars[j]));
            if invalid {
                state.latex_cmdopt = false;
            } else if let Some(pos) = close {
                tokens.push(Token::new(i, pos + 1, TokenKind::CommandOptionalArgument));
                state.latex_cmdopt = false;
                i = pos + 1;
            } else {
                if i < n {
                    tokens.push(Token::new(i, n, TokenKind::CommandOptionalArgument));
                }
                state.latex_math_mode = mode;
                return (tokens, state);
            }
        }

        while i < n {
            let c = chars[i];
            if c == '%' {
                tokens.push(Token::new(i, n, TokenKind::Comment));
                break;
            }
            if c == '$' {
                match mode {
                    0 => {
                        if chars.get(i + 1) == Some(&'$') {
                            tokens.push(Token::new(i, i + 2, TokenKind::ShortCommand));
                            mode = 2;
                            i += 2;
                        } else {
                            tokens.push(Token::new(i, i + 1, TokenKind::ShortCommand));
                            mode = 1;
                            i += 1;
                        }
                    }
                    1 => {
                        tokens.push(Token::new(i, i + 1, TokenKind::ShortCommand));
                        mode = 0;
                        i += 1;
                    }
                    _ => {
                        if chars.get(i + 1) == Some(&'$') {
                            tokens.push(Token::new(i, i + 2, TokenKind::ShortCommand));
                            mode = 0;
                            i += 2;
                        } else {
                            tokens.push(Token::new(i, i + 1, TokenKind::ShortCommand));
                            i += 1;
                        }
                    }
                }
                continue;
            }
            if c == '\\' {
                let start = i;
                let Some(&next) = chars.get(i + 1) else {
                    tokens.push(Token::new(start, start + 1, TokenKind::Error));
                    i += 1;
                    continue;
                };
                if next.is_ascii_alphabetic() {
                    let mut end = i + 1;
                    while end < n && chars[end].is_ascii_alphabetic() {
                        end += 1;
                    }
                    tokens.push(Token::new(start, end, TokenKind::Command));
                    i = end;
                    match latex_scan_cmdopt(&chars, i) {
                        LatexCmdOpt::Complete(close) => {
                            tokens.push(Token::new(
                                i,
                                close + 1,
                                TokenKind::CommandOptionalArgument,
                            ));
                            i = close + 1;
                            continue;
                        }
                        LatexCmdOpt::Open => {
                            if i < n {
                                tokens.push(Token::new(i, n, TokenKind::CommandOptionalArgument));
                            }
                            state.latex_cmdopt = true;
                            break;
                        }
                        LatexCmdOpt::None => {}
                    }
                    if latex_command_is(&chars, start, end, "begin") {
                        match latex_tag_match(&chars, i) {
                            Ok(tag) => {
                                tokens.push(Token::new(i, tag.end, TokenKind::TagOpening));
                                i = tag.end;
                                if tag.name == "verbatim" || tag.name == "lstlisting" {
                                    state.latex_verbatim_env = true;
                                    match consume_latex_block_region(
                                        &chars,
                                        i,
                                        &["verbatim", "lstlisting"],
                                        TokenKind::VerbatimSegment,
                                        &mut tokens,
                                    ) {
                                        Some(next) => {
                                            state.latex_verbatim_env = false;
                                            i = next;
                                        }
                                        None => {
                                            break;
                                        }
                                    }
                                } else if tag.name == "comment" {
                                    state.latex_block_comment = true;
                                    match consume_latex_block_region(
                                        &chars,
                                        i,
                                        &["comment"],
                                        TokenKind::CommentBlock,
                                        &mut tokens,
                                    ) {
                                        Some(next) => {
                                            state.latex_block_comment = false;
                                            i = next;
                                        }
                                        None => {
                                            break;
                                        }
                                    }
                                } else if tag.name == "math" && mode == 0 {
                                    mode = 1;
                                } else if latex_is_math_env(&tag.name) && mode == 0 {
                                    mode = 2;
                                }
                            }
                            Err(error_end) => {
                                if error_end > i {
                                    tokens.push(Token::new(i, error_end, TokenKind::Error));
                                }
                                i = error_end.max(i);
                                continue;
                            }
                        }
                    } else if latex_command_is(&chars, start, end, "end") {
                        match latex_tag_match(&chars, i) {
                            Ok(tag) => {
                                tokens.push(Token::new(i, tag.end, TokenKind::TagClosing));
                                if (mode == 1 && tag.name == "math")
                                    || (mode == 2 && latex_is_math_env(&tag.name))
                                {
                                    mode = 0;
                                }
                                i = tag.end;
                            }
                            Err(error_end) => {
                                if error_end > i {
                                    tokens.push(Token::new(i, error_end, TokenKind::Error));
                                }
                                i = error_end.max(i);
                                continue;
                            }
                        }
                    } else if latex_command_is(&chars, start, end, "verb")
                        && i < n
                        && chars[i] != '*'
                        && chars[i] != ' '
                    {
                        let delim = chars[i];
                        if let Some(rel) = chars[i + 1..].iter().position(|&ch| ch == delim) {
                            let close_end = i + 1 + rel + 1;
                            tokens.push(Token::new(i, close_end, TokenKind::VerbatimSegment));
                            i = close_end;
                        } else {
                            tokens.push(Token::new(i, n, TokenKind::Error));
                            break;
                        }
                    }
                    continue;
                }
                if latex_is_special(next) {
                    tokens.push(Token::new(start, start + 2, TokenKind::SpecialChar));
                    i = start + 2;
                    continue;
                }
                if next.is_ascii() {
                    tokens.push(Token::new(start, start + 2, TokenKind::ShortCommand));
                    if mode == 0 {
                        if next == '(' {
                            mode = 1;
                        } else if next == '[' {
                            mode = 2;
                        }
                    } else if mode == 1 {
                        if next == ')' {
                            mode = 0;
                        }
                    } else if mode == 2 && next == ']' {
                        mode = 0;
                    }
                    i = start + 2;
                    continue;
                }
                if mode > 0 {
                    let kind = if mode == 1 {
                        TokenKind::MathInline
                    } else {
                        TokenKind::MathBlock
                    };
                    tokens.push(Token::new(start, start + 1, kind));
                }
                i = start + 1;
                continue;
            }
            if mode > 0 {
                let kind = if mode == 1 {
                    TokenKind::MathInline
                } else {
                    TokenKind::MathBlock
                };
                let start = i;
                i += 1;
                while i < n && !matches!(chars[i], '\\' | '$' | '%') {
                    i += 1;
                }
                tokens.push(Token::new(start, i, kind));
            } else {
                i += 1;
            }
        }
        state.latex_math_mode = mode;
        (tokens, state)
    }

    /// Tokenize one line of MATLAB following Lexilla's `LexMatlab`.
    ///
    /// `%` starts line comments and `%{ ... %}` starts a nested block comment
    /// (the marker must be the first non-space text with only trailing
    /// whitespace). Single-quoted strings use `''` escaping, `'` after a
    /// value is a transpose operator, and double-quoted strings use the
    /// separate `DOUBLE QUOTE STRING` style without avoiding `""` (upstream
    /// treats each `"..."` pair as its own string). `!` (except `!=`) starts a
    /// command line, `...` is a continuation comment (upstream styles the
    /// first `.` as an operator and the remainder as a comment), numbers use
    /// LexMatlab's permissive continuation characters, `end` inside brackets
    /// is coloured as `NUMBER`, and `arguments` / class `properties` /
    /// `methods` / `events` keywords are recognised using the keyword fold
    /// and scope state carried across lines. Block-comment depth and the
    /// related scope flags live in [`LexState`]; unterminated strings stay in
    /// their string style until the line end and do not carry over (upstream
    /// has no error or string-EOL style).
    fn tokenize_matlab(&self, line: &str, state: LexState) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut comment_depth = state.matlab_comment_depth;
        let mut folding_level = state.matlab_fold_level;
        let mut allow_end_op = state.matlab_allow_end_op;
        let mut expecting_arguments_block = state.matlab_expecting_arguments_block;
        let mut in_arguments_scope = state.matlab_in_arguments_scope;
        let mut in_class_scope = state.matlab_in_class_scope;
        let mut i = 0usize;
        let mut transpose = false;
        let mut func_declaration_line = false;

        // Continue a nested block comment (`%{ ... %}`) from a previous line.
        if comment_depth > 0 {
            match matlab_comment_marker(&chars) {
                Some((_, '{')) => {
                    comment_depth += 1;
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                }
                Some((pos, '}')) => {
                    comment_depth -= 1;
                    let end = if comment_depth == 0 { pos + 2 } else { n };
                    if end > 0 {
                        tokens.push(Token::new(0, end, TokenKind::Comment));
                    }
                }
                _ => {
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                }
            }
            return (
                tokens,
                save_matlab_state(
                    state,
                    comment_depth,
                    folding_level,
                    allow_end_op,
                    expecting_arguments_block,
                    in_arguments_scope,
                    in_class_scope,
                ),
            );
        }

        while i < n {
            if folding_level == 0 && in_class_scope {
                in_class_scope = false;
            }
            let ch = chars[i];
            if i > 0 && chars[i - 1] == ';' {
                func_declaration_line = false;
            }
            if ch == '%' {
                let first_nonspace = chars[..i].iter().all(|c| is_matlab_space(*c));
                if first_nonspace && matlab_comment_marker(&chars) == Some((i, '{')) {
                    comment_depth = 1;
                }
                tokens.push(Token::new(i, n, TokenKind::Comment));
                break;
            }
            if is_matlab_space(ch) {
                transpose = false;
                i += 1;
                continue;
            }
            if ch == '!' && chars.get(i + 1) != Some(&'=') {
                tokens.push(Token::new(i, n, TokenKind::Command));
                if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                    expecting_arguments_block = false;
                }
                break;
            }
            if ch == '\'' {
                if transpose {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                        expecting_arguments_block = false;
                    }
                    i += 1;
                    continue;
                }
                let start = i;
                let mut j = i + 1;
                while j < n {
                    if chars[j] == '\'' {
                        if chars.get(j + 1) == Some(&'\'') {
                            j += 2;
                            continue;
                        }
                        j += 1;
                        break;
                    }
                    j += 1;
                }
                tokens.push(Token::new(start, j, TokenKind::String));
                transpose = false;
                if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                    expecting_arguments_block = false;
                }
                i = j;
                continue;
            }
            if ch == '"' {
                let start = i;
                let mut j = i + 1;
                while j < n && chars[j] != '"' {
                    j += 1;
                }
                if j < n {
                    j += 1;
                }
                tokens.push(Token::new(start, j, TokenKind::DoubleQuoteString));
                if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                    expecting_arguments_block = false;
                }
                i = j;
                continue;
            }
            if ch.is_ascii_digit()
                || (ch == '.' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()))
            {
                let start = i;
                let mut j = i + 1;
                while j < n && matlab_number_continues(chars[j], chars[j - 1]) {
                    j += 1;
                }
                tokens.push(Token::new(start, j, TokenKind::Number));
                transpose = true;
                if expecting_arguments_block && !(func_declaration_line || in_arguments_scope) {
                    expecting_arguments_block = false;
                }
                i = j;
                continue;
            }
            if ch.is_ascii_alphabetic() {
                let start = i;
                let mut j = i + 1;
                while j < n && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let word: String = chars[start..j].iter().collect();
                transpose = false;
                let kind;
                let not_keyword;
                if self.keywords.contains(&word) {
                    if !(func_declaration_line || in_arguments_scope) {
                        expecting_arguments_block = false;
                    }
                    if word == "end" && allow_end_op > 0 {
                        kind = TokenKind::Number;
                        not_keyword = true;
                    } else {
                        if word == "end" {
                            in_arguments_scope = false;
                        }
                        if word == "function" {
                            func_declaration_line = true;
                            expecting_arguments_block = true;
                        }
                        if word == "classdef" {
                            in_class_scope = true;
                        }
                        kind = TokenKind::Keyword;
                        not_keyword = false;
                    }
                } else if expecting_arguments_block
                    && !(func_declaration_line || in_arguments_scope)
                    && word == "arguments"
                {
                    in_arguments_scope = true;
                    kind = TokenKind::Keyword;
                    not_keyword = false;
                } else {
                    if !(func_declaration_line || in_arguments_scope) {
                        expecting_arguments_block = false;
                    }
                    if !(in_class_scope
                        && folding_level <= 2
                        && matches!(word.as_str(), "properties" | "methods" | "events"))
                    {
                        kind = TokenKind::Identifier;
                        transpose = true;
                        not_keyword = true;
                    } else {
                        kind = TokenKind::Keyword;
                        not_keyword = false;
                    }
                }
                tokens.push(Token::new(start, j, kind));
                if !not_keyword {
                    folding_level += matlab_keyword_fold_point(&word);
                }
                i = j;
                continue;
            }
            if is_matlab_operator(ch) || ch == '@' || ch == '\\' {
                if ch == '.' {
                    if chars.get(i + 1) == Some(&'\'') {
                        tokens.push(Token::new(i, i + 2, TokenKind::Operator));
                        transpose = true;
                        if expecting_arguments_block
                            && !(func_declaration_line || in_arguments_scope)
                        {
                            expecting_arguments_block = false;
                        }
                        i += 2;
                        continue;
                    }
                    if matches!(chars.get(i + 1).copied(), Some('*' | '/' | '\\' | '^')) {
                        tokens.push(Token::new(i, i + 2, TokenKind::Operator));
                        transpose = false;
                        if expecting_arguments_block
                            && !(func_declaration_line || in_arguments_scope)
                        {
                            expecting_arguments_block = false;
                        }
                        i += 2;
                        continue;
                    }
                    if chars.get(i + 1) == Some(&'.') && chars.get(i + 2) == Some(&'.') {
                        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                        tokens.push(Token::new(i + 1, n, TokenKind::Comment));
                        if expecting_arguments_block
                            && !(func_declaration_line || in_arguments_scope)
                        {
                            expecting_arguments_block = false;
                        }
                        break;
                    }
                }
                match ch {
                    '(' | '[' | '{' => allow_end_op += 1,
                    ')' | ']' | '}' => allow_end_op = allow_end_op.saturating_sub(1),
                    _ => {}
                }
                transpose = matches!(ch, ')' | ']' | '}');
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                if ch != ';'
                    && expecting_arguments_block
                    && !(func_declaration_line || in_arguments_scope)
                {
                    expecting_arguments_block = false;
                }
                i += 1;
                continue;
            }
            transpose = false;
            i += 1;
        }
        (
            tokens,
            save_matlab_state(
                state,
                comment_depth,
                folding_level,
                allow_end_op,
                expecting_arguments_block,
                in_arguments_scope,
                in_class_scope,
            ),
        )
    }

    /// Tokenize one line of Fortran following Lexilla's `LexFortran`.
    ///
    /// The free-form lexer (`fortran`) handles `!` comments, `!dir$` /
    /// `!$omp`-style directive comments, line-start `#` preprocessor lines,
    /// single- and double-quoted strings with doubled-quote escapes, numbers
    /// (including `b'…'` / `o'…'` / `z'…'` literals), dot operators
    /// (`.and.`, `.eq.`, …), case-insensitive keyword lists (`instre1` /
    /// `instre2` / `type1`), statement labels, operators, and `&` line
    /// continuation (including continued string literals). The fixed-form
    /// lexer (`fortran77`) additionally treats column 1 `C`/`c`/`*` lines as
    /// comments, columns 1–5 as labels, column 6 as a continuation marker,
    /// and columns 73+ as comments. The upstream folding pass (`fold`) is not
    /// ported.
    fn tokenize_fortran(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let end = chars.len();
        let mut tokens = Vec::new();
        let free_form = !self.fixed_form;
        if end == 0 {
            // Free-form continuations may span blank and comment lines, so
            // keep the continuation state across a blank line.
            if !free_form {
                state.fortran_continued_line = false;
                state.fortran_string = None;
            }
            return (tokens, state);
        }
        let line_limit = if self.fixed_form { end.min(72) } else { end };
        let mut seen_non_blank = false;
        let mut i = 0usize;
        let mut carry_quote: Option<char> = None;

        if self.fixed_form {
            let old_carry = state.fortran_string.take();
            let mut label_start: Option<usize> = None;
            let prefix_end = end.min(6);
            let mut j = 0usize;
            while j < prefix_end {
                let c = chars[j];
                let comment_starter = (j == 0 && matches!(c, '*' | 'c' | 'C')) || c == '!';
                if comment_starter {
                    if let Some(ls) = label_start.take() {
                        tokens.push(Token::new(ls, j, TokenKind::Label));
                    }
                    let kind = if fortran_preprocessor_at(&chars, j) {
                        TokenKind::Preprocessor
                    } else {
                        TokenKind::Comment
                    };
                    tokens.push(Token::new(j, end, kind));
                    state.fortran_string = None;
                    state.fortran_continued_line = false;
                    return (tokens, state);
                }
                if j < 5 {
                    if c.is_ascii_digit() {
                        if label_start.is_none() {
                            label_start = Some(j);
                        }
                    } else if let Some(ls) = label_start.take() {
                        tokens.push(Token::new(ls, j, TokenKind::Label));
                    }
                    if !matches!(c, ' ' | '\t') {
                        seen_non_blank = true;
                    }
                } else {
                    if let Some(ls) = label_start.take() {
                        tokens.push(Token::new(ls, j, TokenKind::Label));
                    }
                    if !matches!(c, ' ' | '\t') {
                        seen_non_blank = true;
                        tokens.push(Token::new(j, j + 1, TokenKind::Continuation));
                        if c != '0' {
                            carry_quote = old_carry;
                        }
                    }
                }
                j += 1;
            }
            if let Some(ls) = label_start.take() {
                tokens.push(Token::new(ls, prefix_end, TokenKind::Label));
            }
            if end <= 5 {
                state.fortran_string = None;
            }
            i = prefix_end;
        } else {
            let continued = state.fortran_continued_line;
            let old_carry = if continued {
                state.fortran_string.take()
            } else {
                state.fortran_string = None;
                None
            };
            if continued {
                let first = (0..end).find(|&k| !matches!(chars[k], ' ' | '\t'));
                let Some(first) = first else {
                    // A blank line inside a continued statement keeps the
                    // continuation active.
                    state.fortran_continued_line = true;
                    state.fortran_string = old_carry;
                    return (tokens, state);
                };
                if chars[first] == '!' {
                    // Comment lines may appear between continuation lines.
                    let kind = if fortran_preprocessor_at(&chars, first) {
                        TokenKind::Preprocessor
                    } else {
                        TokenKind::Comment
                    };
                    tokens.push(Token::new(first, end, kind));
                    state.fortran_continued_line = true;
                    state.fortran_string = old_carry;
                    return (tokens, state);
                }
                state.fortran_continued_line = false;
                if chars[first] == '&' {
                    tokens.push(Token::new(first, first + 1, TokenKind::Continuation));
                    i = first + 1;
                } else {
                    i = first;
                }
                seen_non_blank = true;
                carry_quote = old_carry;
            }
        }

        // Resume a string carried across a continuation marker.
        if let Some(quote) = carry_quote {
            if i < line_limit {
                let kind = if quote == '"' {
                    TokenKind::String2
                } else {
                    TokenKind::String
                };
                let (scan_end, outcome) =
                    scan_fortran_string(&chars, i, quote, free_form, line_limit, end);
                match outcome {
                    FortranStringOutcome::Closed | FortranStringOutcome::Truncated => {
                        if scan_end > i {
                            tokens.push(Token::new(i, scan_end, kind));
                        }
                        state.fortran_string = None;
                        i = scan_end;
                        seen_non_blank = true;
                    }
                    FortranStringOutcome::Unterminated => {
                        if scan_end > i {
                            tokens.push(Token::new(i, scan_end, TokenKind::StringEol));
                        }
                        state.fortran_string = if self.fixed_form { Some(quote) } else { None };
                        i = scan_end;
                        seen_non_blank = true;
                    }
                    FortranStringOutcome::Continued => {
                        if scan_end > i {
                            tokens.push(Token::new(i, scan_end, kind));
                        }
                        tokens.push(Token::new(scan_end, scan_end + 1, TokenKind::Continuation));
                        state.fortran_string = Some(quote);
                        state.fortran_continued_line = true;
                        return (tokens, state);
                    }
                }
            } else if self.fixed_form {
                state.fortran_string = Some(quote);
            }
        }

        while i < line_limit {
            let ch = chars[i];
            if matches!(ch, ' ' | '\t') {
                i += 1;
                continue;
            }
            if free_form && ch == '&' {
                let mut k = i + 1;
                while k < end && is_fortran_blank(chars[k]) {
                    k += 1;
                }
                if k >= end {
                    tokens.push(Token::new(i, i + 1, TokenKind::Continuation));
                    state.fortran_continued_line = true;
                    state.fortran_string = None;
                    return (tokens, state);
                }
                if chars[k] == '!' {
                    tokens.push(Token::new(i, i + 1, TokenKind::Continuation));
                    let kind = if fortran_preprocessor_at(&chars, k) {
                        TokenKind::Preprocessor
                    } else {
                        TokenKind::Comment
                    };
                    tokens.push(Token::new(k, end, kind));
                    state.fortran_string = None;
                    state.fortran_continued_line = true;
                    return (tokens, state);
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                seen_non_blank = true;
                i += 1;
                continue;
            }
            if ch == '#' && !seen_non_blank {
                tokens.push(Token::new(i, end, TokenKind::Preprocessor));
                state.fortran_string = None;
                return (tokens, state);
            }
            if ch == '!' {
                let kind = if fortran_preprocessor_at(&chars, i) {
                    TokenKind::Preprocessor
                } else {
                    TokenKind::Comment
                };
                tokens.push(Token::new(i, end, kind));
                state.fortran_string = None;
                return (tokens, state);
            }
            if free_form && ch.is_ascii_digit() && !seen_non_blank {
                let mut j = i;
                while j < line_limit && j < i + 5 && chars[j].is_ascii_digit() {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Label));
                seen_non_blank = true;
                i = j;
                continue;
            }
            if ch == '\'' || ch == '"' {
                let quote = ch;
                let kind = if quote == '"' {
                    TokenKind::String2
                } else {
                    TokenKind::String
                };
                let (scan_end, outcome) =
                    scan_fortran_string(&chars, i + 1, quote, free_form, line_limit, end);
                match outcome {
                    FortranStringOutcome::Closed | FortranStringOutcome::Truncated => {
                        tokens.push(Token::new(i, scan_end, kind));
                        state.fortran_string = None;
                        i = scan_end;
                        seen_non_blank = true;
                    }
                    FortranStringOutcome::Unterminated => {
                        tokens.push(Token::new(i, scan_end, TokenKind::StringEol));
                        state.fortran_string = if self.fixed_form { Some(quote) } else { None };
                        i = scan_end;
                        seen_non_blank = true;
                    }
                    FortranStringOutcome::Continued => {
                        if scan_end > i {
                            tokens.push(Token::new(i, scan_end, kind));
                        }
                        tokens.push(Token::new(scan_end, scan_end + 1, TokenKind::Continuation));
                        state.fortran_string = Some(quote);
                        state.fortran_continued_line = true;
                        return (tokens, state);
                    }
                }
                continue;
            }
            let is_bzo_quote = matches!(ch.to_ascii_lowercase(), 'b' | 'o' | 'z')
                && chars
                    .get(i + 1)
                    .is_some_and(|next| matches!(*next, '\'' | '"'));
            let is_number = ch.is_ascii_digit()
                || (ch == '.' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()))
                || is_bzo_quote;
            if is_number {
                let mut j = i + 1;
                while j < line_limit && is_fortran_number_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Number));
                seen_non_blank = true;
                i = j;
                continue;
            }
            if ch == '.'
                && chars
                    .get(i + 1)
                    .is_some_and(|next| next.is_ascii_alphabetic())
            {
                let mut j = i + 1;
                while j < line_limit && chars[j] != '.' {
                    j += 1;
                }
                let token_end = if j < line_limit { j + 1 } else { line_limit };
                tokens.push(Token::new(i, token_end, TokenKind::Operator2));
                seen_non_blank = true;
                i = token_end;
                continue;
            }
            if ch.is_ascii_alphabetic() {
                let mut j = i + 1;
                while j < line_limit && is_fortran_ident_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[i..j].iter().map(|c| c.to_ascii_lowercase()).collect();
                let kind = if self.keywords.contains(&word) {
                    TokenKind::Keyword
                } else if self.keywords2.contains(&word) {
                    TokenKind::Keyword2
                } else if self.types.contains(&word) {
                    TokenKind::Type
                } else {
                    TokenKind::Identifier
                };
                tokens.push(Token::new(i, j, kind));
                seen_non_blank = true;
                i = j;
                continue;
            }
            if is_fortran_operator(ch) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                seen_non_blank = true;
                i += 1;
                continue;
            }
            seen_non_blank = true;
            i += 1;
        }
        if self.fixed_form && end > line_limit {
            let kind = if chars.get(line_limit) == Some(&'!')
                && fortran_preprocessor_at(&chars, line_limit)
            {
                TokenKind::Preprocessor
            } else {
                TokenKind::Comment
            };
            tokens.push(Token::new(line_limit, end, kind));
        }
        state.fortran_continued_line = false;
        (tokens, state)
    }

    /// Scan a Lua identifier / keyword chain at `start`.
    ///
    /// Mirrors LexLua's dotted and colon-separated longest-match lookup:
    /// segments joined by `.` or `:` are accumulated into one identifier chain,
    /// the longest prefix matching a keyword list wins, and a later segment
    /// that is itself an `instre1` keyword stops the chain before the
    /// separator. Returns `(chain_len, matched_style, matched_len)` in
    /// character offsets from `start`.
    fn scan_lua_identifier(
        &self,
        chars: &[char],
        start: usize,
    ) -> (usize, Option<TokenKind>, usize) {
        let mut ident = String::new();
        let mut pos = 0usize;
        let mut style: Option<TokenKind> = None;
        let mut word_end = 0usize;
        loop {
            let old = pos;
            let Some(&first) = chars.get(start + pos) else {
                break;
            };
            let mut seg = String::new();
            seg.push(first);
            pos += 1;
            let c_ident;
            loop {
                match chars.get(start + pos) {
                    Some(&c) if is_lua_word_char(c) => {
                        seg.push(c);
                        pos += 1;
                    }
                    Some(&c) => {
                        c_ident = c;
                        break;
                    }
                    None => {
                        c_ident = '\0';
                        break;
                    }
                }
            }
            if self.keywords.contains(&seg) && old > 0 {
                pos = old - 1;
                ident.pop();
                break;
            }
            ident.push_str(&seg);
            let new_style = if self.keywords.contains(&ident) {
                Some(TokenKind::Keyword)
            } else if self.keywords2.contains(&ident) {
                Some(TokenKind::Keyword2)
            } else if self.types.contains(&ident) {
                Some(TokenKind::Type)
            } else if self.types2.contains(&ident) {
                Some(TokenKind::Type2)
            } else if self.types3.contains(&ident) {
                Some(TokenKind::Type3)
            } else if self.types4.contains(&ident) {
                Some(TokenKind::Type4)
            } else if self.types5.contains(&ident) {
                Some(TokenKind::Type5)
            } else if self.types6.contains(&ident) {
                Some(TokenKind::Type6)
            } else if self.types7.contains(&ident) {
                Some(TokenKind::Type7)
            } else if self.types8.contains(&ident) {
                Some(TokenKind::Type8)
            } else {
                self.substyles
                    .iter()
                    .position(|set| set.contains(&ident))
                    .map(|index| TokenKind::Substyle(index as u8 + 1))
            };
            if let Some(kind) = new_style {
                style = Some(kind);
                word_end = pos;
            }
            if style == Some(TokenKind::Keyword) {
                break;
            }
            let next_after_sep = chars.get(start + pos + 1).copied().unwrap_or('\0');
            if (c_ident == '.' || c_ident == ':') && is_lua_word_start(next_after_sep) {
                ident.push(c_ident);
                pos += 1;
            } else {
                break;
            }
        }
        (pos, style, word_end)
    }

    /// Tokenize one line of Lua following Lexilla's `LexLua`.
    ///
    /// `--` starts a line comment (`COMMENT LINE`, or `COMMENT DOC` after a
    /// `---` line until code breaks the doc run) and `--[[…]]` / `--[=[…]=]`
    /// starts a long-bracket block comment (`COMMENT`). `[[…]]` / `[=[…]=]`
    /// are long-bracket literal strings (`LITERAL STRING`); delimiters match
    /// by `=` level and continue across lines. Double- and single-quoted
    /// strings (`STRING` / `CHARACTER`) support escapes, backslash line
    /// continuation and `\z` whitespace skipping; unclosed strings are
    /// `STRING EOL`. Numbers include hex, decimals, exponents and hex floats.
    /// Identifiers follow LexLua's dotted/colon chain lookup across
    /// `instre1` / `instre2` / `type1`..`type6` and `substyle1`..`substyle8`;
    /// `goto` labels and `::label::` constructs are `LABEL`. A leading `#!`
    /// line is a line comment and a `$` at column 0 is `PREPROCESSOR`.
    fn tokenize_lua(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut long_level = state.in_long_bracket;
        let mut long_comment = state.in_block_comment && long_level > 0;
        let mut string_quote = state.in_string;
        let mut string_ws = state.lua_string_ws && string_quote.is_some();
        let mut doc_comment = state.lua_doc_comment;
        let mut i = 0usize;

        if n == 0 {
            if string_quote.is_some() && !string_ws {
                string_quote = None;
                doc_comment = false;
            }
        } else {
            while i < n {
                if long_level > 0 {
                    let kind = if long_comment {
                        TokenKind::Comment
                    } else {
                        TokenKind::LiteralString
                    };
                    match find_long_bracket_close(&chars, i, long_level) {
                        Some(end) => {
                            tokens.push(Token::new(i, end, kind));
                            i = end;
                            long_level = 0;
                            long_comment = false;
                        }
                        None => {
                            tokens.push(Token::new(i, n, kind));
                            i = n;
                        }
                    }
                    continue;
                }
                if let Some(quote) = string_quote {
                    let base = if quote == '"' {
                        TokenKind::String
                    } else {
                        TokenKind::Char
                    };
                    let (end, outcome, next_ws) =
                        scan_lua_quoted_string(&chars, i, quote, string_ws);
                    match outcome {
                        LuaStringOutcome::Closed => {
                            tokens.push(Token::new(i, end, base));
                            string_quote = None;
                            string_ws = false;
                        }
                        LuaStringOutcome::Continued => {
                            tokens.push(Token::new(i, end, base));
                            string_quote = Some(quote);
                            string_ws = next_ws;
                        }
                        LuaStringOutcome::Eol => {
                            tokens.push(Token::new(i, end, TokenKind::StringEol));
                            string_quote = None;
                            string_ws = false;
                            doc_comment = false;
                        }
                    }
                    i = end;
                    continue;
                }

                let ch = chars[i];
                if i == 0 && n >= 2 && ch == '#' && chars[1] == '!' {
                    tokens.push(Token::new(0, n, TokenKind::CommentLine));
                    doc_comment = false;
                    break;
                }

                let is_number = ch.is_ascii_digit()
                    || (ch == '.' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()));
                if is_number {
                    let start = i;
                    let mut j = if ch == '0'
                        && chars
                            .get(i + 1)
                            .is_some_and(|next| matches!(next, 'x' | 'X'))
                    {
                        i + 2
                    } else {
                        i + 1
                    };
                    let mut prev = chars[j - 1];
                    while j < n {
                        let c = chars[j];
                        if !is_lua_number_char(c) {
                            break;
                        }
                        if (c == '-' || c == '+') && !is_lua_exponent_char(prev) {
                            break;
                        }
                        prev = c;
                        j += 1;
                    }
                    tokens.push(Token::new(start, j, TokenKind::Number));
                    doc_comment = false;
                    i = j;
                    continue;
                }

                if is_lua_word_start(ch) {
                    let start = i;
                    let (chain_len, style, word_end) = self.scan_lua_identifier(&chars, start);
                    let end = start + chain_len;
                    if let Some(kind) = style {
                        let prefix_end = start + word_end;
                        if prefix_end > start {
                            tokens.push(Token::new(start, prefix_end, kind));
                        }
                        if end > prefix_end {
                            tokens.push(Token::new(prefix_end, end, TokenKind::Identifier));
                        }
                    } else if end > start {
                        tokens.push(Token::new(start, end, TokenKind::Identifier));
                    }
                    doc_comment = false;
                    let is_goto = style == Some(TokenKind::Keyword)
                        && word_end == 4
                        && chars.get(start..start + 4) == Some(&['g', 'o', 't', 'o'][..]);
                    i = end;
                    if is_goto {
                        let mut k = i;
                        while k < n && matches!(chars[k], ' ' | '\t') {
                            k += 1;
                        }
                        if k < n && is_lua_word_start(chars[k]) {
                            let label_start = k;
                            k += 1;
                            while k < n && is_lua_word_char(chars[k]) {
                                k += 1;
                            }
                            let label: String = chars[label_start..k].iter().collect();
                            let kind = if self.keywords.contains(&label) {
                                TokenKind::Keyword
                            } else {
                                TokenKind::Label
                            };
                            tokens.push(Token::new(label_start, k, kind));
                            i = k;
                        }
                    }
                    continue;
                }

                if ch == '"' || ch == '\'' {
                    let quote = ch;
                    let kind = if quote == '"' {
                        TokenKind::String
                    } else {
                        TokenKind::Char
                    };
                    doc_comment = false;
                    let (end, outcome, ws) = scan_lua_quoted_string(&chars, i + 1, quote, false);
                    match outcome {
                        LuaStringOutcome::Closed => {
                            tokens.push(Token::new(i, end, kind));
                            string_quote = None;
                            string_ws = false;
                        }
                        LuaStringOutcome::Continued => {
                            tokens.push(Token::new(i, end, kind));
                            string_quote = Some(quote);
                            string_ws = ws;
                        }
                        LuaStringOutcome::Eol => {
                            tokens.push(Token::new(i, end, TokenKind::StringEol));
                            string_quote = None;
                            string_ws = false;
                        }
                    }
                    i = end;
                    continue;
                }

                if ch == '['
                    && let Some((level, body_start)) = scan_long_bracket_open(&chars, i)
                {
                    doc_comment = false;
                    match find_long_bracket_close(&chars, body_start, level) {
                        Some(end) => {
                            tokens.push(Token::new(i, end, TokenKind::LiteralString));
                            i = end;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::LiteralString));
                            long_level = level;
                            long_comment = false;
                            i = n;
                        }
                    }
                    continue;
                }
                if ch == '[' {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    doc_comment = false;
                    i += 1;
                    continue;
                }

                if ch == '-' && chars.get(i + 1) == Some(&'-') {
                    let third = chars.get(i + 2).copied();
                    if third == Some('[')
                        && let Some((level, body_start)) = scan_long_bracket_open(&chars, i + 2)
                    {
                        doc_comment = false;
                        match find_long_bracket_close(&chars, body_start, level) {
                            Some(end) => {
                                tokens.push(Token::new(i, end, TokenKind::Comment));
                                i = end;
                            }
                            None => {
                                tokens.push(Token::new(i, n, TokenKind::Comment));
                                long_level = level;
                                long_comment = true;
                                i = n;
                            }
                        }
                        continue;
                    }
                    if third == Some('-') {
                        tokens.push(Token::new(i, n, TokenKind::CommentDoc));
                        doc_comment = true;
                    } else if doc_comment {
                        tokens.push(Token::new(i, n, TokenKind::CommentDoc));
                    } else {
                        tokens.push(Token::new(i, n, TokenKind::CommentLine));
                    }
                    break;
                }

                if ch == ':' && chars.get(i + 1) == Some(&':') {
                    let after_open = i + 2;
                    let mut ln = after_open;
                    while ln < n && matches!(chars[ln], ' ' | '\t') {
                        ln += 1;
                    }
                    let ws1 = ln - after_open;
                    if ln < n && is_lua_word_start(chars[ln]) {
                        let label_start = ln;
                        ln += 1;
                        while ln < n && is_lua_word_char(chars[ln]) {
                            ln += 1;
                        }
                        let label_end = ln;
                        let label: String = chars[label_start..label_end].iter().collect();
                        if !self.keywords.contains(&label) {
                            let mut close = label_end;
                            while close < n && matches!(chars[close], ' ' | '\t') {
                                close += 1;
                            }
                            if chars.get(close) == Some(&':') && chars.get(close + 1) == Some(&':')
                            {
                                doc_comment = false;
                                let ws2 = close - label_end;
                                if ws1 == 0 && ws2 == 0 {
                                    tokens.push(Token::new(i, close + 2, TokenKind::Label));
                                } else {
                                    tokens.push(Token::new(i, i + 2, TokenKind::Label));
                                    tokens.push(Token::new(
                                        label_start,
                                        label_end,
                                        TokenKind::Label,
                                    ));
                                    tokens.push(Token::new(close, close + 2, TokenKind::Label));
                                }
                                i = close + 2;
                                continue;
                            }
                        }
                    }
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    tokens.push(Token::new(i + 1, i + 2, TokenKind::Operator));
                    doc_comment = false;
                    i += 2;
                    continue;
                }

                if i == 0 && ch == '$' {
                    tokens.push(Token::new(i, n, TokenKind::Preprocessor));
                    doc_comment = false;
                    break;
                }

                if is_lua_operator(ch) {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    doc_comment = false;
                    i += 1;
                    continue;
                }

                i += 1;
            }
        }

        state.in_long_bracket = long_level;
        state.in_block_comment = long_level > 0 && long_comment;
        state.in_string = string_quote;
        state.lua_string_ws = string_quote.is_some() && string_ws;
        state.lua_doc_comment = doc_comment;
        (tokens, state)
    }

    /// Tokenize one line of Erlang following Lexilla's `LexErlang`.
    ///
    /// Handles `%` comments with `%%` function and `%%%` module comment
    /// levels plus `type3`/`type4` documentation keywords, double-quoted
    /// strings, `$` character literals, quoted and unquoted atoms, variables,
    /// macros (`?MACRO`, `?'…'`), records (`#rec`, `#'…'`), node names
    /// (`node@host`), base-prefixed and floating numbers, keywords
    /// (`instre1`/`instre2`), directives/attributes (`-module`, `-define`),
    /// function/module names, and operators. Strings and quoted
    /// atoms/macros/records carry across lines in [`LexState::erlang_quote`].
    /// The upstream folding pass is not ported.
    fn tokenize_erlang(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        // Continue a quoted literal carried over from the previous line.
        if let Some(quote) = state.erlang_quote.take() {
            let (end, closed, effective) = scan_erlang_quoted(&chars, 0, quote);
            if end > 0 {
                tokens.push(Token::new(0, end, erlang_quote_token_kind(effective)));
            }
            if !closed {
                state.erlang_quote = Some(effective);
                return (tokens, state);
            }
            i = end;
        }

        while i < n {
            let ch = chars[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }
            if ch == '%' {
                self.emit_erlang_comment(&chars, i, &mut tokens);
                break;
            }
            if ch == '"' {
                let (end, closed, effective) =
                    scan_erlang_quoted(&chars, i + 1, ErlangQuoteState::String);
                tokens.push(Token::new(i, end, erlang_quote_token_kind(effective)));
                if !closed {
                    state.erlang_quote = Some(effective);
                }
                i = end;
                continue;
            }
            if ch == '$' {
                let end = if i + 1 < n {
                    if chars[i + 1] == '\\' && i + 2 < n {
                        i + 3
                    } else {
                        i + 2
                    }
                } else {
                    i + 1
                };
                tokens.push(Token::new(i, end, TokenKind::Char));
                i = end;
                continue;
            }
            if ch == '\'' {
                let (end, closed, effective) =
                    scan_erlang_quoted(&chars, i + 1, ErlangQuoteState::Atom);
                tokens.push(Token::new(i, end, erlang_quote_token_kind(effective)));
                if !closed {
                    state.erlang_quote = Some(effective);
                }
                i = end;
                continue;
            }
            if ch == '?' {
                if chars.get(i + 1) == Some(&'\'') {
                    let (end, closed, effective) =
                        scan_erlang_quoted(&chars, i + 2, ErlangQuoteState::Macro);
                    tokens.push(Token::new(i, end, erlang_quote_token_kind(effective)));
                    if !closed {
                        state.erlang_quote = Some(effective);
                    }
                    i = end;
                    continue;
                }
                if chars.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
                    let mut j = i + 2;
                    while j < n && is_erlang_word_char(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Macro));
                    i = j;
                    continue;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Error));
                i += 1;
                continue;
            }
            if ch == '#' {
                if chars.get(i + 1) == Some(&'\'') {
                    let (end, closed, effective) =
                        scan_erlang_quoted(&chars, i + 2, ErlangQuoteState::Record);
                    tokens.push(Token::new(i, end, erlang_quote_token_kind(effective)));
                    if !closed {
                        state.erlang_quote = Some(effective);
                    }
                    i = end;
                    continue;
                }
                if chars.get(i + 1).is_some_and(|c| c.is_ascii_lowercase()) {
                    let mut j = i + 2;
                    while j < n && is_erlang_word_char(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Record));
                    i = j;
                    continue;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Error));
                i += 1;
                continue;
            }
            if ch == '+' || ch == '-' {
                if chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
                    let (end, kind) = scan_erlang_number(&chars, i);
                    tokens.push(Token::new(i, end, kind));
                    i = end;
                    continue;
                }
                if ch == '-' {
                    let mut j = i + 1;
                    while j < n && is_erlang_word_char(chars[j]) {
                        j += 1;
                    }
                    let word: String = chars[i..j].iter().collect();
                    if self.types.contains(&word) {
                        tokens.push(Token::new(i, j, TokenKind::Type));
                        i = j;
                        continue;
                    }
                    if self.types2.contains(&word) {
                        tokens.push(Token::new(i, j, TokenKind::Type2));
                        i = j;
                        continue;
                    }
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            if ch.is_ascii_digit() {
                let (end, kind) = scan_erlang_number(&chars, i);
                tokens.push(Token::new(i, end, kind));
                i = end;
                continue;
            }
            if ch.is_ascii_uppercase() || ch == '_' {
                let mut j = i + 1;
                while j < n && is_erlang_word_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Variable));
                i = j;
                continue;
            }
            if ch.is_ascii_lowercase() {
                let start = i;
                let mut j = i + 1;
                while j < n && is_erlang_word_char(chars[j]) {
                    j += 1;
                }
                let mut node = false;
                if j < n && chars[j] == '@' {
                    node = true;
                    j += 1;
                    while j < n && (is_erlang_word_char(chars[j]) || chars[j] == '@') {
                        j += 1;
                    }
                }
                if !node
                    && j < n
                    && chars[j] == ':'
                    && chars
                        .get(j + 1)
                        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '\'')
                {
                    tokens.push(Token::new(start, j + 1, TokenKind::ModuleName));
                    i = j + 1;
                    if chars.get(i) == Some(&'\'') {
                        continue;
                    }
                    let word_start = i;
                    while i < n && is_erlang_word_char(chars[i]) {
                        i += 1;
                    }
                    if i > word_start {
                        let word: String = chars[word_start..i].iter().collect();
                        let kind = self.classify_erlang_atom(&word, chars.get(i).copied());
                        tokens.push(Token::new(word_start, i, kind));
                    }
                    continue;
                }
                if node {
                    tokens.push(Token::new(start, j, TokenKind::NodeName));
                    i = j;
                    continue;
                }
                let word: String = chars[start..j].iter().collect();
                let kind = self.classify_erlang_atom(&word, chars.get(j).copied());
                tokens.push(Token::new(start, j, kind));
                i = j;
                continue;
            }
            if is_erlang_operator(ch) {
                let end = if ch == '.'
                    && chars
                        .get(i + 1)
                        .is_some_and(|c| matches!(*c, '*' | '/' | '\\' | '^' | '\''))
                {
                    i + 2
                } else {
                    i + 1
                };
                tokens.push(Token::new(i, end, TokenKind::Operator));
                i = end;
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }

    /// Classify an unquoted Erlang atom as a reserved word, BIF, function name,
    /// or plain atom. Upstream checks reserved and BIF lists before treating
    /// `(` / `/` as a function-name terminator.
    fn classify_erlang_atom(&self, word: &str, next: Option<char>) -> TokenKind {
        if self.keywords.contains(word) {
            TokenKind::Keyword
        } else if self.keywords2.contains(word) {
            TokenKind::Keyword2
        } else if matches!(next, Some('(' | '/')) {
            TokenKind::FunctionName
        } else {
            TokenKind::Atom
        }
    }

    /// Emit an Erlang `%` comment token (with `%%` / `%%%` header levels) and
    /// split `type3` (documentation helper) and `type4` (documentation macro)
    /// words inside function/module comments.
    fn emit_erlang_comment(&self, chars: &[char], start: usize, tokens: &mut Vec<Token>) {
        let n = chars.len();
        let mut prefix_len = 0usize;
        while start + prefix_len < n && chars[start + prefix_len] == '%' {
            prefix_len += 1;
        }
        let kind = match prefix_len {
            1 => TokenKind::Comment,
            2 => TokenKind::CommentFunction,
            _ => TokenKind::CommentModule,
        };
        if prefix_len < 2 {
            tokens.push(Token::new(start, n, kind));
            return;
        }
        let mut spans: Vec<(usize, usize, TokenKind)> = Vec::new();
        let mut pos = start + prefix_len;
        while pos < n {
            if chars[pos] == '@' {
                let mut end = pos + 1;
                while end < n && chars[end].is_ascii_alphanumeric() {
                    end += 1;
                }
                let word: String = chars[pos..end].iter().collect();
                let macro_context = pos > start && chars[pos - 1] == '{';
                if macro_context && self.types4.contains(&word) {
                    let mut span_end = end;
                    while span_end < n && chars[span_end] != '}' {
                        span_end += 1;
                    }
                    spans.push((pos, span_end, TokenKind::Type4));
                    pos = span_end;
                    if pos < n && chars[pos] == '}' {
                        pos += 1;
                    }
                    continue;
                }
                if self.types3.contains(&word) {
                    spans.push((pos, end, TokenKind::Type3));
                    pos = end;
                    continue;
                }
            }
            pos += 1;
        }
        let mut cursor = start;
        for (span_start, span_end, span_kind) in spans {
            if span_start > cursor {
                tokens.push(Token::new(cursor, span_start, kind));
            }
            if span_end > span_start {
                tokens.push(Token::new(span_start, span_end, span_kind));
            }
            cursor = span_end.max(cursor);
        }
        if cursor < n {
            tokens.push(Token::new(cursor, n, kind));
        }
    }

    /// Tokenize one line of VHDL following Lexilla's `LexVHDL`.
    ///
    /// `--` starts a `COMMENT` line comment, `--!` a `COMMENT LINE BANG`
    /// comment, and `/* ... */` a `COMMENT BLOCK` comment carried across
    /// lines by [`LexState::vhdl_block_comment`]. Strings escape `"` by
    /// doubling it (`""`), character literals `'x'` use the `STRING` style,
    /// and an unterminated string is `STRING EOL` with no carry-over.
    /// Numbers use the upstream wide continuation set (including `#` for
    /// based literals) plus signed decimal exponents. Words match
    /// case-insensitively against `instre1`/`instre2`/`type1`..`type5`.
    /// Extended identifiers `\...\` stay identifiers, and every operator
    /// character is emitted individually (so `<<...>>` and `?` are plain
    /// operators, matching upstream).
    fn tokenize_vhdl(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        if state.vhdl_block_comment {
            if let Some(close) = find_vhdl_block_comment_end(&chars, 0) {
                tokens.push(Token::new(0, close, TokenKind::CommentBlock));
                state.vhdl_block_comment = false;
                i = close;
            } else {
                if n > 0 {
                    tokens.push(Token::new(0, n, TokenKind::CommentBlock));
                }
                return (tokens, state);
            }
        }

        while i < n {
            let ch = chars[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }
            if ch == '-' && chars.get(i + 1) == Some(&'-') {
                let kind = if chars.get(i + 2) == Some(&'!') {
                    TokenKind::CommentLineBang
                } else {
                    TokenKind::Comment
                };
                tokens.push(Token::new(i, n, kind));
                break;
            }
            if ch == '/' && chars.get(i + 1) == Some(&'*') {
                // Upstream can match the `*/` over the opening `*`.
                if let Some(close) = find_vhdl_block_comment_end(&chars, i + 1) {
                    tokens.push(Token::new(i, close, TokenKind::CommentBlock));
                    i = close;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::CommentBlock));
                    state.vhdl_block_comment = true;
                    break;
                }
                continue;
            }
            if ch == '"' {
                let (end, closed) = scan_vhdl_string(&chars, i);
                let kind = if closed {
                    TokenKind::String
                } else {
                    TokenKind::StringEol
                };
                tokens.push(Token::new(i, end, kind));
                i = end;
                continue;
            }
            if ch == '\'' {
                // `'x'` is a character literal unless upstream's ambiguous
                // tick before `'('x')` (chNext == '(' && relative 4 == '\'').
                if chars.get(i + 2) == Some(&'\'')
                    && (chars.get(i + 1) != Some(&'(') || chars.get(i + 4) != Some(&'\''))
                {
                    tokens.push(Token::new(i, i + 3, TokenKind::String));
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            if ch == '\\' {
                // Extended identifier ends at the closing `\` or line end.
                let mut end = i + 1;
                while end < n && chars[end] != '\\' {
                    end += 1;
                }
                if end < n {
                    end += 1;
                }
                tokens.push(Token::new(i, end, TokenKind::Identifier));
                i = end;
                continue;
            }
            let number_start = ch.is_ascii_digit()
                || (ch == '.' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()));
            if number_start {
                let end = scan_vhdl_number(&chars, i);
                tokens.push(Token::new(i, end, TokenKind::Number));
                i = end;
                continue;
            }
            if is_vhdl_word_start(ch) {
                let start = i;
                let mut j = i + 1;
                while j < n && is_vhdl_word_char(chars[j]) {
                    j += 1;
                }
                let word = chars[start..j]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                tokens.push(Token::new(start, j, self.classify_vhdl_word(&word)));
                i = j;
                continue;
            }
            if is_vhdl_operator(ch) {
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }

    /// Classify a lowercased VHDL word using upstream's keyword-list order.
    fn classify_vhdl_word(&self, word: &str) -> TokenKind {
        if self.keywords.contains(word) {
            TokenKind::Keyword
        } else if self.keywords2.contains(word) {
            TokenKind::Keyword2
        } else if self.types.contains(word) {
            TokenKind::Type
        } else if self.types2.contains(word) {
            TokenKind::Type2
        } else if self.types3.contains(word) {
            TokenKind::Type3
        } else if self.types4.contains(word) {
            TokenKind::Type4
        } else if self.types5.contains(word) {
            TokenKind::Type5
        } else {
            TokenKind::Identifier
        }
    }

    /// Tokenize one line of a Properties / INI file following Lexilla's
    /// `LexProps`.
    ///
    /// The tokenizer is stateless across lines: after skipping leading
    /// whitespace, `#`/`!`/`;` start a comment line, `[` starts a section
    /// line, `@` marks a default-value marker, and the first `=` or `:`
    /// separates a key from its value. Lines without an assignment marker
    /// stay in the default style. Line continuation with `\` is not handled,
    /// matching upstream.
    fn tokenize_props(&self, line: &str, state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < end && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= end {
            return (tokens, state);
        }
        match chars[i] {
            '#' | '!' | ';' => tokens.push(Token::new(i, end, TokenKind::Comment)),
            '[' => tokens.push(Token::new(i, end, TokenKind::Section)),
            // LexProps colours through the `@` as DEFVAL and leaves the rest
            // of the line in the default style.
            '@' => tokens.push(Token::new(i, i + 1, TokenKind::DefVal)),
            _ => {
                if let Some(pos) = (i..end).find(|&pos| matches!(chars[pos], '=' | ':')) {
                    let mut key_end = pos;
                    while key_end > i && chars[key_end - 1].is_whitespace() {
                        key_end -= 1;
                    }
                    if key_end > i {
                        tokens.push(Token::new(i, key_end, TokenKind::Key));
                    }
                    tokens.push(Token::new(pos, pos + 1, TokenKind::Assignment));
                }
            }
        }
        (tokens, state)
    }

    /// Tokenize one line of Visual Basic following Lexilla's `LexVB`.
    ///
    /// `'` and the keyword `Rem` start a comment to end of line. Strings use
    /// `""` for an embedded quote and may carry a trailing `c` after the
    /// closing quote; an unterminated string is `STRING EOL`. A leading `#`
    /// starts a preprocessor line, while `#...#` elsewhere is a date literal
    /// (or a `#1`..`#511` file number / comma-terminated form). Keywords match
    /// case-insensitively against `instre1`. All states end at the line end
    /// (upstream `lexer.vb.strings.multiline` is off), so no state is carried
    /// across lines.
    fn tokenize_vb(&self, line: &str, state: LexState) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let end = chars.len();
        let mut tokens = Vec::new();
        let mut visible_chars = 0usize;
        let mut i = 0usize;
        while i < end {
            let ch = chars[i];
            match ch {
                '\'' => {
                    tokens.push(Token::new(i, end, TokenKind::Comment));
                    break;
                }
                '"' => {
                    let (str_end, closed) = scan_vb_string(&chars, i);
                    let kind = if closed {
                        TokenKind::String
                    } else {
                        TokenKind::StringEol
                    };
                    tokens.push(Token::new(i, str_end, kind));
                    visible_chars += count_vb_visible(&chars[i..str_end]);
                    i = str_end;
                    continue;
                }
                '#' if visible_chars == 0 => {
                    tokens.push(Token::new(i, end, TokenKind::Preprocessor));
                    break;
                }
                '#' => {
                    let (hash_end, kind) = scan_vb_hash(&chars, i);
                    tokens.push(Token::new(i, hash_end, kind));
                    visible_chars += count_vb_visible(&chars[i..hash_end]);
                    i = hash_end;
                    continue;
                }
                '&' if chars
                    .get(i + 1)
                    .is_some_and(|next| matches!(next.to_ascii_lowercase(), 'h' | 'o' | 'b')) =>
                {
                    let mut j = i + 2;
                    while j < end && is_vb_number_char(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Number));
                    visible_chars += count_vb_visible(&chars[i..j]);
                    i = j;
                    continue;
                }
                _ if ch.is_ascii_digit()
                    || (ch == '.'
                        && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit())) =>
                {
                    let mut j = i + 1;
                    while j < end && is_vb_number_char(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Number));
                    visible_chars += count_vb_visible(&chars[i..j]);
                    i = j;
                    continue;
                }
                _ if is_vb_word_start(ch) || ch == '[' => {
                    let start = i;
                    let mut j = i + 1;
                    while j < end && is_vb_word_char(chars[j]) {
                        j += 1;
                    }
                    let mut token_end = j;
                    let mut keyword_end = j;
                    if j < end && is_vb_type_char(chars[j]) {
                        // VB type-declaration suffix (`x%`, `fn$`, ...) is part
                        // of the identifier but not part of the keyword text.
                        token_end = j + 1;
                    } else if j < end && chars[j] == ']' {
                        token_end = j + 1;
                        keyword_end = token_end;
                    }
                    let word: String = chars[start..keyword_end]
                        .iter()
                        .map(|ch| ch.to_ascii_lowercase())
                        .collect();
                    if word == "rem" {
                        tokens.push(Token::new(start, end, TokenKind::Comment));
                        break;
                    }
                    let kind = if self.keywords.contains(&word) {
                        TokenKind::Keyword
                    } else {
                        TokenKind::Identifier
                    };
                    tokens.push(Token::new(start, token_end, kind));
                    visible_chars += count_vb_visible(&chars[start..token_end]);
                    i = token_end;
                    continue;
                }
                _ if is_vb_operator(ch) || ch == '\\' => {
                    tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                    visible_chars += 1;
                    i += 1;
                    continue;
                }
                _ => {}
            }
            if !is_vb_space(ch) {
                visible_chars += 1;
            }
            i += 1;
        }
        (tokens, state)
    }
    /// Tokenize one batch line following Lexilla's `LexBatch` token classes.
    /// Internal commands use `KEYWORDS`, external commands `COMMAND`, labels
    /// `LABEL`, text after labels `AFTER LABEL`, a leading `@` `HIDE SYMBOL`,
    /// `%VAR%` / `%1` / `%%i` / `!var!` `VARIABLE`, operators `OPERATOR`, and
    /// `REM` / `::` comments `COMMENT`. Keyword and label matching is
    /// case-insensitive.
    fn tokenize_batch(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        while chars.last().is_some_and(|ch| matches!(*ch, '\r' | '\n')) {
            chars.pop();
        }
        let end = chars.len();
        let mut tokens = Vec::new();
        if end == 0 {
            state.batch_continued_line = false;
            return (tokens, state);
        }
        let lower: Vec<char> = chars.iter().map(|ch| ch.to_ascii_lowercase()).collect();
        let mut continue_processing = !state.batch_continued_line;
        state.batch_continued_line = false;
        let mut is_not_assigned = false;

        let mut offset = skip_batch_space(&chars, 0, end);
        let mut cmd_loc = offset;
        let mut stop_line = false;

        // Labels and `::` fake labels.
        if chars.get(offset) == Some(&':') {
            if chars.get(offset + 1) == Some(&':') {
                push_batch_token(&mut tokens, offset, end, TokenKind::Comment);
            } else {
                let mut label_start = offset + 1;
                while label_start < end && matches!(chars[label_start], ' ' | '\t') {
                    label_start += 1;
                }
                let mut label_end = label_start;
                while label_end < end
                    && !matches!(
                        chars[label_end],
                        '\t' | ' ' | '&' | '+' | ':' | '<' | '>' | '|'
                    )
                {
                    label_end += 1;
                }
                if label_end > label_start && label_end < end {
                    push_batch_token(&mut tokens, offset, label_end, TokenKind::Label);
                    push_batch_token(&mut tokens, label_end, end, TokenKind::AfterLabel);
                } else {
                    push_batch_token(&mut tokens, offset, end, TokenKind::Label);
                }
            }
            stop_line = true;
        } else if is_batch_letter(chars.get(offset).copied())
            && chars.get(offset + 1) == Some(&':')
            && batch_drive_change(&chars, offset)
        {
            // Drive changes (`C: `, `C:\ `) are highlighted as keywords.
            push_batch_token(&mut tokens, offset, end, TokenKind::Keyword);
            stop_line = true;
        }

        // Hide symbol (`@ECHO OFF`).
        if chars.get(offset) == Some(&'@') {
            push_batch_token(&mut tokens, offset, offset + 1, TokenKind::HideSymbol);
            offset += 1;
        }
        offset = skip_batch_space(&chars, offset, end);

        while offset < end && !stop_line {
            let word_start = offset;
            offset = skip_batch_nonspace(&chars, offset, end);
            let word_chars = &lower[word_start..offset];
            let word: String = word_chars.iter().collect();
            let first = chars[word_start];

            // Comments (`REM`, `::`) when regular keyword checking is active.
            if continue_processing
                && (word == "rem" || word.starts_with("::"))
                && (word_start == 0 || !batch_text_quoted(&chars, word_start))
            {
                push_batch_token(&mut tokens, word_start, end, TokenKind::Comment);
                break;
            }

            if is_batch_separator(first) {
                let mut kind = TokenKind::Default;
                if cmd_loc == word_start && matches!(first, ':' | '\\' | '.') {
                    if self.keywords2.is_empty() || self.keywords2.contains(word.as_str()) {
                        kind = TokenKind::Command;
                    }
                    cmd_loc = word_start + 1;
                }
                offset = word_start + 1;
                push_batch_token(&mut tokens, word_start, offset, kind);
            } else if continue_processing && self.keywords.contains(word.as_str()) {
                if matches!(word.as_str(), "echo" | "goto" | "prompt") {
                    continue_processing = false;
                }
                if word == "set" {
                    continue_processing = false;
                    is_not_assigned = true;
                }
                if matches!(word.as_str(), "errorlevel" | "exist") {
                    cmd_loc = skip_batch_space(&chars, offset, end);
                    cmd_loc = skip_batch_nonspace(&chars, cmd_loc, end);
                    cmd_loc = skip_batch_space(&chars, cmd_loc, end);
                } else if matches!(word.as_str(), "call" | "do" | "loadhigh" | "lh") {
                    cmd_loc = skip_batch_space(&chars, offset, end);
                    if word == "call" && chars.get(cmd_loc) == Some(&':') {
                        continue_processing = false;
                    }
                }
                push_batch_token(&mut tokens, word_start, offset, TokenKind::Keyword);
            } else if continue_processing
                && !is_batch_operator(first)
                && !matches!(first, '%' | '!')
            {
                let mut special_found = false;
                for keyword_length in 2..=6 {
                    if keyword_length >= word_chars.len() {
                        break;
                    }
                    let candidate: String = word_chars[..keyword_length].iter().collect();
                    if self.keywords.contains(candidate.as_str()) {
                        let next = word_chars[keyword_length];
                        let is_special = is_batch_punctuation(next)
                            || (next == ':'
                                && matches!(candidate.as_str(), "call" | "echo" | "goto"));
                        if is_special {
                            special_found = true;
                            if candidate == "echo" {
                                continue_processing = false;
                            }
                            push_batch_token(
                                &mut tokens,
                                word_start,
                                word_start + keyword_length,
                                TokenKind::Keyword,
                            );
                            offset = word_start + keyword_length;
                            break;
                        }
                    }
                }
                if !special_found {
                    let length_word = batch_word_length(word_chars);
                    let mut kind = TokenKind::Default;
                    if cmd_loc == word_start {
                        cmd_loc = word_start + length_word;
                        if word == "choice" {
                            continue_processing = false;
                        }
                        if word == "start" {
                            cmd_loc = skip_batch_space(&chars, cmd_loc, end);
                            if chars.get(cmd_loc) == Some(&'/') {
                                cmd_loc = skip_batch_nonspace(&chars, cmd_loc, end);
                                cmd_loc = skip_batch_space(&chars, cmd_loc, end);
                            }
                        }
                        if self.keywords2.is_empty() || self.keywords2.contains(word.as_str()) {
                            kind = TokenKind::Command;
                        }
                    }
                    push_batch_token(&mut tokens, word_start, word_start + length_word, kind);
                    offset = word_start + length_word;
                }
            } else if first == '%' {
                let wbl = word_chars.len();
                let mut wbo = 1;
                while wbo < wbl && word_chars[wbo] != '%' {
                    wbo += 1;
                }
                let second = word_chars.get(1).copied();
                if matches!(second, Some(ch) if ch.is_ascii_digit() || ch == '*')
                    && word_chars.get(wbo) != Some(&'%')
                {
                    if cmd_loc == word_start {
                        cmd_loc = word_start + 2;
                    }
                    push_batch_token(&mut tokens, word_start, word_start + 2, TokenKind::Variable);
                    offset = word_start + 2;
                } else if (wbl > 1 && second == Some('~'))
                    || (wbl > 2 && second == Some('%') && word_chars.get(2) == Some(&'~'))
                {
                    if cmd_loc == word_start {
                        cmd_loc = word_start + wbo;
                    }
                    let is_argument = second == Some('~');
                    if is_argument {
                        let mut expansion = 2;
                        while expansion < wbl {
                            if word_chars[expansion].is_ascii_digit() {
                                expansion += 1;
                                wbo = expansion;
                                push_batch_token(
                                    &mut tokens,
                                    word_start,
                                    word_start + wbo,
                                    TokenKind::Variable,
                                );
                                break;
                            }
                            expansion += 1;
                        }
                    } else {
                        wbo = 3;
                        while wbo < wbl
                            && !(is_batch_punctuation(word_chars[wbo]) || word_chars[wbo] == '%')
                        {
                            wbo += 1;
                        }
                        if wbo > 3 {
                            push_batch_token(
                                &mut tokens,
                                word_start,
                                word_start + wbo,
                                TokenKind::Variable,
                            );
                        }
                    }
                    offset = word_start + wbo;
                } else if second != Some('%') && word_chars.get(wbo) == Some(&'%') {
                    wbo += 1;
                    if cmd_loc == word_start {
                        cmd_loc = word_start + wbo;
                    }
                    push_batch_token(
                        &mut tokens,
                        word_start,
                        word_start + wbo,
                        TokenKind::Variable,
                    );
                    offset = word_start + wbo;
                } else if wbl > 2
                    && second == Some('%')
                    && word_chars.get(2) != Some(&'%')
                    && !is_batch_punctuation(word_chars[2])
                {
                    if cmd_loc == word_start {
                        cmd_loc = word_start + 3;
                    }
                    push_batch_token(&mut tokens, word_start, word_start + 3, TokenKind::Variable);
                    offset = word_start + 3;
                } else if wbl > 1 && second == Some('%') {
                    offset = word_start + 2;
                }
            } else if first == '!' {
                if let Some(next) = word_chars.iter().skip(1).position(|&ch| ch == '!') {
                    let next = next + 1;
                    if cmd_loc == word_start {
                        cmd_loc = word_start + next + 1;
                    }
                    push_batch_token(
                        &mut tokens,
                        word_start,
                        word_start + next + 1,
                        TokenKind::Variable,
                    );
                    offset = word_start + next + 1;
                }
            } else if is_batch_operator(first) {
                if first == '=' && word_chars.get(1) == Some(&'=') {
                    cmd_loc = skip_batch_space(&chars, offset, end);
                    if continue_processing {
                        push_batch_token(
                            &mut tokens,
                            word_start,
                            word_start + 2,
                            TokenKind::Operator,
                        );
                    }
                    offset = word_start + 2;
                } else if first == '|'
                    && !(batch_is_escaped(&chars, word_start)
                        || batch_text_quoted(&chars, word_start))
                {
                    cmd_loc = skip_batch_space(&chars, word_start + 1, end);
                    push_batch_token(&mut tokens, word_start, word_start + 1, TokenKind::Operator);
                    offset = word_start + 1;
                    continue_processing = true;
                } else {
                    if matches!(first, '>' | ')' | '(' | '&')
                        && !(!continue_processing
                            && (batch_is_escaped(&chars, word_start)
                                || batch_text_quoted(&chars, word_start)))
                    {
                        continue_processing = true;
                        is_not_assigned = false;
                    }
                    let colored = !matches!(first, ')' | '(')
                        && !batch_text_quoted(&chars, word_start)
                        && !batch_is_escaped(&chars, word_start)
                        && !(first == '=' && !is_not_assigned);
                    if colored {
                        push_batch_token(
                            &mut tokens,
                            word_start,
                            word_start + 1,
                            TokenKind::Operator,
                        );
                    }
                    offset = word_start + 1;
                    if first == '=' && is_not_assigned {
                        is_not_assigned = false;
                    }
                }
            } else {
                let length_word = batch_word_length(word_chars);
                offset = word_start + length_word;
            }

            if offset <= word_start {
                offset = word_start + 1;
            }
            offset = skip_batch_space(&chars, offset, end);
        }

        if !continue_processing {
            state.batch_continued_line = batch_is_continuation(&chars);
        }
        (tokens, state)
    }
    /// Tokenize one CMake line following Lexilla's `LexCmake` token classes.
    /// Commands (`instre1`), parameters (`instre2`), user-defined words
    /// (`type1`), control keywords, `${...}` variables, `$ENV{...}`,
    /// generator expressions `$<...>`, numbers, comments, and quoted strings
    /// (with `${...}` interpolation) are highlighted.
    fn tokenize_cmake(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let chars: Vec<char> = line.trim_end_matches(['\r', '\n']).chars().collect();
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        // Continue a `#` comment whose previous line ended with `\`.
        if state.cmake_comment_continue {
            if n > 0 {
                let continues = chars[n - 1] == '\\';
                let comment_end = if continues { n - 1 } else { n };
                if comment_end > 0 {
                    tokens.push(Token::new(0, comment_end, TokenKind::Comment));
                }
                state.cmake_comment_continue = continues;
            } else {
                state.cmake_comment_continue = false;
            }
            return (tokens, state);
        }

        // Continue a bracket comment `#[[ ... ]]` / `#[=[ ... ]=]`.
        if let Some(level) = state.cmake_bracket_comment {
            match find_cmake_bracket_close(&chars, 0, level) {
                Some(close_end) => {
                    tokens.push(Token::new(0, close_end, TokenKind::Comment));
                    state.cmake_bracket_comment = None;
                    i = close_end;
                }
                None => {
                    if n > 0 {
                        tokens.push(Token::new(0, n, TokenKind::Comment));
                    }
                    return (tokens, state);
                }
            }
        }

        // Continue a quoted string from the previous line (backslash line
        // continuation).
        if let Some(quote) = state.in_string {
            if matches!(quote, '"' | '\'' | '`') {
                let (next, closed, continued) =
                    scan_cmake_string(&chars, 0, quote, false, &mut tokens);
                i = next;
                state.in_string = if closed || !continued {
                    None
                } else {
                    Some(quote)
                };
                if state.in_string.is_some() {
                    return (tokens, state);
                }
            } else {
                state.in_string = None;
            }
        }

        while i < n {
            let c = chars[i];
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            if c == '#' {
                if let Some((level, content_start)) = cmake_bracket_comment_open(&chars, i) {
                    match find_cmake_bracket_close(&chars, content_start, level) {
                        Some(close_end) => {
                            tokens.push(Token::new(i, close_end, TokenKind::Comment));
                            i = close_end;
                        }
                        None => {
                            tokens.push(Token::new(i, n, TokenKind::Comment));
                            state.cmake_bracket_comment = Some(level);
                            return (tokens, state);
                        }
                    }
                } else {
                    let continues = chars[n - 1] == '\\';
                    let comment_end = if continues { n - 1 } else { n };
                    if comment_end > i {
                        tokens.push(Token::new(i, comment_end, TokenKind::Comment));
                    }
                    state.cmake_comment_continue = continues;
                    return (tokens, state);
                }
                continue;
            }
            if matches!(c, '"' | '\'' | '`') {
                let (next, closed, continued) = scan_cmake_string(&chars, i, c, true, &mut tokens);
                i = next;
                if !closed {
                    if continued {
                        state.in_string = Some(c);
                        return (tokens, state);
                    }
                    state.in_string = None;
                }
                continue;
            }
            if c == '$' {
                if let Some(var_end) = scan_cmake_variable(&chars, i) {
                    tokens.push(Token::new(i, var_end, TokenKind::Variable));
                    i = var_end;
                } else {
                    // Leave an unclosed `$...` reference unclassified until the
                    // next whitespace or syntactic token start, so words inside
                    // it (for example `${STATUS)`) are not classified on their
                    // own.
                    let mut j = i + 1;
                    while j < n
                        && !chars[j].is_whitespace()
                        && !matches!(chars[j], '"' | '\'' | '`' | '#')
                    {
                        j += 1;
                    }
                    i = j;
                }
                continue;
            }
            if is_cmake_word_char(c) {
                let start = i;
                i += 1;
                while i < n && is_cmake_word_char(chars[i]) {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                if let Some(kind) = self.classify_cmake_word(&word) {
                    tokens.push(Token::new(start, i, kind));
                }
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }

    /// Classify one CMake word using the same precedence as
    /// `classifyWordCmake`: control words, commands, parameters, user-defined
    /// words, then plain decimal integers.
    fn classify_cmake_word(&self, word: &str) -> Option<TokenKind> {
        if word.eq_ignore_ascii_case("macro") || word.eq_ignore_ascii_case("endmacro") {
            return Some(TokenKind::MacroDef);
        }
        if word.eq_ignore_ascii_case("if")
            || word.eq_ignore_ascii_case("endif")
            || word.eq_ignore_ascii_case("elseif")
            || word.eq_ignore_ascii_case("else")
        {
            return Some(TokenKind::IfDef);
        }
        if word.eq_ignore_ascii_case("while") || word.eq_ignore_ascii_case("endwhile") {
            return Some(TokenKind::WhileDef);
        }
        if word.eq_ignore_ascii_case("foreach") || word.eq_ignore_ascii_case("endforeach") {
            return Some(TokenKind::ForeachDef);
        }
        if self.keywords.contains(&word.to_ascii_lowercase()) {
            return Some(TokenKind::Command);
        }
        if self.keywords2.contains(word) {
            return Some(TokenKind::Parameter);
        }
        if self.types.contains(word) {
            return Some(TokenKind::UserDefined);
        }
        if is_cmake_number(word) {
            return Some(TokenKind::Number);
        }
        None
    }

    /// Tokenize one PowerShell line following Lexilla's `LexPowerShell`.
    ///
    /// `#` line comments, `<# ... #>` comment stream blocks, comment-based
    /// help keywords (`.SYNOPSIS`), single/double-quoted strings (both may
    /// span lines), here-strings (`HERE STRING` / `HERE CHARACTER`, closed by
    /// a delimiter at column 0), `$variables`, numbers, operators and
    /// case-insensitive keyword classes (`INSTRUCTION WORD`, `CMDLET`,
    /// `ALIAS`, `FUNCTION`, `USER KEYWORDS`) are distinguished.
    fn tokenize_powershell(&self, line: &str, mut state: LexState) -> (Vec<Token>, LexState) {
        let mut chars: Vec<char> = line.chars().collect();
        let end = chars
            .iter()
            .rposition(|ch| !matches!(ch, '\r' | '\n'))
            .map_or(0, |pos| pos + 1);
        chars.truncate(end);
        let n = chars.len();
        let mut tokens = Vec::new();
        let mut i = 0usize;

        // Continue a here-string from the previous line; its closing delimiter
        // must start at column 0.
        if let Some(quote) = state.powershell_here_quote {
            let kind = powershell_here_kind(quote);
            if n >= 2 && chars[0] == quote && chars[1] == '@' {
                tokens.push(Token::new(0, 2, kind));
                state.powershell_here_quote = None;
                i = 2;
            } else {
                if n > 0 {
                    tokens.push(Token::new(0, n, kind));
                }
                return (tokens, state);
            }
        }

        // Continue a single/double-quoted string from the previous line.
        if let Some(quote) = state.in_string {
            match quote {
                '"' => {
                    let (end, closed) = scan_powershell_double_string(&chars, 0);
                    if end > 0 {
                        tokens.push(Token::new(0, end, TokenKind::String));
                    }
                    if !closed {
                        return (tokens, state);
                    }
                    state.in_string = None;
                    i = end;
                }
                '\'' => {
                    let (end, closed) = scan_powershell_single_string(&chars, 0);
                    if end > 0 {
                        tokens.push(Token::new(0, end, TokenKind::Char));
                    }
                    if !closed {
                        return (tokens, state);
                    }
                    state.in_string = None;
                    i = end;
                }
                _ => state.in_string = None,
            }
        }

        // Continue a `<# ... #>` comment stream from the previous line.
        if state.in_block_comment {
            let mut ws = 0usize;
            while ws < n && matches!(chars[ws], ' ' | '\t') {
                ws += 1;
            }
            if chars.get(ws) == Some(&'.')
                && chars
                    .get(ws + 1)
                    .is_some_and(|ch| powershell_is_word_char(*ch))
            {
                let mut key_end = ws + 2;
                while key_end < n && powershell_is_word_char(chars[key_end]) {
                    key_end += 1;
                }
                let word: String = chars[ws + 1..key_end].iter().collect();
                let kind = if self.types4.contains(&word.to_ascii_lowercase()) {
                    TokenKind::CommentDocKeyword
                } else {
                    TokenKind::CommentStream
                };
                if ws > 0 {
                    tokens.push(Token::new(0, ws, TokenKind::CommentStream));
                }
                tokens.push(Token::new(ws, key_end, kind));
                i = key_end;
            } else {
                i = 0;
            }
            if let Some(pos) = find_seq(&chars, i, "#>") {
                let close_end = pos + 2;
                if close_end > i {
                    tokens.push(Token::new(i, close_end, TokenKind::CommentStream));
                }
                state.in_block_comment = false;
                i = close_end;
            } else {
                if n > i {
                    tokens.push(Token::new(i, n, TokenKind::CommentStream));
                }
                return (tokens, state);
            }
        }

        while i < n {
            let c = chars[i];
            if matches!(c, ' ' | '\t') {
                i += 1;
                continue;
            }
            if c == '#' {
                tokens.push(Token::new(i, n, TokenKind::Comment));
                break;
            }
            if c == '<' && chars.get(i + 1) == Some(&'#') {
                if let Some(pos) = find_seq(&chars, i + 1, "#>") {
                    let close_end = pos + 2;
                    tokens.push(Token::new(i, close_end, TokenKind::CommentStream));
                    i = close_end;
                } else {
                    tokens.push(Token::new(i, n, TokenKind::CommentStream));
                    state.in_block_comment = true;
                    return (tokens, state);
                }
                continue;
            }
            if c == '"' {
                let (end, closed) = scan_powershell_double_string(&chars, i + 1);
                tokens.push(Token::new(i, end, TokenKind::String));
                i = end;
                if !closed {
                    state.in_string = Some('"');
                    return (tokens, state);
                }
                continue;
            }
            if c == '\'' {
                let (end, closed) = scan_powershell_single_string(&chars, i + 1);
                tokens.push(Token::new(i, end, TokenKind::Char));
                i = end;
                if !closed {
                    state.in_string = Some('\'');
                    return (tokens, state);
                }
                continue;
            }
            if c == '@' && matches!(chars.get(i + 1).copied(), Some('"') | Some('\'')) {
                let quote = chars[i + 1];
                tokens.push(Token::new(i, n, powershell_here_kind(quote)));
                state.powershell_here_quote = Some(quote);
                return (tokens, state);
            }
            if c == '$' {
                let start = i;
                let mut j = i + 1;
                while j < n && powershell_is_word_char(chars[j]) {
                    j += 1;
                }
                // Scope-qualified variables (`$env:PATH`, `$global:x`).
                while j + 1 < n && chars[j] == ':' && powershell_is_word_char(chars[j + 1]) {
                    j += 1;
                    while j < n && powershell_is_word_char(chars[j]) {
                        j += 1;
                    }
                }
                tokens.push(Token::new(start, j, TokenKind::Variable));
                i = j;
                continue;
            }
            let prev = i.checked_sub(1).map(|idx| chars[idx]);
            if c.is_ascii_digit()
                || (prev != Some('.')
                    && c == '.'
                    && chars.get(i + 1).is_some_and(|ch| ch.is_ascii_digit()))
            {
                let start = i;
                let mut j = i + 1;
                while j < n
                    && powershell_is_numeric_char(
                        Some(chars[j - 1]),
                        chars[j],
                        chars.get(j + 1).copied(),
                    )
                {
                    j += 1;
                }
                if j < n {
                    let next = chars[j];
                    let boundary = matches!(next, ' ' | '\t') || powershell_is_operator(next);
                    if !boundary {
                        if powershell_is_word_char(next) {
                            let mut word_end = j + 1;
                            while word_end < n && powershell_is_word_char(chars[word_end]) {
                                word_end += 1;
                            }
                            let word: String = chars[start..word_end].iter().collect();
                            let kind = self.powershell_word_kind(&word);
                            tokens.push(Token::new(start, word_end, kind));
                            i = word_end;
                        } else {
                            tokens.push(Token::new(start, j, TokenKind::Identifier));
                            i = j;
                        }
                        continue;
                    }
                }
                tokens.push(Token::new(start, j, TokenKind::Number));
                i = j;
                continue;
            }
            if powershell_is_operator(c) {
                let start = i;
                let mut j = i + 1;
                while j < n && powershell_is_operator(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(start, j, TokenKind::Operator));
                i = j;
                continue;
            }
            if powershell_is_word_char(c) {
                let start = i;
                let mut j = i + 1;
                while j < n && powershell_is_word_char(chars[j]) {
                    j += 1;
                }
                let word: String = chars[start..j].iter().collect();
                let kind = self.powershell_word_kind(&word);
                tokens.push(Token::new(start, j, kind));
                i = j;
                continue;
            }
            if c == '`' {
                i = (i + 2).min(n);
                continue;
            }
            i += 1;
        }
        (tokens, state)
    }

    /// Resolve a PowerShell identifier to its keyword class token, ignoring
    /// ASCII case like LexPowerShell's lowered word-list lookup.
    fn powershell_word_kind(&self, word: &str) -> TokenKind {
        let lower = word.to_ascii_lowercase();
        if self.keywords.contains(&lower) {
            TokenKind::Keyword
        } else if self.keywords2.contains(&lower) {
            TokenKind::Keyword2
        } else if self.types.contains(&lower) {
            TokenKind::Type
        } else if self.types2.contains(&lower) {
            TokenKind::Function
        } else if self.types3.contains(&lower) {
            TokenKind::Type3
        } else {
            TokenKind::Identifier
        }
    }
}

/// Batch operator characters (LexBatch `IsBOperator`).
fn is_batch_operator(ch: char) -> bool {
    matches!(
        ch,
        '=' | '+' | '>' | '<' | '|' | '?' | '*' | '&' | '(' | ')'
    )
}

/// Batch separator characters (LexBatch `IsBSeparator`).
fn is_batch_separator(ch: char) -> bool {
    matches!(ch, '\\' | '.' | ';' | '"' | '\'' | '/')
}

/// Batch operator or separator characters (LexBatch `IsBPunctuation`).
fn is_batch_punctuation(ch: char) -> bool {
    is_batch_operator(ch) || is_batch_separator(ch)
}

/// Characters that terminate a batch word (LexBatch `IsBEndWord`).
fn is_batch_end_word(ch: char) -> bool {
    is_batch_punctuation(ch) || matches!(ch, '%' | '!')
}

/// Length of the next word up to a batch word terminator.
fn batch_word_length(word: &[char]) -> usize {
    word.iter()
        .position(|&ch| is_batch_end_word(ch))
        .unwrap_or(word.len())
}

fn is_batch_letter(ch: Option<char>) -> bool {
    ch.is_some_and(|ch| ch.is_ascii_alphabetic())
}

/// Whether the character at `pos` is escaped by an odd run of `^` before it.
fn batch_is_escaped(line: &[char], pos: usize) -> bool {
    let mut i = pos;
    let mut escaped = false;
    while i > 0 {
        i -= 1;
        if line[i] == '^' {
            escaped = !escaped;
        } else {
            break;
        }
    }
    escaped
}

fn batch_is_quoted_by(prefix: &[char], quote: char) -> bool {
    let mut quoted = false;
    for (index, &ch) in prefix.iter().enumerate() {
        if ch == quote && !batch_is_escaped(prefix, index) {
            quoted = !quoted;
        }
    }
    quoted
}

/// Whether `line[..end_pos]` leaves a double or single quote open.
fn batch_text_quoted(line: &[char], end_pos: usize) -> bool {
    let prefix = &line[..end_pos.min(line.len())];
    batch_is_quoted_by(prefix, '"') || batch_is_quoted_by(prefix, '\'')
}

fn skip_batch_space(chars: &[char], mut i: usize, end: usize) -> usize {
    while i < end && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

fn skip_batch_nonspace(chars: &[char], mut i: usize, end: usize) -> usize {
    while i < end && !chars[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Whether a drive change (`C: ` / `C:\ `) starts at `offset`.
fn batch_drive_change(chars: &[char], offset: usize) -> bool {
    match chars.get(offset + 2) {
        None => true,
        Some(ch) if ch.is_whitespace() => true,
        Some(&'\\') => chars.get(offset + 3).is_none_or(|ch| ch.is_whitespace()),
        _ => false,
    }
}

/// Whether the line ends with an unescaped, unquoted `^` continuation.
fn batch_is_continuation(chars: &[char]) -> bool {
    let Some(&last) = chars.last() else {
        return false;
    };
    let pos = chars.len() - 1;
    last == '^' && !batch_is_escaped(chars, pos) && !batch_text_quoted(chars, pos)
}

/// Push a non-default batch token, merging adjacent tokens of the same kind
/// so a contiguous style run (for example `mytool.exe`) is one token.
fn push_batch_token(tokens: &mut Vec<Token>, start: usize, end: usize, kind: TokenKind) {
    if start >= end || kind == TokenKind::Default {
        return;
    }
    if let Some(last) = tokens.last_mut()
        && last.end == start
        && last.kind == kind
    {
        last.end = end;
        return;
    }
    tokens.push(Token::new(start, end, kind));
}

/// Whether `ch` is whitespace for LexVB's `visibleChars` tracking
/// (`IsASpace`: space or `\t`..`\r`).
fn is_vb_space(ch: char) -> bool {
    ch == ' ' || ('\t'..='\r').contains(&ch)
}

/// Count non-space characters in `chars` for LexVB's `visibleChars`.
fn count_vb_visible(chars: &[char]) -> usize {
    chars.iter().filter(|&&ch| !is_vb_space(ch)).count()
}

/// Whether `ch` starts a LexVB word (`IsAWordStart`).
fn is_vb_word_start(ch: char) -> bool {
    !ch.is_ascii() || ch.is_ascii_alphabetic() || ch == '_'
}

/// Whether `ch` continues a LexVB word (`IsAWordChar` includes `.`).
fn is_vb_word_char(ch: char) -> bool {
    !ch.is_ascii() || ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_')
}

/// Whether `ch` is a VB type-declaration suffix (`IsTypeCharacter`).
fn is_vb_type_char(ch: char) -> bool {
    matches!(ch, '%' | '&' | '@' | '!' | '#' | '$')
}

/// Whether `ch` continues a LexVB number (`IsANumberChar`).
fn is_vb_number_char(ch: char) -> bool {
    ch.is_ascii_hexdigit() || matches!(ch, '.' | '-' | '+' | '_')
}

/// Whether `ch` is a LexVB operator (Scintilla `isoperator`, excluding the
/// eight punctuation marks it omits); `\` is handled separately by the lexer.
fn is_vb_operator(ch: char) -> bool {
    matches!(
        ch,
        '%' | '^'
            | '&'
            | '*'
            | '('
            | ')'
            | '-'
            | '+'
            | '='
            | '|'
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ';'
            | '<'
            | '>'
            | ','
            | '/'
            | '?'
            | '!'
            | '.'
            | '~'
    )
}

/// Scan a VB double-quoted string starting at `start`; returns the end index
/// and whether the closing quote was found (`""` is an embedded quote and a
/// trailing `c` after the closing quote belongs to the string).
fn scan_vb_string(chars: &[char], start: usize) -> (usize, bool) {
    let n = chars.len();
    let mut i = start + 1;
    while i < n {
        if chars[i] == '"' {
            if chars.get(i + 1) == Some(&'"') {
                i += 2;
                continue;
            }
            i += 1;
            if chars.get(i).is_some_and(|ch| ch.eq_ignore_ascii_case(&'c')) {
                i += 1;
            }
            return (i, true);
        }
        i += 1;
    }
    (n, false)
}

/// Scan from a `#` that is not at the start of the line: LexVB treats 1–3
/// digits followed by line end or `,` as a file number (`NUMBER`), and any
/// other content as a date literal, `DATE` if closed by `#`, otherwise
/// `STRING EOL`.
fn scan_vb_hash(chars: &[char], start: usize) -> (usize, TokenKind) {
    let n = chars.len();
    let mut i = start + 1;
    let mut digits = 0usize;
    while i < n {
        let ch = chars[i];
        if ch.is_ascii_digit() {
            digits += 1;
            i += 1;
            if digits > 3 {
                return scan_vb_date(chars, i);
            }
        } else if ch == ',' {
            return (i, TokenKind::Number);
        } else if ch == '#' {
            return (i + 1, TokenKind::Date);
        } else {
            return scan_vb_date(chars, i);
        }
    }
    (n, TokenKind::Number)
}

/// Scan the body of a VB date literal from `start` to the closing `#`.
fn scan_vb_date(chars: &[char], start: usize) -> (usize, TokenKind) {
    let n = chars.len();
    let mut i = start;
    while i < n {
        if chars[i] == '#' {
            return (i + 1, TokenKind::Date);
        }
        i += 1;
    }
    (n, TokenKind::StringEol)
}

/// Whether `ch` continues a CMake word in LexCmake (`isCmakeChar`).
fn is_cmake_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.')
}

/// Whether `word` is a non-empty string of ASCII decimal digits.
fn is_cmake_number(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit())
}

/// Recognize `#[[...]]` / `#[=[...]=]` at `start` and return the delimiter
/// level (`=` count) and the index just after the opening bracket.
fn cmake_bracket_comment_open(chars: &[char], start: usize) -> Option<(u8, usize)> {
    if chars.get(start) != Some(&'#') || chars.get(start + 1) != Some(&'[') {
        return None;
    }
    let mut j = start + 2;
    let mut level = 0u8;
    while j < chars.len() && chars[j] == '=' {
        level = level.checked_add(1)?;
        j += 1;
    }
    if chars.get(j) == Some(&'[') {
        Some((level, j + 1))
    } else {
        None
    }
}

/// Find the closing delimiter of a bracket comment starting at `from`.
/// Returns the index just after the closing delimiter.
fn find_cmake_bracket_close(chars: &[char], from: usize, level: u8) -> Option<usize> {
    let level = usize::from(level);
    let mut j = from;
    while j < chars.len() {
        if chars[j] == ']' {
            let mut k = j + 1;
            let mut equals = 0usize;
            while k < chars.len() && chars[k] == '=' {
                equals += 1;
                k += 1;
            }
            if equals == level && chars.get(k) == Some(&']') {
                return Some(k + 1);
            }
        }
        j += 1;
    }
    None
}

/// Scan a `${...}`, `$ENV{...}` / `$NAME{...}`, or `$<...>` reference
/// beginning at `start` (`$`). Returns the index just after the reference.
fn scan_cmake_variable(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'$') {
        return None;
    }
    match *chars.get(start + 1)? {
        '{' => {
            let end = scan_cmake_braced(chars, start + 2)?;
            (end - start > 3).then_some(end)
        }
        '<' => {
            let end = scan_cmake_genex(chars, start + 2)?;
            (end - start > 3).then_some(end)
        }
        next if next.is_ascii_alphabetic() || next == '_' => {
            let mut j = start + 1;
            while j < chars.len() && is_cmake_word_char(chars[j]) {
                j += 1;
            }
            if chars.get(j) == Some(&'{') {
                let end = scan_cmake_braced(chars, j + 1)?;
                (end > j + 2).then_some(end)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Scan the body of a braced CMake variable up to its matching `}`.
fn scan_cmake_braced(chars: &[char], start: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut j = start;
    while j < chars.len() {
        match chars[j] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                j += 1;
                if depth == 0 {
                    return Some(j);
                }
                continue;
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// Scan a CMake generator expression `$<...>` body up to its matching `>`.
fn scan_cmake_genex(chars: &[char], start: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut j = start;
    while j < chars.len() {
        if chars[j] == '$' && chars.get(j + 1) == Some(&'<') {
            depth += 1;
            j += 2;
            continue;
        }
        if chars[j] == '>' {
            depth -= 1;
            j += 1;
            if depth == 0 {
                return Some(j);
            }
            continue;
        }
        j += 1;
    }
    None
}

/// Scan a CMake quoted string starting at `start` (with `has_opening` true
/// when `start` points at the opening quote, false for a continued line).
/// Returns `(next_index, closed, continues_to_next_line)`. Backslash escapes
/// the next character; `${...}` / `$ENV{...}` / `$<...>` inside the string
/// become `StringVariable` tokens.
fn scan_cmake_string(
    chars: &[char],
    start: usize,
    quote: char,
    has_opening: bool,
    tokens: &mut Vec<Token>,
) -> (usize, bool, bool) {
    let n = chars.len();
    let base = match quote {
        '"' => TokenKind::StringD,
        '\'' => TokenKind::StringR,
        _ => TokenKind::StringL,
    };
    let mut segment_start = start;
    let mut j = if has_opening { start + 1 } else { start };
    while j < n {
        let ch = chars[j];
        if ch == '\\' {
            j += if j + 1 < n { 2 } else { 1 };
            continue;
        }
        if ch == quote {
            j += 1;
            if j > segment_start {
                tokens.push(Token::new(segment_start, j, base));
            }
            return (j, true, false);
        }
        if ch == '$'
            && let Some(var_end) = scan_cmake_variable(chars, j)
        {
            if j > segment_start {
                tokens.push(Token::new(segment_start, j, base));
            }
            tokens.push(Token::new(j, var_end, TokenKind::StringVariable));
            j = var_end;
            segment_start = j;
            continue;
        }
        j += 1;
    }
    if segment_start < n {
        tokens.push(Token::new(segment_start, n, base));
    }
    (n, false, cmake_line_continues(chars))
}

/// Whether a line ends with an odd number of backslashes (ignoring trailing
/// spaces/tabs), continuing a CMake quoted string onto the next line.
fn cmake_line_continues(chars: &[char]) -> bool {
    let mut end = chars.len();
    while end > 0 && matches!(chars[end - 1], ' ' | '\t') {
        end -= 1;
    }
    let trailing = chars[..end]
        .iter()
        .rev()
        .take_while(|&&ch| ch == '\\')
        .count();
    trailing % 2 == 1
}

/// Token kind for a PowerShell here-string opened with `quote` (`"` or `'`).
fn powershell_here_kind(quote: char) -> TokenKind {
    if quote == '"' {
        TokenKind::HereString
    } else {
        TokenKind::HereCharacter
    }
}

/// LexPowerShell's `IsAWordChar`: ASCII alphanumerics, `-`, `_` and non-ASCII.
fn powershell_is_word_char(c: char) -> bool {
    (c as u32) >= 0x80 || c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

/// Lexilla's `isoperator` character set used by LexPowerShell.
fn powershell_is_operator(c: char) -> bool {
    matches!(
        c,
        '%' | '^'
            | '&'
            | '*'
            | '('
            | ')'
            | '-'
            | '+'
            | '='
            | '|'
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ';'
            | '<'
            | '>'
            | ','
            | '/'
            | '?'
            | '!'
            | '.'
            | '~'
    )
}

/// LexPowerShell's `IsNumericLiteral` on lowercased neighbouring characters.
fn powershell_is_numeric_char(prev: Option<char>, ch: char, next: Option<char>) -> bool {
    let lower = |c: char| c.to_ascii_lowercase();
    let ch = lower(ch);
    let prev = prev.map(lower);
    let next = next.map(lower);
    ch.is_ascii_digit()
        || (ch == 'x' && prev == Some('0'))
        || ('a'..='f').contains(&ch)
        || (ch == '.' && next != Some('.'))
        || (matches!(ch, '+' | '-') && prev == Some('e'))
        || matches!(
            ch,
            'g' | 'k' | 'l' | 'm' | 'n' | 'p' | 's' | 't' | 'u' | 'y'
        )
}

/// Scan a PowerShell double-quoted string body from `start`; a backtick
/// escapes the next character. Returns `(end, closed)`.
fn scan_powershell_double_string(chars: &[char], start: usize) -> (usize, bool) {
    let n = chars.len();
    let mut j = start;
    while j < n {
        match chars[j] {
            '`' => {
                if j + 1 >= n {
                    return (n, false);
                }
                j += 2;
            }
            '"' => return (j + 1, true),
            _ => j += 1,
        }
    }
    (n, false)
}

/// Scan a PowerShell single-quoted string body from `start`. Returns
/// `(end, closed)`.
fn scan_powershell_single_string(chars: &[char], start: usize) -> (usize, bool) {
    let n = chars.len();
    if start >= n {
        return (n, false);
    }
    match chars[start..].iter().position(|&ch| ch == '\'') {
        Some(offset) => (start + offset + 1, true),
        None => (n, false),
    }
}

/// GNU make directives highlighted as `PREPROCESSOR`.
const MAKE_DIRECTIVES: &[&str] = &[
    "include", "sinclude", "ifeq", "ifneq", "ifdef", "ifndef", "else", "endif", "define", "endef",
    "export", "unexport", "override", "vpath", "private", "undefine",
];

/// Assignment operators recognized in makefiles, longest match first.
const MAKE_ASSIGN_OPS: &[&str] = &[":::=", "::=", ":=", "+=", "?=", "="];

/// Left-hand side and operator found at the first top-level `:` or assignment.
struct MakeLhsDelimiter {
    lhs_start: usize,
    lhs_end: usize,
    pos: usize,
    op_end: usize,
    target: bool,
}

/// Recognize a make directive starting at `i` (including `-include`).
fn make_directive_at(chars: &[char], i: usize, end: usize) -> Option<(usize, &'static str)> {
    if i >= end {
        return None;
    }
    if starts_with(chars, i, "-include") {
        let word_end = i + "-include".chars().count();
        let boundary = word_end >= end || !is_ident_continue(chars[word_end]);
        if boundary && !make_followed_by_delimiter(chars, word_end, end) {
            return Some((word_end, "-include"));
        }
    }
    if !chars[i].is_ascii_alphabetic() {
        return None;
    }
    let mut j = i + 1;
    while j < end && chars[j].is_ascii_alphabetic() {
        j += 1;
    }
    if j < end && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
        return None;
    }
    let word: String = chars[i..j].iter().collect();
    let directive = MAKE_DIRECTIVES.iter().copied().find(|d| *d == word)?;
    if make_followed_by_delimiter(chars, j, end) {
        return None;
    }
    Some((j, directive))
}

/// Whether the word ending at `after` is followed by an assignment operator
/// or `:`, in which case it is a variable/target name rather than a directive.
fn make_followed_by_delimiter(chars: &[char], after: usize, end: usize) -> bool {
    let mut k = after;
    while k < end && chars[k].is_whitespace() {
        k += 1;
    }
    if k >= end {
        return false;
    }
    chars[k] == ':' || MAKE_ASSIGN_OPS.iter().any(|op| starts_with(chars, k, op))
}

/// Find the first top-level `:` or assignment operator on a makefile line,
/// skipping variable references and ignoring text after an unescaped `#`.
fn find_make_lhs_delimiter(chars: &[char], start: usize, end: usize) -> Option<MakeLhsDelimiter> {
    let mut j = start;
    let mut lhs_start: Option<usize> = None;
    let mut last_non_space_end = 0usize;
    while j < end {
        let c = chars[j];
        if c == '$' && j + 1 < end && matches!(chars[j + 1], '(' | '{') {
            if lhs_start.is_none() {
                lhs_start = Some(j);
            }
            let (ref_end, closed) = scan_make_reference(chars, j, end);
            if !closed {
                return None;
            }
            last_non_space_end = ref_end;
            j = ref_end;
            continue;
        }
        if c == '#' && (j == 0 || chars[j - 1] != '\\') {
            return None;
        }
        if let Some(op_len) = make_assignment_op_len(chars, j, end) {
            return Some(MakeLhsDelimiter {
                lhs_start: lhs_start.unwrap_or(j),
                lhs_end: last_non_space_end,
                pos: j,
                op_end: j + op_len,
                target: false,
            });
        }
        if c == ':' {
            let op_len = if j + 1 < end && chars[j + 1] == ':' {
                2
            } else {
                1
            };
            return Some(MakeLhsDelimiter {
                lhs_start: lhs_start.unwrap_or(j),
                lhs_end: last_non_space_end,
                pos: j,
                op_end: j + op_len,
                target: true,
            });
        }
        if !c.is_whitespace() {
            if lhs_start.is_none() {
                lhs_start = Some(j);
            }
            last_non_space_end = j + 1;
        }
        j += 1;
    }
    None
}

/// Length of an assignment operator starting at `i`, if any.
fn make_assignment_op_len(chars: &[char], i: usize, end: usize) -> Option<usize> {
    for op in MAKE_ASSIGN_OPS {
        let len = op.chars().count();
        if i + len <= end && starts_with(chars, i, op) {
            return Some(len);
        }
    }
    None
}

/// Tokenize a target list LHS: whitespace-separated names become `Target`,
/// while `$(...)` / `${...}` elements become `Identifier` (or `Ideol` when
/// unclosed).
fn scan_make_target_lhs(chars: &[char], start: usize, end: usize, tokens: &mut Vec<Token>) {
    let mut i = start;
    while i < end {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        if chars[i] == '$' && i + 1 < end && matches!(chars[i + 1], '(' | '{') {
            let (ref_end, closed) = scan_make_reference(chars, i, end);
            let kind = if closed {
                TokenKind::Identifier
            } else {
                TokenKind::Ideol
            };
            tokens.push(Token::new(i, ref_end, kind));
            i = ref_end;
            if !closed {
                return;
            }
            continue;
        }
        let name_start = i;
        while i < end
            && !chars[i].is_whitespace()
            && !(chars[i] == '$' && i + 1 < end && matches!(chars[i + 1], '(' | '{'))
        {
            i += 1;
        }
        tokens.push(Token::new(name_start, i, TokenKind::Target));
    }
}

/// Scan a `$(...)` / `${...}` reference starting at `start` (which points at
/// `$`). Returns `(end, closed)` with `end` exclusive; unclosed references
/// extend to `end`.
fn scan_make_reference(chars: &[char], start: usize, end: usize) -> (usize, bool) {
    let mut stack: Vec<(char, char)> = Vec::new();
    if start + 1 >= end {
        return (end, false);
    }
    stack.push(if chars[start + 1] == '(' {
        ('(', ')')
    } else {
        ('{', '}')
    });
    let mut j = start + 2;
    while j < end {
        if chars[j] == '$' && j + 1 < end {
            match chars[j + 1] {
                '(' => {
                    stack.push(('(', ')'));
                    j += 2;
                    continue;
                }
                '{' => {
                    stack.push(('{', '}'));
                    j += 2;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(&(open, close)) = stack.last() {
            if chars[j] == open {
                stack.push((open, close));
                j += 1;
                continue;
            }
            if chars[j] == close {
                stack.pop();
                j += 1;
                if stack.is_empty() {
                    return (j, true);
                }
                continue;
            }
        }
        j += 1;
    }
    (end, false)
}

/// Scan token positions after a target/assignment or directive on a normal
/// makefile line.
fn scan_make_rest(chars: &[char], mut i: usize, end: usize, tokens: &mut Vec<Token>) {
    while i < end {
        if chars[i] == '#' && (i == 0 || chars[i - 1] != '\\') {
            tokens.push(Token::new(i, end, TokenKind::Comment));
            return;
        }
        if chars[i] == '$' && i + 1 < end && matches!(chars[i + 1], '(' | '{') {
            let (ref_end, closed) = scan_make_reference(chars, i, end);
            let kind = if closed {
                TokenKind::Identifier
            } else {
                TokenKind::Ideol
            };
            tokens.push(Token::new(i, ref_end, kind));
            i = ref_end;
            if !closed {
                return;
            }
            continue;
        }
        if is_make_delimiter(chars[i]) {
            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
        }
        i += 1;
    }
}

/// Recipe and `define` block lines highlight variable references only.
fn scan_make_references(chars: &[char], mut i: usize, end: usize, tokens: &mut Vec<Token>) {
    while i < end {
        if chars[i] == '$' && i + 1 < end && matches!(chars[i + 1], '(' | '{') {
            let (ref_end, closed) = scan_make_reference(chars, i, end);
            let kind = if closed {
                TokenKind::Identifier
            } else {
                TokenKind::Ideol
            };
            tokens.push(Token::new(i, ref_end, kind));
            i = ref_end;
            if !closed {
                return;
            }
            continue;
        }
        i += 1;
    }
}

/// Makefile delimiter characters styled as `OPERATOR` outside targets and
/// variable references.
fn is_make_delimiter(c: char) -> bool {
    matches!(c, ':' | '=' | ';' | ',' | '(' | ')' | '$' | '{' | '}' | '|')
}

/// Find the next PHP closing tag `?>` at or after `start`, ignoring it inside
/// single/double-quoted strings, heredoc bodies, and block comments. Line
/// comments (`//`, `#`) do allow `?>` to close PHP, matching PHP semantics.
fn find_php_close_tag(chars: &[char], start: usize, state: &LexState) -> Option<usize> {
    if state.heredoc.is_active() {
        let rel_end = state.heredoc.terminator_end(&chars[start..])?;
        let end = start + rel_end;
        let mut rest_state = state.clone();
        rest_state.heredoc = HeredocState::default();
        rest_state.in_string = None;
        rest_state.in_block_comment = false;
        rest_state.php_complex_depth = 0;
        rest_state.php_complex_quote = None;
        return find_php_close_tag(chars, end, &rest_state);
    }
    let n = chars.len();
    let mut i = start;
    let mut in_string = state.in_string;
    let mut in_block_comment = state.in_block_comment;
    let mut complex_depth = state.php_complex_depth;
    let mut complex_quote = state.php_complex_quote;
    while i < n {
        if in_block_comment {
            if starts_with(chars, i, "*/") {
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if complex_depth > 0 {
            let (closed, remaining_depth, remaining_quote) =
                scan_php_brace_expr(chars, i, n, complex_depth, complex_quote);
            if let Some(end) = closed {
                complex_depth = 0;
                complex_quote = None;
                i = end;
                continue;
            }
            let _ = (remaining_depth, remaining_quote);
            return None;
        }
        if let Some(quote) = in_string {
            if chars[i] == '\\' {
                i += 2;
                continue;
            }
            if chars[i] == quote {
                in_string = None;
                i += 1;
                continue;
            }
            if quote == '"' {
                if chars[i] == '{' && chars.get(i + 1) == Some(&'$') {
                    let (closed, _, _) = scan_php_brace_expr(chars, i, n, 0, None);
                    if let Some(end) = closed {
                        i = end;
                        continue;
                    }
                    return None;
                }
                if chars[i] == '$' && chars.get(i + 1) == Some(&'{') {
                    let (closed, _, _) = scan_php_brace_expr(chars, i + 1, n, 0, None);
                    if let Some(end) = closed {
                        i = end;
                        continue;
                    }
                    return None;
                }
            }
            i += 1;
            continue;
        }
        if starts_with(chars, i, "/*") {
            in_block_comment = true;
            i += 2;
            continue;
        }
        if starts_with(chars, i, "//") || (chars[i] == '#' && chars.get(i + 1) != Some(&'[')) {
            return find_seq(chars, i + 1, "?>");
        }
        if matches!(chars[i], '\'' | '"' | '`') {
            in_string = Some(chars[i]);
            i += 1;
            continue;
        }
        if starts_with(chars, i, "<<<") && scan_heredoc(chars, i, false).is_some() {
            // The heredoc body begins on the next line; `?>` on this line is
            // part of the opener, not a closing tag.
            return None;
        }
        if chars[i] == '?' && chars.get(i + 1) == Some(&'>') {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Tokenize `chars[start..end]` with the dedicated embedded lexer `lexer`,
/// shifting token offsets back to the enclosing line and tagging the style
/// scope. The returned state is merged into `state` so multi-line strings and
/// block comments carry over.
fn tokenize_embedded_with(
    lexer: &Lexer,
    chars: &[char],
    start: usize,
    end: usize,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
    embedded: Embedded,
) {
    let segment: String = chars[start..end].iter().collect();
    let (segment_tokens, next_state) = lexer.tokenize_line(&segment, state.clone());
    *state = next_state;
    for mut token in segment_tokens {
        token.start += start;
        token.end += start;
        token.embedded = embedded;
        tokens.push(token);
    }
}

/// Determine the tokenizer kind for `language`. Returns `None` (no
/// highlighting) for languages without comments and without registered
fn is_tag_name_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || !ch.is_ascii()
}

/// Classify one diff line like Lexilla's `StyleForLine`.
fn diff_line_kind(line: &str) -> TokenKind {
    let chars: Vec<char> = line.chars().collect();
    let at = |index: usize| chars.get(index).copied();
    if line.starts_with("diff ") || line.starts_with("Index: ") {
        return TokenKind::Command;
    }
    if line.starts_with("---") && at(3) != Some('-') {
        // In a context diff, `---` appears in both headers and position
        // markers. A bare `---` line matches upstream's newline case.
        return match at(3) {
            Some(' ') => {
                if diff_atoi_nonzero(&chars[4..]) && !line.contains('/') {
                    TokenKind::Position
                } else {
                    TokenKind::Header
                }
            }
            None | Some('\r') | Some('\n') => TokenKind::Position,
            _ => TokenKind::Deleted,
        };
    }
    if line.starts_with("+++ ") {
        // Upstream applies the same numeric/no-slash test as `--- ` lines.
        return if diff_atoi_nonzero(&chars[4..]) && !line.contains('/') {
            TokenKind::Position
        } else {
            TokenKind::Header
        };
    }
    if line.starts_with("====") {
        return TokenKind::Header;
    }
    if line.starts_with("***") {
        return match at(3) {
            Some(' ') if diff_atoi_nonzero(&chars[4..]) && !line.contains('/') => {
                TokenKind::Position
            }
            Some('*') => TokenKind::Position,
            _ => TokenKind::Header,
        };
    }
    if line.starts_with("? ") {
        return TokenKind::Header;
    }
    let first = at(0).unwrap_or('\0');
    if first == '@' || first.is_ascii_digit() {
        return TokenKind::Position;
    }
    if line.starts_with("++") || line.starts_with("+-") {
        // Upstream styles `++` as PATCH_ADD and `+-` as PATCH_DELETE; the
        // bundled diff styler table has no styles 7..11, so both fall back
        // to the outer line marker (`ADDED`).
        return TokenKind::Added;
    }
    if line.starts_with("-+") || line.starts_with("--") {
        // REMOVED_PATCH_ADD / REMOVED_PATCH_DELETE fall back to DELETED.
        return TokenKind::Deleted;
    }
    match first {
        '-' | '<' => TokenKind::Deleted,
        '+' | '>' => TokenKind::Added,
        '!' => TokenKind::Command,
        ' ' => TokenKind::Default,
        _ => TokenKind::Comment,
    }
}

/// Whether C `atoi`-style numeric text at the start is non-zero.
fn diff_atoi_nonzero(chars: &[char]) -> bool {
    let mut index = 0;
    while index < chars.len() && chars[index].is_ascii_whitespace() {
        index += 1;
    }
    if index < chars.len() && matches!(chars[index], '+' | '-') {
        index += 1;
    }
    let mut value: u64 = 0;
    while index < chars.len() {
        let Some(digit) = chars[index].to_digit(10) else {
            break;
        };
        value = value.saturating_mul(10).saturating_add(u64::from(digit));
        index += 1;
    }
    value != 0
}

fn is_tag_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.') || !ch.is_ascii()
}

fn is_css_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || ch == '-' || !ch.is_ascii()
}

fn is_css_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || !ch.is_ascii()
}

fn is_css_group_at_rule(name: &str) -> bool {
    matches!(
        name,
        "media" | "supports" | "document" | "layer" | "container" | "scope"
    ) || name.ends_with("keyframes")
}

fn css_string_kind(quote: char) -> TokenKind {
    if quote == '"' {
        TokenKind::String
    } else {
        TokenKind::Char
    }
}

/// CSS strings continue across lines only when the line ends with an
/// unescaped backslash (an odd number of trailing backslashes).
fn css_string_continues(chars: &[char]) -> bool {
    let trailing = chars.iter().rev().take_while(|&&ch| ch == '\\').count();
    trailing % 2 == 1
}

/// Whether `ch` is one of LaTeX's special characters (`latexIsSpecial`).
fn latex_is_special(ch: char) -> bool {
    matches!(ch, '#' | '$' | '%' | '&' | '_' | '{' | '}' | ' ')
}

/// Whether `chars[start..end]` is `\name` (ASCII command comparison).
fn latex_command_is(chars: &[char], start: usize, end: usize, name: &str) -> bool {
    let expected = name.chars().count() + 1;
    if end - start != expected || chars[start] != '\\' {
        return false;
    }
    chars[start + 1..end].iter().copied().eq(name.chars())
}

/// Parsed `{environment}` tag following `\begin` or `\end`.
struct LatexTagMatch {
    /// Character index just past the closing `}`.
    end: usize,
    /// Content between the braces (letters and `*` only).
    name: String,
}

/// Validate a LaTeX environment tag starting at `start`, matching upstream
/// `latexIsTagValid`: optional blanks, then `{` with letters / `*` until `}`.
///
/// On failure returns the exclusive end of the invalid span (including the
/// offending character, or the line end when the tag is incomplete).
fn latex_tag_match(chars: &[char], start: usize) -> Result<LatexTagMatch, usize> {
    let n = chars.len();
    let mut j = start;
    while j < n && matches!(chars[j], ' ' | '\t') {
        j += 1;
    }
    if chars.get(j) != Some(&'{') {
        return Err((j + 1).min(n));
    }
    j += 1;
    let name_start = j;
    while j < n {
        if chars[j] == '}' {
            return Ok(LatexTagMatch {
                end: j + 1,
                name: chars[name_start..j].iter().collect(),
            });
        }
        if !chars[j].is_ascii_alphabetic() && chars[j] != '*' {
            return Err(j + 1);
        }
        j += 1;
    }
    Err(n)
}

/// Whether `name` is one of LexLaTeX's display-math environments, allowing
/// one trailing `*` (`align*`, `equation*`, ...).
fn latex_is_math_env(name: &str) -> bool {
    let base = name.strip_suffix('*').unwrap_or(name);
    matches!(
        base,
        "align"
            | "alignat"
            | "flalign"
            | "gather"
            | "multiline"
            | "displaymath"
            | "eqnarray"
            | "equation"
    )
}

/// Find `\end{name}` for one of `names` at or after `from`.
fn latex_find_end_tag(
    chars: &[char],
    from: usize,
    names: &[&str],
) -> Option<(usize, LatexTagMatch)> {
    let n = chars.len();
    let mut p = from;
    while p + 4 <= n {
        if chars[p] == '\\'
            && chars[p + 1] == 'e'
            && chars[p + 2] == 'n'
            && chars[p + 3] == 'd'
            && let Ok(tag) = latex_tag_match(chars, p + 4)
            && names.contains(&tag.name.as_str())
        {
            return Some((p, tag));
        }
        p += 1;
    }
    None
}

/// Emit the body of a LaTeX block comment / verbatim region from `start`,
/// stopping at its `\end{...}` tag. Returns the index after the closing tag,
/// or `None` when the region continues onto the next line.
fn consume_latex_block_region(
    chars: &[char],
    start: usize,
    end_names: &[&str],
    kind: TokenKind,
    tokens: &mut Vec<Token>,
) -> Option<usize> {
    let n = chars.len();
    match latex_find_end_tag(chars, start, end_names) {
        Some((p, tag)) => {
            if p > start {
                tokens.push(Token::new(start, p, kind));
            }
            tokens.push(Token::new(p, p + 4, TokenKind::Command));
            tokens.push(Token::new(p + 4, tag.end, TokenKind::TagClosing));
            Some(tag.end)
        }
        None => {
            if n > start {
                tokens.push(Token::new(start, n, kind));
            }
            None
        }
    }
}

/// Result of scanning the text after a LaTeX command for `[optional]`.
enum LatexCmdOpt {
    /// No optional argument starts here.
    None,
    /// Optional argument closed at this `]` index (inclusive).
    Complete(usize),
    /// `[` opened and no `]` or invalid character before the line end.
    Open,
}

/// Mirror LexLaTeX's `latexIsCmdOpt`: blanks and `*` may precede `[`; the
/// optional body may not contain special characters (`#$%&_{}`) before `]`.
fn latex_scan_cmdopt(chars: &[char], start: usize) -> LatexCmdOpt {
    let n = chars.len();
    let mut j = start;
    let mut before = true;
    while j < n {
        let ch = chars[j];
        if before {
            if ch == '[' {
                before = false;
            } else if !matches!(ch, ' ' | '\t') && ch != '*' {
                return LatexCmdOpt::None;
            }
        } else if ch == ']' {
            return LatexCmdOpt::Complete(j);
        } else if ch > ' ' && latex_is_special(ch) {
            return LatexCmdOpt::None;
        }
        j += 1;
    }
    if before {
        LatexCmdOpt::None
    } else {
        LatexCmdOpt::Open
    }
}

/// Whether `ch` is whitespace for LexMatlab's `IsASpace` check
/// (space or `\t`..`\r`).
fn is_matlab_space(ch: char) -> bool {
    ch == ' ' || ('\t'..='\r').contains(&ch)
}

/// Whether `ch` is a Lexilla operator character usable by LexMatlab.
fn is_matlab_operator(ch: char) -> bool {
    matches!(
        ch,
        '%' | '^'
            | '&'
            | '*'
            | '('
            | ')'
            | '-'
            | '+'
            | '='
            | '|'
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ';'
            | '<'
            | '>'
            | ','
            | '/'
            | '?'
            | '!'
            | '.'
            | '~'
    )
}

/// Whether `ch` continues a MATLAB numeric literal in LexMatlab's `NUMBER`
/// state (upstream accepts a broad, permissive set of suffix characters).
fn matlab_number_continues(ch: char, prev: char) -> bool {
    ch.is_ascii_digit()
        || ch == '.'
        || matches!(
            ch,
            'a'..='f' | 'A'..='F' | 's' | 'S' | 'u' | 'U' | 'i' | 'I' | 'j' | 'J' | '_'
        )
        || ((ch == '+' || ch == '-') && matches!(prev, 'e' | 'E'))
        || (matches!(ch, 'x' | 'X') && prev == '0')
}

/// LexMatlab `CheckKeywordFoldPoint`: fold delta for a MATLAB keyword.
fn matlab_keyword_fold_point(word: &str) -> i32 {
    if matches!(
        word,
        "if" | "for"
            | "switch"
            | "while"
            | "try"
            | "do"
            | "parfor"
            | "classdef"
            | "spmd"
            | "arguments"
            | "methods"
            | "properties"
            | "events"
            | "function"
    ) {
        return 1;
    }
    if word.starts_with("end") || word == "until" {
        return -1;
    }
    0
}

/// Return the first non-space `%{` / `%}` block-comment marker on `chars`,
/// when it is the first non-space text and only whitespace follows it.
fn matlab_comment_marker(chars: &[char]) -> Option<(usize, char)> {
    let pos = chars.iter().position(|ch| !is_matlab_space(*ch))?;
    if chars.get(pos) != Some(&'%') {
        return None;
    }
    let mark = *chars.get(pos + 1)?;
    if !matches!(mark, '{' | '}') {
        return None;
    }
    if !chars[pos + 2..].iter().all(|ch| is_matlab_space(*ch)) {
        return None;
    }
    Some((pos, mark))
}

/// Save the MATLAB sub-lexer state, clearing the class scope when the fold
/// level returned to zero (matching `ColouriseMatlabOctaveDoc`).
fn save_matlab_state(
    mut state: LexState,
    comment_depth: u32,
    folding_level: i32,
    allow_end_op: usize,
    expecting_arguments_block: bool,
    in_arguments_scope: bool,
    in_class_scope: bool,
) -> LexState {
    state.matlab_comment_depth = comment_depth;
    state.matlab_fold_level = folding_level;
    state.matlab_allow_end_op = allow_end_op;
    state.matlab_expecting_arguments_block = expecting_arguments_block;
    state.matlab_in_arguments_scope = in_arguments_scope;
    state.matlab_in_class_scope = in_class_scope && folding_level != 0;
    state
}

/// Outcome of scanning a Fortran string literal within one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FortranStringOutcome {
    /// The closing quote was found.
    Closed,
    /// A free-form trailing `&` continues the string on the next line.
    Continued,
    /// The line ended before the closing quote (`STRING EOL`).
    Unterminated,
    /// Fixed-form code ended at column 72 before the closing quote.
    Truncated,
}

/// Whether `ch` is a Fortran blank (`IsABlank` in LexFortran.cxx).
fn is_fortran_blank(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\u{0b}')
}

/// Whether `ch` continues a Fortran identifier (upstream terminates on `%`).
fn is_fortran_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` continues a Fortran numeric literal in the upstream
/// `SCE_F_NUMBER` state.
fn is_fortran_number_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '%' | '\'' | '"' | '.')
}

/// Whether `ch` is an operator recognised by Lexilla's `isoperator`.
fn is_fortran_operator(ch: char) -> bool {
    matches!(
        ch,
        '%' | '^'
            | '&'
            | '*'
            | '('
            | ')'
            | '-'
            | '+'
            | '='
            | '|'
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ';'
            | '<'
            | '>'
            | ','
            | '/'
            | '?'
            | '!'
            | '.'
            | '~'
    )
}

/// Whether `chars[start..]` starts with `needle`, ignoring ASCII case.
fn fortran_starts_with_ignore_case(chars: &[char], start: usize, needle: &str) -> bool {
    let mut index = start;
    for expected in needle.chars() {
        match chars.get(index) {
            Some(actual) if actual.eq_ignore_ascii_case(&expected) => index += 1,
            _ => return false,
        }
    }
    true
}

/// Whether the comment starter at `pos` is an upstream Fortran compiler
/// directive (`!dir$`, `!dec$`, `cdec$`, `!$omp`, …) instead of a comment.
fn fortran_preprocessor_at(chars: &[char], pos: usize) -> bool {
    [
        "cdec$", "*dec$", "!dec$", "cdir$", "*dir$", "!dir$", "cms$", "*ms$", "!ms$", "!gcc$",
    ]
    .iter()
    .any(|prefix| fortran_starts_with_ignore_case(chars, pos, prefix))
        || chars.get(pos + 1) == Some(&'$')
}

/// Scan a Fortran string body from `scan_from` up to `limit`.
///
/// `scan_from` is just after the opening quote for a fresh string, or the
/// first content character when resuming a continued string. Returns the
/// token end index and how the string ended.
fn scan_fortran_string(
    chars: &[char],
    scan_from: usize,
    quote: char,
    free_form: bool,
    limit: usize,
    line_end: usize,
) -> (usize, FortranStringOutcome) {
    let mut j = scan_from;
    while j < limit {
        let ch = chars[j];
        if free_form && ch == '&' && (j + 1..line_end).all(|index| is_fortran_blank(chars[index])) {
            return (j, FortranStringOutcome::Continued);
        }
        if ch == quote {
            if j + 1 < limit && chars[j + 1] == quote {
                j += 2;
                continue;
            }
            return (j + 1, FortranStringOutcome::Closed);
        }
        j += 1;
    }
    if !free_form && line_end > limit {
        (limit, FortranStringOutcome::Truncated)
    } else {
        (limit, FortranStringOutcome::Unterminated)
    }
}

/// Whether `ch` continues an Erlang word (upstream `IsAWordChar`).
fn is_erlang_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` is an operator in Lexilla's `isoperator` set or `\`.
fn is_erlang_operator(ch: char) -> bool {
    matches!(
        ch,
        '^' | '&'
            | '*'
            | '('
            | ')'
            | '-'
            | '+'
            | '='
            | '|'
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ';'
            | '<'
            | '>'
            | ','
            | '/'
            | '!'
            | '.'
            | '~'
            | '\\'
    )
}

/// Whether `ch` is a valid digit for an Erlang `base#digits` numeral.
fn is_erlang_radix_digit(ch: char, radix: usize) -> bool {
    if !(2..=36).contains(&radix) {
        return false;
    }
    let digit = if ch.is_ascii_digit() {
        ch as usize - '0' as usize
    } else if ch.is_ascii_alphabetic() {
        ch.to_ascii_uppercase() as usize - 'A' as usize + 10
    } else {
        return false;
    };
    digit < radix
}

/// Token kind for a quoted literal in `quote_state`.
fn erlang_quote_token_kind(quote_state: ErlangQuoteState) -> TokenKind {
    match quote_state {
        ErlangQuoteState::String => TokenKind::String,
        ErlangQuoteState::Atom => TokenKind::AtomQuoted,
        ErlangQuoteState::NodeName => TokenKind::NodeNameQuoted,
        ErlangQuoteState::Macro => TokenKind::MacroQuoted,
        ErlangQuoteState::Record => TokenKind::RecordQuoted,
    }
}

/// Scan an Erlang quoted literal starting at `content_start` (just after the
/// opening quote for a fresh literal, or `0` when resuming on a later line).
///
/// A closing quote is escaped only when preceded by an odd number of
/// consecutive backslashes (e.g. `"C:\\"` closes correctly). A quoted atom
/// switches to a quoted node name when it contains `@`. Returns the token end
/// index, whether it closed on this line, and the effective literal state.
fn scan_erlang_quoted(
    chars: &[char],
    content_start: usize,
    mut quote_state: ErlangQuoteState,
) -> (usize, bool, ErlangQuoteState) {
    let n = chars.len();
    let quote = if quote_state == ErlangQuoteState::String {
        '"'
    } else {
        '\''
    };
    let mut backslashes = 0usize;
    let mut j = content_start;
    while j < n {
        let ch = chars[j];
        if ch == quote && backslashes % 2 == 0 {
            return (j + 1, true, quote_state);
        }
        if quote_state == ErlangQuoteState::Atom && ch == '@' {
            quote_state = ErlangQuoteState::NodeName;
        }
        if ch == '\\' {
            backslashes += 1;
        } else {
            backslashes = 0;
        }
        j += 1;
    }
    (n, false, quote_state)
}

/// Scan an Erlang numeral starting at `start` (a digit or a sign followed by
/// a digit). Supports decimals, floats, exponents and `base#digits` forms.
/// Invalid digits or an incomplete exponent produce a `TokenKind::Error` span
/// ending where normal tokenization resumes.
fn scan_erlang_number(chars: &[char], start: usize) -> (usize, TokenKind) {
    let n = chars.len();
    let mut j = start;
    if matches!(chars[j], '+' | '-') {
        j += 1;
    }
    let mut radix = 0usize;
    while j < n && chars[j].is_ascii_digit() {
        radix = radix
            .saturating_mul(10)
            .saturating_add(chars[j] as usize - '0' as usize);
        j += 1;
    }
    if j < n && chars[j] == '#' {
        if !(2..=36).contains(&radix) {
            return (j, TokenKind::Error);
        }
        let base = radix;
        j += 1;
        let digits_start = j;
        while j < n && is_erlang_radix_digit(chars[j], base) {
            j += 1;
        }
        if j == digits_start {
            return (j, TokenKind::Error);
        }
        if j < n && chars[j].is_ascii_alphanumeric() {
            return (j, TokenKind::Error);
        }
        return (j, TokenKind::Number);
    }
    if j + 1 < n && chars[j] == '.' && chars[j + 1].is_ascii_digit() {
        j += 2;
        while j < n && chars[j].is_ascii_digit() {
            j += 1;
        }
    }
    if j < n && matches!(chars[j], 'e' | 'E') {
        let exp_end = j + 1;
        let mut k = exp_end;
        if k < n && matches!(chars[k], '+' | '-') {
            k += 1;
        }
        if k < n && chars[k].is_ascii_digit() {
            k += 1;
            while k < n && chars[k].is_ascii_digit() {
                k += 1;
            }
            j = k;
        } else {
            return (exp_end, TokenKind::Error);
        }
    }
    (j, TokenKind::Number)
}

/// Whether `ch` starts a VHDL identifier (upstream `IsAWordStart`).
fn is_vhdl_word_start(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` continues a VHDL identifier (upstream `IsAWordChar` without
/// the dot, which terminates identifiers in `LexVHDL`).
fn is_vhdl_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Whether `ch` is a VHDL operator (upstream `isoperator`).
fn is_vhdl_operator(ch: char) -> bool {
    matches!(
        ch,
        '%' | '^'
            | '&'
            | '*'
            | '('
            | ')'
            | '-'
            | '+'
            | '='
            | '|'
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ';'
            | '<'
            | '>'
            | ','
            | '/'
            | '?'
            | '!'
            | '.'
            | '~'
    )
}

/// Scan a VHDL number starting at `start` (a digit or `.` followed by a
/// digit). Like upstream it keeps alphanumerics, `.`, `_` and `#` (for
/// `16#FF#` based literals). Signed decimal exponents (`1.0e-3`) are
/// accepted as a small extension over upstream.
fn scan_vhdl_number(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let mut j = start;
    let mut has_hash = false;
    while j < n {
        let ch = chars[j];
        if ch == '#' {
            has_hash = true;
            j += 1;
            continue;
        }
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' {
            j += 1;
            continue;
        }
        if !has_hash
            && matches!(ch, '+' | '-')
            && j > start
            && matches!(chars[j - 1], 'e' | 'E')
            && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit())
        {
            j += 1;
            continue;
        }
        break;
    }
    j
}

/// Scan a VHDL double-quoted string starting at `start`; `""` is an escaped
/// quote. Returns the end index and whether the string closed on this line.
fn scan_vhdl_string(chars: &[char], start: usize) -> (usize, bool) {
    let n = chars.len();
    let mut j = start + 1;
    while j < n {
        if chars[j] == '"' {
            if chars.get(j + 1) == Some(&'"') {
                j += 2;
                continue;
            }
            return (j + 1, true);
        }
        j += 1;
    }
    (n, false)
}

/// Find the end (just past `*/`) of a VHDL block comment starting the search
/// at `start`.
fn find_vhdl_block_comment_end(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = start;
    while j + 1 < n {
        if chars[j] == '*' && chars[j + 1] == '/' {
            return Some(j + 2);
        }
        j += 1;
    }
    None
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

/// Scan a numeric literal starting at `i` (decimal / hex / binary / octal,
/// exponent, and common numeric suffixes like `f32` / `u64` / `L`).
/// Whether `chars[j]` is a `'` digit separator (C++14 / C# 7) sitting between
/// alphanumeric characters, as in `1'000'000`.
fn is_digit_sep(chars: &[char], j: usize) -> bool {
    chars[j] == '\'' && chars.get(j + 1).is_some_and(|c| c.is_ascii_alphanumeric())
}

/// Whether `chars[j]` continues the integer/fraction part of a number.
fn is_num_digit(chars: &[char], j: usize) -> bool {
    chars[j].is_ascii_digit() || is_digit_sep(chars, j)
}

fn scan_number(chars: &[char], i: usize) -> usize {
    let n = chars.len();
    let mut j = i;
    let radix = |c: char| matches!(c, 'x' | 'X' | 'b' | 'B' | 'o' | 'O');
    if chars[j] == '0' && j + 1 < n && radix(chars[j + 1]) {
        j += 2;
        while j < n
            && (chars[j].is_ascii_alphanumeric() || chars[j] == '_' || is_digit_sep(chars, j))
        {
            j += 1;
        }
        return scan_udl_suffix(chars, j);
    }
    while j < n && is_num_digit(chars, j) {
        j += 1;
    }
    // Underscore digit separators (`1_000`). Stop if followed by a letter
    // (potential UDL suffix like `42_km`).
    while j < n && chars[j] == '_' && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit()) {
        j += 1;
        while j < n && is_num_digit(chars, j) {
            j += 1;
        }
    }
    if j < n && chars[j] == '.' && !(j + 1 < n && chars[j + 1] == '.') {
        j += 1;
        while j < n && is_num_digit(chars, j) {
            j += 1;
        }
        // Underscore after decimal fraction.
        while j < n && chars[j] == '_' && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit()) {
            j += 1;
            while j < n && is_num_digit(chars, j) {
                j += 1;
            }
        }
    }
    if j < n && (chars[j] == 'e' || chars[j] == 'E') {
        let mut k = j + 1;
        if k < n && (chars[k] == '+' || chars[k] == '-') {
            k += 1;
        }
        if k < n && chars[k].is_ascii_digit() {
            j = k;
            while j < n && is_num_digit(chars, j) {
                j += 1;
            }
        }
    }
    while j < n
        && matches!(
            chars[j],
            'f' | 'F' | 'l' | 'L' | 'u' | 'U' | 'd' | 'D' | 'i' | 'I' | 'z' | 'Z' | '0'..='9'
        )
    {
        j += 1;
    }
    scan_udl_suffix(chars, j)
}

/// Extend `j` over a C++ user-defined literal suffix (`_km`, `_s`, …) if one
/// starts there.
fn scan_udl_suffix(chars: &[char], j: usize) -> usize {
    let n = chars.len();
    if chars.get(j) != Some(&'_') || !chars.get(j + 1).is_some_and(|c| is_ident_continue(*c)) {
        return j;
    }
    let mut k = j + 1;
    while k < n && is_ident_continue(chars[k]) {
        k += 1;
    }
    k
}

/// Scan a `/…/flags` regular-expression literal. Returns the end index, or
/// `None` when the line ends before the closing `/`.
fn scan_regex(chars: &[char], i: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = i + 1;
    let mut in_class = false;
    let mut escaped = false;
    while j < n {
        let c = chars[j];
        if escaped {
            escaped = false;
            j += 1;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => {
                j += 1;
                while j < n && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                return Some(j);
            }
            '\n' | '\r' => return None,
            _ => {}
        }
        j += 1;
    }
    None
}

/// Keywords that are themselves values (`true`, `null`, …); other keywords are
/// followed by an expression, so a `/` after them is not division.
fn is_value_keyword(word: &str) -> bool {
    matches!(
        word,
        "true" | "false" | "null" | "undefined" | "this" | "super" | "NaN" | "Infinity"
    )
}

/// Python string prefixes (`r`, `u`, `b`, `f` and the valid two-letter
/// combinations, case-insensitive).
fn python_string_kind(quote: char, triple: bool, f_prefix: bool) -> TokenKind {
    let double = quote == '"';
    match (triple, f_prefix, double) {
        (true, true, true) => TokenKind::FTripleDouble,
        (true, true, false) => TokenKind::FTripleSingle,
        (true, false, true) => TokenKind::TripleDouble,
        (true, false, false) => TokenKind::TripleSingle,
        (false, true, true) => TokenKind::FStringDouble,
        (false, true, false) => TokenKind::FStringSingle,
        (false, false, true) => TokenKind::String,
        (false, false, false) => TokenKind::Char,
    }
}

fn is_py_string_prefix(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "r" | "u" | "b" | "f" | "rb" | "br" | "fr" | "rf"
    )
}

/// Whether `c` can begin a PEP 614 decorator expression.
fn is_decorator_expression_start(c: char) -> bool {
    is_ident_start(c)
        || c.is_ascii_digit()
        || matches!(
            c,
            '(' | '[' | '{' | '\'' | '"' | '.' | '-' | '+' | '~' | '*'
        )
}

/// Whether the `$` at `i` is escaped by an odd number of backslashes.
fn preceded_by_odd_backslashes(chars: &[char], i: usize) -> bool {
    let mut count = 0usize;
    let mut k = i;
    while k > 0 && chars[k - 1] == '\\' {
        count += 1;
        k -= 1;
    }
    count % 2 == 1
}

/// Parenthesis depth of a bash arithmetic expansion (`$((...))` / `((...))`)
/// after scanning `chars[..end]`, starting from `depth` carried from earlier
/// lines. A positive result means a `<<` inside is a shift operator, not a
/// heredoc opener.
/// Whether the `$` at `i` starts a bash variable/expansion token handled by
/// the `$` branch (everything except arithmetic `$((`).
fn bash_dollar_token_starts_at(chars: &[char], i: usize) -> bool {
    chars.get(i) == Some(&'$')
        && !(chars.get(i + 1) == Some(&'(') && chars.get(i + 2) == Some(&'('))
}

fn bash_arithmetic_depth_after(
    mut depth: usize,
    initial_quote: Option<char>,
    chars: &[char],
    end: usize,
) -> usize {
    let mut quote: Option<char> = initial_quote;
    let mut i = 0usize;
    while i < end {
        let ch = chars[i];
        if let Some(q) = quote {
            if q == '"' && ch == '\\' {
                i = (i + 2).min(end);
                continue;
            }
            if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '\\' {
            i = (i + 2).min(end);
            continue;
        }
        if matches!(ch, '\'' | '"') {
            quote = Some(ch);
            i += 1;
            continue;
        }
        if depth == 0
            && ch == '#'
            && (i == 0
                || chars[i - 1].is_whitespace()
                || matches!(chars[i - 1], ';' | '&' | '|' | '(' | ')' | '<' | '>'))
        {
            // A shell comment hides anything later on the line.
            break;
        }
        if depth == 0
            && ch == '$'
            && (chars.get(i + 1) == Some(&'{')
                || (chars.get(i + 1) == Some(&'(') && chars.get(i + 2) != Some(&'(')))
        {
            let kind = if chars.get(i + 1) == Some(&'{') {
                BashExpansionKind::BraceParameter
            } else {
                BashExpansionKind::CommandSubstitution
            };
            let mut frames = vec![BashExpansionFrame {
                kind,
                depth: 1,
                quote: None,
                ansi_quote: false,
                backtick_quote: None,
            }];
            let scan = scan_bash_expansion(chars, i + 2, &mut frames);
            if scan.closed {
                i = scan.end;
                continue;
            }
            break;
        }
        if depth == 0
            && ch == '$'
            && chars.get(i + 1) == Some(&'(')
            && chars.get(i + 2) == Some(&'(')
        {
            depth += 2;
            i += 3;
            continue;
        }
        if depth == 0
            && ch == '('
            && chars.get(i + 1) == Some(&'(')
            && (i == 0
                || chars[i - 1].is_whitespace()
                || matches!(chars[i - 1], ';' | '&' | '|' | '('))
        {
            depth += 2;
            i += 2;
            continue;
        }
        if depth > 0 {
            match ch {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        i += 1;
    }
    depth
}

/// Arithmetic depth after `chars[from..end]`, skipping a continued expansion
/// prefix that closed at `from`. A synthetic leading space lets a `((` right
/// after the closing delimiter count as an arithmetic start.
fn bash_arithmetic_depth_after_offset(
    depth: usize,
    initial_quote: Option<char>,
    chars: &[char],
    from: usize,
    end: usize,
) -> usize {
    if from == 0 {
        return bash_arithmetic_depth_after(depth, initial_quote, chars, end);
    }
    if from >= end || from >= chars.len() {
        return depth;
    }
    let end = end.min(chars.len());
    let mut tail = Vec::with_capacity(end - from + 1);
    tail.push(' ');
    tail.extend_from_slice(&chars[from..end]);
    bash_arithmetic_depth_after(depth, None, &tail, tail.len())
}

/// Whether a bash `#` at `i` starts a word-boundary comment. Upstream
/// LexBash treats `#` at column 0 or after a shell metacharacter / whitespace
/// as a comment, matching `setMetaCharacter` (`|&;()<>` plus whitespace).
fn bash_comment_starts_at(chars: &[char], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = chars[i - 1];
    if !(prev.is_whitespace() || matches!(prev, ';' | '&' | '|' | '(' | ')' | '<' | '>')) {
        return false;
    }
    // An odd run of backslashes before the boundary escapes it (`a\ #b`),
    // so the following `#` is part of the same word, not a comment.
    let mut backslashes = 0usize;
    let mut k = i - 1;
    while k > 0 && chars[k - 1] == '\\' {
        backslashes += 1;
        k -= 1;
    }
    backslashes % 2 == 0
}

/// End index of a bash scalar parameter (`$var`, `$1`, `$?`, `$@`, ...) at
/// `i`, or `None` when `chars[i]` is not a scalar expansion.
fn bash_scalar_end(chars: &[char], i: usize) -> Option<usize> {
    let next = *chars.get(i + 1)?;
    if next.is_ascii_alphanumeric() || next == '_' {
        let mut j = i + 2;
        while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
            j += 1;
        }
        Some(j)
    } else if matches!(next, '*' | '@' | '#' | '?' | '-' | '$' | '!') {
        Some(i + 2)
    } else {
        None
    }
}

/// Literal context in which a bash interpolated region is scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BashInterpolatedContext {
    DoubleQuotedString,
    Heredoc,
}

impl BashInterpolatedContext {
    fn expansion_outer(self) -> BashExpansionOuter {
        match self {
            Self::DoubleQuotedString => BashExpansionOuter::DoubleQuotedString,
            Self::Heredoc => BashExpansionOuter::Heredoc,
        }
    }

    fn backtick_outer(self) -> BashBacktickOuter {
        match self {
            Self::DoubleQuotedString => BashBacktickOuter::DoubleQuotedString,
            Self::Heredoc => BashBacktickOuter::Heredoc,
        }
    }
}

/// Push a bash token range when it is non-empty.
fn push_bash_token(tokens: &mut Vec<Token>, start: usize, end: usize, kind: TokenKind) {
    if end > start {
        tokens.push(Token::new(start, end, kind));
    }
}

/// Result of scanning bash backtick command-substitution content on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BashBacktickScan {
    /// Index just past the closing backtick, or `limit` when the substitution
    /// stays open or a comment hides the rest of the line.
    end: usize,
    /// Whether the closing backtick was found on this line.
    closed: bool,
    /// Start of a `#` comment that hides the rest of the line, if any.
    comment_start: Option<usize>,
}

/// Scan bash backtick command-substitution content from `start` (the
/// character after the opening backtick or the current continuation
/// position). Tracks quotes and backslash escapes inside the substitution and
/// splits a `#` comment that starts at the beginning of a command word (line
/// start, after whitespace/metacharacters, or right after the opening
/// backtick). When a comment starts, the substitution stays open because the
/// comment hides the closing backtick on this line.
fn scan_bash_backtick(
    chars: &[char],
    start: usize,
    limit: usize,
    quote: &mut Option<char>,
    ansi_quote: &mut bool,
) -> BashBacktickScan {
    let limit = limit.min(chars.len());
    let mut j = start.min(limit);
    // A `#` starts a comment only at a word boundary, tracked while scanning
    // so escaped whitespace/metacharacters do not look like separators.
    let mut word_start = quote.is_none();
    while j < limit {
        let ch = chars[j];
        if ch == '\\' && (*quote != Some('\'') || *ansi_quote) {
            j = (j + 2).min(limit);
            word_start = false;
            continue;
        }
        if ch == '`' {
            *quote = None;
            *ansi_quote = false;
            return BashBacktickScan {
                end: j + 1,
                closed: true,
                comment_start: None,
            };
        }
        if let Some(q) = *quote {
            if ch == q {
                *quote = None;
                *ansi_quote = false;
            }
            j += 1;
            continue;
        }
        if ch == '#' && word_start && bash_backtick_comment_starts_at(chars, j) {
            return BashBacktickScan {
                end: limit,
                closed: false,
                comment_start: Some(j),
            };
        }
        if ch == '$' && matches!(chars.get(j + 1), Some('\'') | Some('"')) {
            *quote = chars.get(j + 1).copied();
            *ansi_quote = true;
            word_start = false;
            j += 2;
            continue;
        }
        if matches!(ch, '\'' | '"') {
            *quote = Some(ch);
            *ansi_quote = false;
            word_start = false;
            j += 1;
            continue;
        }
        word_start = ch.is_whitespace() || matches!(ch, ';' | '&' | '|' | '(' | ')' | '<' | '>');
        j += 1;
    }
    BashBacktickScan {
        end: limit,
        closed: false,
        comment_start: None,
    }
}

/// Scan a bash interpolated literal region (a double-quoted string or an
/// interpolating heredoc body), splitting shell expansions into `Scalar`,
/// `Param`, and `Backtick` tokens and keeping literal text as `literal_kind`.
/// `closing_quote` is `Some('"')` for double-quoted strings and `None` for
/// heredoc body lines (which stop at `limit`). Returns `(end, closed)`.
#[allow(clippy::too_many_arguments)]
fn scan_bash_interpolated(
    chars: &[char],
    token_start: usize,
    start: usize,
    limit: usize,
    literal_kind: TokenKind,
    closing_quote: Option<char>,
    context: BashInterpolatedContext,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let limit = limit.min(chars.len());
    let mut i = start.min(limit);
    let mut literal_start = token_start.min(limit);
    let outer = context.expansion_outer();
    let backtick_outer = context.backtick_outer();

    // Continue a `$(...)` / `${...}` expansion from the previous line.
    if !state.bash_expansion.is_empty() && state.bash_expansion.outer == outer {
        let kind = state.bash_expansion.token_kind().unwrap_or(literal_kind);
        let scan = scan_bash_expansion(chars, i, &mut state.bash_expansion.frames);
        if let Some(comment_start) = scan.comment_start {
            push_bash_token(tokens, token_start, comment_start, kind);
            push_bash_token(tokens, comment_start, limit, TokenKind::CommentLine);
            return (limit, false);
        }
        push_bash_token(tokens, token_start, scan.end, kind);
        if !scan.closed {
            return (limit, false);
        }
        state.bash_expansion.clear();
        i = scan.end.min(limit);
        literal_start = i;
    }

    // Continue a backtick substitution that started inside the literal on a
    // previous line.
    if state.bash_backtick_outer == backtick_outer {
        let scan = scan_bash_backtick(
            chars,
            i,
            limit,
            &mut state.bash_backtick_quote,
            &mut state.bash_backtick_ansi_quote,
        );
        if let Some(comment_start) = scan.comment_start {
            push_bash_token(tokens, token_start, comment_start, TokenKind::Backtick);
            push_bash_token(tokens, comment_start, limit, TokenKind::CommentLine);
            return (limit, false);
        }
        push_bash_token(tokens, token_start, scan.end, TokenKind::Backtick);
        if !scan.closed {
            return (limit, false);
        }
        state.bash_backtick_outer = BashBacktickOuter::None;
        i = scan.end.min(limit);
        literal_start = i;
    }

    let mut closed_string = false;
    while i < limit {
        let ch = chars[i];
        if let Some(q) = closing_quote
            && ch == q
        {
            i += 1;
            closed_string = true;
            break;
        }
        if ch == '\\' {
            i = (i + 2).min(limit);
            continue;
        }
        if ch == '`' {
            let scan = scan_bash_backtick(
                chars,
                i + 1,
                limit,
                &mut state.bash_backtick_quote,
                &mut state.bash_backtick_ansi_quote,
            );
            push_bash_token(tokens, literal_start, i, literal_kind);
            if let Some(comment_start) = scan.comment_start {
                push_bash_token(tokens, i, comment_start, TokenKind::Backtick);
                push_bash_token(tokens, comment_start, limit, TokenKind::CommentLine);
                state.bash_backtick_outer = backtick_outer;
                return (limit, false);
            }
            tokens.push(Token::new(i, scan.end, TokenKind::Backtick));
            i = scan.end;
            literal_start = i;
            if !scan.closed {
                state.bash_backtick_outer = backtick_outer;
                return (limit, false);
            }
            continue;
        }
        if ch == '$' {
            let next = chars.get(i + 1).copied();
            if next == Some('{') || (next == Some('(') && chars.get(i + 2) != Some(&'(')) {
                let (kind, expansion_kind) = if next == Some('{') {
                    (TokenKind::Param, BashExpansionKind::BraceParameter)
                } else {
                    (TokenKind::Backtick, BashExpansionKind::CommandSubstitution)
                };
                let mut frames = vec![BashExpansionFrame {
                    kind: expansion_kind,
                    depth: 1,
                    quote: None,
                    ansi_quote: false,
                    backtick_quote: None,
                }];
                let scan = scan_bash_expansion(chars, i + 2, &mut frames);
                push_bash_token(tokens, literal_start, i, literal_kind);
                if let Some(comment_start) = scan.comment_start {
                    push_bash_token(tokens, i, comment_start, kind);
                    push_bash_token(tokens, comment_start, limit, TokenKind::CommentLine);
                    state.bash_expansion.frames = frames;
                    state.bash_expansion.outer = outer;
                    return (limit, false);
                }
                if !scan.closed {
                    push_bash_token(tokens, i, scan.end, kind);
                    state.bash_expansion.frames = frames;
                    state.bash_expansion.outer = outer;
                    return (limit, false);
                }
                tokens.push(Token::new(i, scan.end, kind));
                i = scan.end;
                literal_start = i;
                continue;
            }
            if let Some(j) = bash_scalar_end(chars, i) {
                push_bash_token(tokens, literal_start, i, literal_kind);
                tokens.push(Token::new(i, j, TokenKind::Scalar));
                i = j;
                literal_start = i;
                continue;
            }
        }
        i += 1;
    }
    push_bash_token(tokens, literal_start, i, literal_kind);
    (i, closed_string)
}

/// Whether a `#` at `i` inside backtick command substitution content starts a
/// comment. In addition to line start, whitespace, and shell metacharacters,
/// a `#` immediately after the opening backtick begins the substituted command.
fn bash_backtick_comment_starts_at(chars: &[char], i: usize) -> bool {
    bash_comment_starts_at(chars, i) || (i > 0 && chars[i - 1] == '`')
}

/// Result of scanning a bash expansion on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BashExpansionScan {
    /// Index just past the closing delimiter, or the line end when open.
    end: usize,
    /// Whether the outermost expansion closed on this line.
    closed: bool,
    /// Start of a `#` comment that hides the rest of the line, if any. The
    /// expansion stays open when this is set.
    comment_start: Option<usize>,
}

/// Tokenize a bash expansion segment from `scan_start` (the first character
/// after its opening delimiter) into `tokens`. The token from `token_start`
/// uses `kind` until a `#` comment starts inside a command substitution, at
/// which point the comment tail becomes a separate `CommentLine` token and
/// `frames` stays open. Returns `(end, closed)`.
fn push_bash_expansion_tokens(
    chars: &[char],
    token_start: usize,
    scan_start: usize,
    kind: TokenKind,
    frames: &mut Vec<BashExpansionFrame>,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    let scan = scan_bash_expansion(chars, scan_start, frames);
    if let Some(comment_start) = scan.comment_start {
        if comment_start > token_start {
            tokens.push(Token::new(token_start, comment_start, kind));
        }
        tokens.push(Token::new(comment_start, n, TokenKind::CommentLine));
        return (n, false);
    }
    if scan.end > token_start {
        tokens.push(Token::new(token_start, scan.end, kind));
    }
    if scan.closed {
        frames.clear();
    }
    (scan.end, scan.closed)
}

/// Scan an open bash `$(...)` / `${...}` expansion from `start`, updating the
/// frame stack until the outermost expansion closes, a `#` comment starts
/// inside a command substitution, or the line ends. A `#` inside a `${...}`
/// parameter expansion is a bash operator or literal character, not a comment.
fn scan_bash_expansion(
    chars: &[char],
    start: usize,
    frames: &mut Vec<BashExpansionFrame>,
) -> BashExpansionScan {
    let n = chars.len();
    let mut j = start;
    while j < n {
        let Some(index) = frames.len().checked_sub(1) else {
            return BashExpansionScan {
                end: j,
                closed: true,
                comment_start: None,
            };
        };
        let ch = chars[j];
        if let Some(q) = frames[index].quote {
            if (q == '"' || q == '`' || (q == '\'' && frames[index].ansi_quote)) && ch == '\\' {
                j = (j + 2).min(n);
                continue;
            }
            if q == '`' {
                if ch == '`' {
                    frames[index].quote = None;
                    frames[index].ansi_quote = false;
                    frames[index].backtick_quote = None;
                    j += 1;
                    continue;
                }
                if let Some(inner) = frames[index].backtick_quote {
                    if ch == inner {
                        frames[index].backtick_quote = None;
                    }
                    j += 1;
                    continue;
                }
                if matches!(ch, '\'' | '"') {
                    frames[index].backtick_quote = Some(ch);
                    j += 1;
                    continue;
                }
                if ch == '#' && bash_backtick_comment_starts_at(chars, j) {
                    // A shell comment inside backticks hides the rest of the
                    // line, including any closing backtick or expansion
                    // delimiter, but keeps the backtick and outer frames open.
                    return BashExpansionScan {
                        end: n,
                        closed: false,
                        comment_start: Some(j),
                    };
                }
                j += 1;
                continue;
            }
            if ch == q {
                frames[index].quote = None;
                frames[index].ansi_quote = false;
            }
            j += 1;
            continue;
        }
        if ch == '\\' {
            j = (j + 2).min(n);
            continue;
        }
        if ch == '$' && matches!(chars.get(j + 1), Some('\'') | Some('"')) {
            frames[index].quote = chars.get(j + 1).copied();
            frames[index].ansi_quote = true;
            frames[index].backtick_quote = None;
            j += 2;
            continue;
        }
        if matches!(ch, '\'' | '"' | '`') {
            frames[index].quote = Some(ch);
            frames[index].ansi_quote = false;
            frames[index].backtick_quote = None;
            j += 1;
            continue;
        }
        match frames[index].kind {
            BashExpansionKind::CommandSubstitution => {
                if ch == '#' && bash_comment_starts_at(chars, j) {
                    // A shell comment hides the rest of the line, including
                    // any closing delimiter, but the expansion stays open.
                    return BashExpansionScan {
                        end: n,
                        closed: false,
                        comment_start: Some(j),
                    };
                }
                match ch {
                    '$' if chars.get(j + 1) == Some(&'{') => {
                        frames.push(BashExpansionFrame {
                            kind: BashExpansionKind::BraceParameter,
                            depth: 1,
                            quote: None,
                            ansi_quote: false,
                            backtick_quote: None,
                        });
                        j += 2;
                    }
                    '(' => {
                        frames[index].depth += 1;
                        j += 1;
                    }
                    ')' => {
                        frames[index].depth -= 1;
                        j += 1;
                        if frames[index].depth == 0 {
                            frames.pop();
                            if frames.is_empty() {
                                return BashExpansionScan {
                                    end: j,
                                    closed: true,
                                    comment_start: None,
                                };
                            }
                        }
                    }
                    _ => j += 1,
                }
            }
            BashExpansionKind::BraceParameter => match ch {
                '$' if chars.get(j + 1) == Some(&'(') => {
                    frames.push(BashExpansionFrame {
                        kind: BashExpansionKind::CommandSubstitution,
                        depth: 1,
                        quote: None,
                        ansi_quote: false,
                        backtick_quote: None,
                    });
                    j += 2;
                }
                '{' => {
                    frames[index].depth += 1;
                    j += 1;
                }
                '}' => {
                    frames[index].depth -= 1;
                    j += 1;
                    if frames[index].depth == 0 {
                        frames.pop();
                        if frames.is_empty() {
                            return BashExpansionScan {
                                end: j,
                                closed: true,
                                comment_start: None,
                            };
                        }
                    }
                }
                _ => j += 1,
            },
        }
    }
    BashExpansionScan {
        end: n,
        closed: false,
        comment_start: None,
    }
}

/// Parse a heredoc opener at `i` (`<<EOF`, `<<-EOF`, `<<'EOF'`, `<<"EOF"`,
/// PHP `<<<EOT`). Bash additionally accepts whitespace after `<<[-]` and
/// escaped/quoted delimiters such as `<<\EOF` / `<<"A\"B"`. Returns
/// `(terminator, dash, end, quote, quoted)` where `quoted` is true when the
/// delimiter was quoted or backslash-escaped (so bash does not interpolate).
fn scan_heredoc(
    chars: &[char],
    i: usize,
    bash: bool,
) -> Option<(String, bool, usize, Option<char>, bool)> {
    let n = chars.len();
    let mut j = i + 2;
    if chars.get(j) == Some(&'<') {
        j += 1;
    }
    let mut dash = false;
    if j < n && chars[j] == '-' {
        dash = true;
        j += 1;
    }
    if !bash {
        let quote = match chars.get(j) {
            Some(&q @ ('\'' | '"' | '`')) => {
                j += 1;
                Some(q)
            }
            _ => None,
        };
        let start = j;
        while j < n && is_ident_continue(chars[j]) {
            j += 1;
        }
        if j == start {
            return None;
        }
        let term: String = chars[start..j].iter().collect();
        if let Some(q) = quote
            && chars.get(j) == Some(&q)
        {
            j += 1;
        }
        return Some((term, dash, j, quote, quote.is_some()));
    }
    while chars.get(j).is_some_and(|ch| matches!(*ch, ' ' | '\t')) {
        j += 1;
    }
    let quote = match chars.get(j) {
        Some(&q @ ('\'' | '"' | '`')) => {
            j += 1;
            Some(q)
        }
        _ => None,
    };
    let mut term = String::new();
    if let Some(q) = quote {
        let mut closed = false;
        while j < n {
            let ch = chars[j];
            if ch == q {
                j += 1;
                closed = true;
                break;
            }
            if ch == '\\'
                && q != '\''
                && let Some(&escaped) = chars.get(j + 1)
            {
                if q == '"' && !matches!(escaped, '"' | '\\') {
                    term.push(ch);
                }
                term.push(escaped);
                j += 2;
                continue;
            }
            term.push(ch);
            j += 1;
        }
        if !closed || term.is_empty() {
            return None;
        }
        Some((term, dash, j, quote, true))
    } else {
        let mut escaped = false;
        while j < n {
            let ch = chars[j];
            if matches!(
                ch,
                ' ' | '\t' | '\r' | '\n' | ';' | '&' | '|' | '(' | ')' | '<' | '>'
            ) {
                break;
            }
            if ch == '\\' {
                if let Some(&escaped_ch) = chars.get(j + 1) {
                    term.push(escaped_ch);
                    j += 2;
                    escaped = true;
                    continue;
                }
                break;
            }
            term.push(ch);
            j += 1;
        }
        if term.is_empty() {
            return None;
        }
        Some((term, dash, j, quote, escaped))
    }
}

/// Scan a PHP interpolated string segment (double-quoted string or heredoc
/// body), emitting literal `String` tokens and `StringVariable` /
/// `ComplexVariable` tokens for `$name` (including `$arr[...]` / `$obj->prop`
/// shorthand), `{$expr}`, and `${expr}`. `opening_quote` skips the opening
/// quote of a new double-quoted string. `state.php_complex_depth` and
/// `state.php_complex_quote` carry an unfinished `{$...}` / `${...}` across
/// lines. Returns `(end, closed)`.
fn scan_php_interpolated(
    chars: &[char],
    start: usize,
    limit: usize,
    closing_quote: Option<char>,
    opening_quote: bool,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let mut j = start;
    if opening_quote {
        state.php_complex_depth = 0;
        state.php_complex_quote = None;
        if j < limit {
            j += 1;
        }
    }
    let mut literal_start = start;
    if state.php_complex_depth > 0 {
        let (closed, remaining_depth, remaining_quote) = scan_php_brace_expr(
            chars,
            j,
            limit,
            state.php_complex_depth,
            state.php_complex_quote,
        );
        if let Some(end) = closed {
            if end > j {
                tokens.push(Token::new(j, end, TokenKind::ComplexVariable));
            }
            state.php_complex_depth = 0;
            state.php_complex_quote = None;
            j = end;
            literal_start = end;
        } else {
            if limit > j {
                tokens.push(Token::new(j, limit, TokenKind::ComplexVariable));
            }
            state.php_complex_depth = remaining_depth;
            state.php_complex_quote = remaining_quote;
            return (limit, false);
        }
    }
    while j < limit {
        let c = chars[j];
        if c == '\\' {
            j = (j + 2).min(limit);
            continue;
        }
        if Some(c) == closing_quote {
            j += 1;
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, TokenKind::String));
            }
            state.php_complex_depth = 0;
            state.php_complex_quote = None;
            return (j, true);
        }
        if c == '{' && chars.get(j + 1) == Some(&'$') {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, TokenKind::String));
            }
            let (closed, remaining_depth, remaining_quote) =
                scan_php_brace_expr(chars, j, limit, 0, None);
            match closed {
                Some(end) => {
                    tokens.push(Token::new(j, end, TokenKind::ComplexVariable));
                    j = end;
                    literal_start = end;
                }
                None => {
                    tokens.push(Token::new(j, limit, TokenKind::ComplexVariable));
                    state.php_complex_depth = remaining_depth;
                    state.php_complex_quote = remaining_quote;
                    return (limit, false);
                }
            }
            continue;
        }
        if c == '$' && chars.get(j + 1) == Some(&'{') {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, TokenKind::String));
            }
            let (closed, remaining_depth, remaining_quote) =
                scan_php_brace_expr(chars, j + 1, limit, 0, None);
            match closed {
                Some(end) => {
                    tokens.push(Token::new(j, end, TokenKind::ComplexVariable));
                    j = end;
                    literal_start = end;
                }
                None => {
                    tokens.push(Token::new(j, limit, TokenKind::ComplexVariable));
                    state.php_complex_depth = remaining_depth;
                    state.php_complex_quote = remaining_quote;
                    return (limit, false);
                }
            }
            continue;
        }
        if c == '$' {
            let mut name_start = j;
            while name_start < limit && chars[name_start] == '$' {
                name_start += 1;
            }
            if name_start > j && name_start < limit && is_ident_start(chars[name_start]) {
                let mut end = name_start + 1;
                while end < limit && is_ident_continue(chars[end]) {
                    end += 1;
                }
                end = scan_php_variable_postfix(chars, end, limit);
                if j > literal_start {
                    tokens.push(Token::new(literal_start, j, TokenKind::String));
                }
                tokens.push(Token::new(j, end, TokenKind::StringVariable));
                j = end;
                literal_start = end;
                continue;
            }
        }
        j += 1;
    }
    if limit > literal_start {
        tokens.push(Token::new(literal_start, limit, TokenKind::String));
    }
    (limit, false)
}

/// Consume PHP simple-interpolation postfix shorthand (`->prop`, `[key]`)
/// after a `$variable` name.
fn scan_php_variable_postfix(chars: &[char], mut end: usize, limit: usize) -> usize {
    loop {
        if end + 2 < limit
            && chars[end] == '-'
            && chars[end + 1] == '>'
            && is_ident_start(chars[end + 2])
        {
            end += 3;
            while end < limit && is_ident_continue(chars[end]) {
                end += 1;
            }
            continue;
        }
        if end < limit
            && chars[end] == '['
            && let Some(close) = scan_php_bracket(chars, end, limit)
        {
            end = close;
            continue;
        }
        break;
    }
    end
}

/// Find the `]` matching `[` at `open`, ignoring brackets inside quoted text.
/// Returns the index just past the closing `]`.
fn scan_php_bracket(chars: &[char], open: usize, limit: usize) -> Option<usize> {
    let mut depth = 0u8;
    let mut j = open;
    while j < limit {
        match chars[j] {
            '\\' => {
                j = (j + 2).min(limit);
                continue;
            }
            '\'' | '"' => {
                let quote = chars[j];
                j += 1;
                while j < limit {
                    if chars[j] == '\\' {
                        j = (j + 2).min(limit);
                        continue;
                    }
                    let ch = chars[j];
                    j += 1;
                    if ch == quote {
                        break;
                    }
                }
                continue;
            }
            '[' => depth = depth.saturating_add(1),
            ']' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return Some(j + 1);
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// Scan a PHP complex interpolation starting at `start` with `initial_depth`
/// open braces and an optional in-progress quote. Returns
/// `(Some(end), 0, None)` when the matching `}` is found, or
/// `(None, remaining_depth, remaining_quote)` when it continues onto the next
/// line.
fn scan_php_brace_expr(
    chars: &[char],
    start: usize,
    limit: usize,
    initial_depth: u8,
    initial_quote: Option<char>,
) -> (Option<usize>, u8, Option<char>) {
    let mut depth = initial_depth;
    let mut quote = initial_quote;
    let mut j = start;
    while j < limit {
        if let Some(q) = quote {
            if chars[j] == '\\' {
                j = (j + 2).min(limit);
                continue;
            }
            if chars[j] == q {
                quote = None;
            }
            j += 1;
            continue;
        }
        match chars[j] {
            '\\' => {
                j = (j + 2).min(limit);
                continue;
            }
            '\'' | '"' => {
                quote = Some(chars[j]);
                j += 1;
                continue;
            }
            '{' => depth = depth.saturating_add(1),
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return (Some(j + 1), 0, None);
                }
            }
            _ => {}
        }
        j += 1;
    }
    (None, depth, quote)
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

/// Scan a Rust raw string opener at `start` (just after the `r`/`br` prefix).
/// Returns `(end, closed, hashes)`; `hashes` is the number of `#` delimiters.
fn scan_rust_raw(chars: &[char], start: usize) -> Option<(usize, bool, u8)> {
    let n = chars.len();
    let mut j = start;
    let mut hashes = 0u8;
    while j < n && chars[j] == '#' {
        hashes = hashes.saturating_add(1);
        j += 1;
    }
    if j >= n || chars[j] != '"' {
        return None;
    }
    match find_raw_close(chars, j + 1, hashes, false) {
        Some(end) => Some((end, true, hashes)),
        None => Some((n, false, hashes)),
    }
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

/// Scan a Perl package-qualified identifier at `start` (`name`, `Foo::Bar`,
/// `Foo'Bar` legacy separator, or `::Foo`). Returns the end index, or `None`
/// when no identifier starts there. A separator is only consumed when an
/// identifier segment follows, so a trailing `'` stays a quote delimiter.
fn scan_perl_qualified_identifier(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = start;
    if chars.get(j) == Some(&':') && chars.get(j + 1) == Some(&':') {
        if !chars.get(j + 2).is_some_and(|ch| is_ident_start(*ch)) {
            return None;
        }
        j += 2;
    } else if !chars.get(j).is_some_and(|ch| is_ident_start(*ch)) {
        return None;
    }
    j += 1;
    while j < n && is_ident_continue(chars[j]) {
        j += 1;
    }
    loop {
        let separator_len = if chars.get(j) == Some(&':') && chars.get(j + 1) == Some(&':') {
            2
        } else if chars.get(j) == Some(&'\'') {
            1
        } else {
            break;
        };
        if !chars
            .get(j + separator_len)
            .is_some_and(|ch| is_ident_start(*ch))
        {
            break;
        }
        j += separator_len + 1;
        while j < n && is_ident_continue(chars[j]) {
            j += 1;
        }
    }
    Some(j)
}

/// Scan `$` dereference sigils followed by a qualified name (`@$ref`,
/// `%$hashref`). Returns the end index when a name follows.
fn scan_perl_deref_name(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = start;
    while j < n && chars[j] == '$' {
        j += 1;
    }
    if j == start {
        return None;
    }
    scan_perl_qualified_identifier(chars, j)
}

/// Whether `c` is one of the punctuation characters in Perl special scalar
/// variables (`$?`, `$@`, `$!`, `$&`, `$$`, `$"`, ...).
fn is_perl_scalar_special(c: char) -> bool {
    matches!(
        c,
        '?' | '@'
            | '!'
            | '&'
            | '`'
            | '\''
            | '"'
            | '/'
            | '\\'
            | ','
            | ';'
            | '.'
            | '='
            | '-'
            | '~'
            | '+'
            | ':'
            | '*'
            | '<'
            | '>'
            | '('
            | ')'
            | '['
            | ']'
            | '%'
            | '|'
            | '^'
    )
}

/// Scan a Perl sigil variable at `i` (`$scalar`, `@array`, `%hash`, `*glob`)
/// and return `(end, kind)`. `prev_value` disambiguates `%` and `*` operators
/// that follow a value. Returns `None` for bare sigils and operators.
fn scan_perl_variable(chars: &[char], i: usize, prev_value: bool) -> Option<(usize, TokenKind)> {
    let n = chars.len();
    let sigil = *chars.get(i)?;
    let next = *chars.get(i + 1)?;
    match sigil {
        '$' => {
            if next == '{' {
                // `${name}`: style the sigil; the brace stays an operator.
                return Some((i + 1, TokenKind::PerlScalar));
            }
            if next == '#' {
                let mut end = i + 2;
                if chars.get(end).is_some_and(|ch| is_ident_start(*ch))
                    && let Some(qualified) = scan_perl_qualified_identifier(chars, end)
                {
                    end = qualified;
                }
                return Some((end, TokenKind::PerlScalar));
            }
            if next.is_ascii_digit() {
                let mut j = i + 2;
                while j < n && chars[j].is_ascii_digit() {
                    j += 1;
                }
                return Some((j, TokenKind::PerlScalar));
            }
            if next == '$' {
                let mut j = i + 1;
                while j < n && chars[j] == '$' {
                    j += 1;
                }
                if chars.get(j).is_some_and(|ch| is_ident_start(*ch))
                    && let Some(end) = scan_perl_qualified_identifier(chars, j)
                {
                    j = end;
                }
                return Some((j, TokenKind::PerlScalar));
            }
            if next == '^' {
                if chars.get(i + 2).is_some_and(|ch| ch.is_ascii_alphabetic()) {
                    return Some((i + 3, TokenKind::PerlScalar));
                }
                return None;
            }
            if let Some(end) = scan_perl_qualified_identifier(chars, i + 1) {
                return Some((end, TokenKind::PerlScalar));
            }
            if is_perl_scalar_special(next) {
                return Some((i + 2, TokenKind::PerlScalar));
            }
            None
        }
        '@' if next != '[' => {
            if next == '{' {
                return Some((i + 1, TokenKind::PerlArray));
            }
            if let Some(end) = scan_perl_qualified_identifier(chars, i + 1) {
                return Some((end, TokenKind::PerlArray));
            }
            if next == '$'
                && let Some(end) = scan_perl_deref_name(chars, i + 1)
            {
                return Some((end, TokenKind::PerlArray));
            }
            if matches!(next, '+' | '-') {
                return Some((i + 2, TokenKind::PerlArray));
            }
            None
        }
        '%' if !prev_value => {
            if next == '{' {
                return Some((i + 1, TokenKind::PerlHash));
            }
            if let Some(end) = scan_perl_qualified_identifier(chars, i + 1) {
                return Some((end, TokenKind::PerlHash));
            }
            if next == '$'
                && let Some(end) = scan_perl_deref_name(chars, i + 1)
            {
                return Some((end, TokenKind::PerlHash));
            }
            if next == '^' {
                if chars.get(i + 2).is_some_and(|ch| ch.is_ascii_alphabetic()) {
                    return Some((i + 3, TokenKind::PerlHash));
                }
                return None;
            }
            if matches!(next, '!' | '+' | '-') {
                return Some((i + 2, TokenKind::PerlHash));
            }
            None
        }
        '*' if !prev_value && !(i > 0 && chars[i - 1] == '*') => {
            if let Some(end) = scan_perl_qualified_identifier(chars, i + 1) {
                return Some((end, TokenKind::PerlSymbolTable));
            }
            if next == '{' {
                return Some((i + 1, TokenKind::PerlSymbolTable));
            }
            if next == '$'
                && let Some(end) = scan_perl_deref_name(chars, i + 1)
            {
                return Some((end, TokenKind::PerlSymbolTable));
            }
            None
        }
        _ => None,
    }
}

/// Whether `c` is one of the punctuation characters in Perl interpolated
/// special scalar variables (`$$`, `$&`, `$'`, `$/`, `$;`, ...), matching
/// Lexilla's `InterpolateSegment`.
fn is_perl_interpolated_special_scalar(c: char) -> bool {
    matches!(
        c,
        '"' | '$'
            | ';'
            | '<'
            | '>'
            | '&'
            | '`'
            | '\''
            | '+'
            | ','
            | '.'
            | '/'
            | '\\'
            | '%'
            | ':'
            | '='
            | '~'
            | '!'
            | '?'
            | '@'
            | '['
            | ']'
    )
}

/// Scan a Perl variable interpolated in a string, backtick, heredoc, or
/// regex (`$name`, `@name`, `${name}`, `$#array`, `$1`, `$_`, `$?`, `@_`,
/// `@$ref`, `$^W`, ...). Returns the end index. `limit` excludes any closing
/// delimiter, and `closing` prevents a special-character variable from
/// consuming the delimiter itself. `is_pattern` follows Lexilla's regex
/// pattern mode, where `$(`, `$)`, `$|`, `@+`, and `@-` are not variables.
fn scan_perl_interpolated_variable(
    chars: &[char],
    i: usize,
    limit: usize,
    is_pattern: bool,
    closing: Option<char>,
) -> Option<usize> {
    let limit = limit.min(chars.len());
    if i >= limit {
        return None;
    }
    let sigil = chars[i];
    if sigil != '$' && sigil != '@' {
        return None;
    }

    // Word, braced word, `$#array`, and `@$ref` forms.
    let mut s = i + 1;
    let mut braces = false;
    if sigil == '$' && s < limit && chars[s] == '#' {
        s += 1;
    }
    while s < limit && chars[s] == '$' {
        s += 1;
    }
    if s < limit && chars[s] == '{' {
        s += 1;
        braces = true;
    }
    let mut word = false;
    if s < limit {
        if is_ident_start(chars[s]) {
            s += 1;
            while s < limit && is_ident_continue(chars[s]) {
                s += 1;
            }
            // Package-qualified segments (`$Foo::Bar`, legacy `$Foo'Bar`).
            // Do not consume a `'` that is the active string delimiter.
            loop {
                let separator_len = if s + 1 < limit && chars[s] == ':' && chars[s + 1] == ':' {
                    2
                } else if s < limit && chars[s] == '\'' && closing != Some('\'') {
                    1
                } else {
                    break;
                };
                if !(s + separator_len < limit && is_ident_start(chars[s + separator_len])) {
                    break;
                }
                s += separator_len + 1;
                while s < limit && is_ident_continue(chars[s]) {
                    s += 1;
                }
            }
            word = true;
        } else if braces && s == i + 2 && chars[s].is_ascii_digit() {
            s += 1;
            word = true;
        }
    }
    if braces && word && s < limit && chars[s] == '}' {
        return Some(s + 1);
    }
    if !braces && word {
        return Some(s);
    }

    // Single-character special variables (`$1`, `$?`, `$^W`, `@+`, ...).
    if i + 1 >= limit {
        return None;
    }
    let next = chars[i + 1];
    if closing == Some(next) {
        return None;
    }
    if sigil == '$' {
        if next.is_ascii_digit() {
            let mut end = i + 2;
            while end < limit && chars[end].is_ascii_digit() {
                end += 1;
            }
            return Some(end);
        }
        if is_perl_interpolated_special_scalar(next) {
            return Some(i + 2);
        }
        if !is_pattern && matches!(next, '(' | ')' | '|') {
            return Some(i + 2);
        }
        if next == '^'
            && i + 2 < limit
            && matches!(
                chars[i + 2],
                'A' | 'C'
                    | 'D'
                    | 'E'
                    | 'F'
                    | 'H'
                    | 'I'
                    | 'L'
                    | 'M'
                    | 'N'
                    | 'O'
                    | 'P'
                    | 'R'
                    | 'S'
                    | 'T'
                    | 'V'
                    | 'W'
                    | 'X'
            )
        {
            return Some(i + 3);
        }
    } else if !is_pattern && matches!(next, '+' | '-') {
        return Some(i + 2);
    }
    None
}

/// Styling for one part of a Perl quote-like literal.
#[derive(Clone, Copy)]
struct PerlScanStyle {
    literal_kind: TokenKind,
    var_kind: Option<TokenKind>,
    is_pattern: bool,
}

/// Delimiter scan parameters for a Perl quote-like literal part.
#[derive(Clone, Copy)]
struct PerlDelimitedScan {
    open_nest: Option<char>,
    close: char,
    depth: usize,
    style: PerlScanStyle,
}

/// Emit tokens for a delimited Perl quote-like region. Starts at
/// `content_start` with the given nesting `depth`, splits out interpolated
/// variables using `style` when enabled, and returns `(end, closed, depth)`.
fn emit_perl_delimited_region(
    chars: &[char],
    literal_start: usize,
    content_start: usize,
    limit: usize,
    scan: PerlDelimitedScan,
    tokens: &mut Vec<Token>,
) -> (usize, bool, usize) {
    let limit = limit.min(chars.len());
    let mut literal_start = literal_start;
    let mut j = content_start.min(limit);
    let mut depth = scan.depth.max(1);
    while j < limit {
        let c = chars[j];
        if c == '\\' {
            j = (j + 2).min(limit);
            continue;
        }
        if c == scan.close {
            depth = depth.saturating_sub(1);
            j += 1;
            if depth == 0 {
                if j > literal_start {
                    tokens.push(Token::new(literal_start, j, scan.style.literal_kind));
                }
                return (j, true, 0);
            }
            continue;
        }
        if scan.open_nest == Some(c) {
            depth = depth.saturating_add(1);
            j += 1;
            continue;
        }
        if let Some(var_kind) = scan.style.var_kind
            && (c == '$' || c == '@')
            && let Some(end) = scan_perl_interpolated_variable(
                chars,
                j,
                limit,
                scan.style.is_pattern,
                if depth == 1 { Some(scan.close) } else { None },
            )
        {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, scan.style.literal_kind));
            }
            tokens.push(Token::new(j, end, var_kind));
            j = end;
            literal_start = j;
            continue;
        }
        j += 1;
    }
    if limit > literal_start {
        tokens.push(Token::new(literal_start, limit, scan.style.literal_kind));
    }
    (limit, false, depth)
}

/// What follows the first part of a bracketed two-part Perl literal after
/// skipping whitespace/comments before its second delimiter.
enum PerlBetweenParts {
    /// Index of the second part's opening delimiter.
    Delimiter(usize),
    /// A `#` comment starts at this index and runs to the end of the line.
    Comment(usize),
    /// Only whitespace remains on this line.
    EndOfLine,
}

/// Skip whitespace between the first and second parts of a Perl two-part
/// literal and detect a `#` comment. Perl allows whitespace, newlines, and
/// comments between the bracketed parts (`s{foo} # note` on one line followed
/// by `{bar}`), but a `#` without preceding whitespace is the second delimiter
/// (`s{foo}#bar#`).
fn skip_perl_between_parts(chars: &[char], start: usize) -> PerlBetweenParts {
    let n = chars.len();
    let mut k = start.min(n);
    while k < n && chars[k].is_whitespace() {
        k += 1;
    }
    if k >= n {
        return PerlBetweenParts::EndOfLine;
    }
    if chars[k] == '#' && (k == 0 || chars[k - 1].is_whitespace()) {
        return PerlBetweenParts::Comment(k);
    }
    PerlBetweenParts::Delimiter(k)
}

/// Emit tokens for an active Perl quote-like literal, advancing through the
/// first and (for `s`/`tr`/`y`) second part on `chars`. `literal_start` is the
/// start of the token span on this line and `content_start` is where scanning
/// of the current part begins. Returns `(end, finished)`; `finished` is true
/// when the final closing delimiter was reached.
fn emit_perl_quote_like(
    chars: &[char],
    mut literal_start: usize,
    mut content_start: usize,
    state: &mut PerlQuoteState,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    loop {
        if state.phase == PerlQuotePhase::AwaitingSecondDelimiter {
            let k = match skip_perl_between_parts(chars, content_start) {
                PerlBetweenParts::EndOfLine => return (n, false),
                PerlBetweenParts::Comment(start) => {
                    tokens.push(Token::new(start, n, TokenKind::CommentLine));
                    return (n, false);
                }
                PerlBetweenParts::Delimiter(k) => k,
            };
            let second_open = chars[k];
            let (open_nest, close) = perl_delimiter_pair(second_open);
            state.open = second_open;
            state.open_nest = open_nest;
            state.close = close;
            state.depth = 1;
            state.part = PerlQuotePart::Second;
            state.phase = PerlQuotePhase::Body;
            let (var_kind, is_pattern) = perl_quote_second_part_style(state.operator, second_open);
            state.var_kind = var_kind;
            state.is_pattern = is_pattern;
            literal_start = k;
            content_start = k + 1;
        }
        let style = PerlScanStyle {
            literal_kind: state.literal_kind,
            var_kind: state.var_kind,
            is_pattern: state.is_pattern,
        };
        let scan = PerlDelimitedScan {
            open_nest: state.open_nest,
            close: state.close,
            depth: state.depth,
            style,
        };
        let (end, closed, depth) =
            emit_perl_delimited_region(chars, literal_start, content_start, n, scan, tokens);
        if !closed {
            state.depth = depth;
            return (n, false);
        }
        let two_part = state.operator != PerlQuoteOperator::Single;
        if !two_part || state.part == PerlQuotePart::Second {
            return (end, true);
        }

        // The first part closed. For bracketed delimiters (`s{...}`) the
        // second delimiter is the next non-whitespace character, skipping
        // comments and line breaks; for other delimiters it is the same
        // delimiter with no intervening character.
        if state.open_nest.is_some() {
            let k = match skip_perl_between_parts(chars, end) {
                PerlBetweenParts::EndOfLine => {
                    state.phase = PerlQuotePhase::AwaitingSecondDelimiter;
                    return (n, false);
                }
                PerlBetweenParts::Comment(start) => {
                    tokens.push(Token::new(start, n, TokenKind::CommentLine));
                    state.phase = PerlQuotePhase::AwaitingSecondDelimiter;
                    return (n, false);
                }
                PerlBetweenParts::Delimiter(k) => k,
            };
            let second_open = chars[k];
            let (open_nest, close) = perl_delimiter_pair(second_open);
            state.open = second_open;
            state.open_nest = open_nest;
            state.close = close;
            state.depth = 1;
            state.part = PerlQuotePart::Second;
            let (var_kind, is_pattern) = perl_quote_second_part_style(state.operator, second_open);
            state.var_kind = var_kind;
            state.is_pattern = is_pattern;
            literal_start = end;
            content_start = k + 1;
            continue;
        }
        let second_open = state.open;
        state.depth = 1;
        state.part = PerlQuotePart::Second;
        let (var_kind, is_pattern) = perl_quote_second_part_style(state.operator, second_open);
        state.var_kind = var_kind;
        state.is_pattern = is_pattern;
        literal_start = end;
        content_start = end;
    }
}

/// Interpolation style for the second part of a two-part Perl literal.
fn perl_quote_second_part_style(
    operator: PerlQuoteOperator,
    delimiter: char,
) -> (Option<TokenKind>, bool) {
    match operator {
        PerlQuoteOperator::Substitution if delimiter != '\'' => {
            (Some(TokenKind::PerlVarInRegexSubstitution), false)
        }
        _ => (None, false),
    }
}

/// Delimiter pair for a Perl quote-like literal: `(open_for_nesting, close)`.
fn perl_delimiter_pair(open: char) -> (Option<char>, char) {
    match open {
        '(' => (Some('('), ')'),
        '[' => (Some('['), ']'),
        '{' => (Some('{'), '}'),
        '<' => (Some('<'), '>'),
        c => (None, c),
    }
}

/// Token styling for a Perl interpolated region.
#[derive(Clone, Copy)]
struct PerlInterpolation {
    var_kind: TokenKind,
    literal_kind: TokenKind,
    is_pattern: bool,
}

/// Emit literal and interpolated-variable tokens for a Perl string-like
/// region. `literal_start` includes any opening delimiter/prefix, while
/// `content_start` is where scanning begins. When `delimiter` is `None`
/// (heredoc bodies), the region runs to `limit`. Returns `(end, closed)`.
fn emit_perl_interpolated_region(
    chars: &[char],
    literal_start: usize,
    content_start: usize,
    limit: usize,
    delimiter: Option<(Option<char>, char)>,
    style: PerlInterpolation,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let limit = limit.min(chars.len());
    let mut literal_start = literal_start;
    let mut j = content_start.min(limit);
    let mut depth = 1usize;
    while j < limit {
        let c = chars[j];
        if c == '\\' {
            j = (j + 2).min(limit);
            continue;
        }
        if let Some((open_nest, close)) = delimiter {
            if c == close {
                depth = depth.saturating_sub(1);
                j += 1;
                if depth == 0 {
                    if j > literal_start {
                        tokens.push(Token::new(literal_start, j, style.literal_kind));
                    }
                    return (j, true);
                }
                continue;
            }
            if open_nest == Some(c) {
                depth = depth.saturating_add(1);
                j += 1;
                continue;
            }
        }
        let closing = delimiter.map(|(_, close)| close).filter(|_| depth == 1);
        if (c == '$' || c == '@')
            && let Some(end) =
                scan_perl_interpolated_variable(chars, j, limit, style.is_pattern, closing)
        {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, style.literal_kind));
            }
            tokens.push(Token::new(j, end, style.var_kind));
            j = end;
            literal_start = j;
            continue;
        }
        j += 1;
    }
    if limit > literal_start {
        tokens.push(Token::new(literal_start, limit, style.literal_kind));
    }
    (limit, false)
}

/// Emit tokens for a Perl `/regex/flags` literal, refining a single
/// `literal_kind` span into interpolated variable tokens where needed.
fn emit_perl_regex_tokens(
    chars: &[char],
    start: usize,
    end: usize,
    var_kind: TokenKind,
    literal_kind: TokenKind,
    tokens: &mut Vec<Token>,
) {
    let limit = end.min(chars.len());
    let mut literal_start = start;
    let mut j = start + 1;
    let mut in_class = false;
    while j < limit {
        let c = chars[j];
        if c == '\\' {
            j = (j + 2).min(limit);
            continue;
        }
        if c == '[' {
            in_class = true;
            j += 1;
            continue;
        }
        if c == ']' {
            in_class = false;
            j += 1;
            continue;
        }
        if c == '/' && !in_class {
            break;
        }
        if (c == '$' || c == '@')
            && let Some(vend) = scan_perl_interpolated_variable(chars, j, limit, true, Some('/'))
        {
            if j > literal_start {
                tokens.push(Token::new(literal_start, j, literal_kind));
            }
            tokens.push(Token::new(j, vend, var_kind));
            j = vend;
            literal_start = j;
            continue;
        }
        j += 1;
    }
    if limit > literal_start {
        tokens.push(Token::new(literal_start, limit, literal_kind));
    }
}

/// Merge adjacent tokens with the same kind and embedding starting at
/// `from`. Used after emitting the two halves of a Perl `s///` literal so a
/// variable-free substitution stays a single token.
fn merge_adjacent_same_tokens(tokens: &mut Vec<Token>, from: usize) {
    let start = from.min(tokens.len());
    let mut merged: Vec<Token> = Vec::new();
    for token in tokens.drain(start..) {
        match merged.last_mut() {
            Some(last)
                if last.kind == token.kind
                    && last.end == token.start
                    && last.embedded == token.embedded =>
            {
                last.end = token.end;
            }
            _ => merged.push(token),
        }
    }
    tokens.extend(merged);
}

/// Whether `chars` begins with `word` followed by end-of-line or whitespace.
fn starts_with_word(chars: &[char], at: usize, word: &str) -> bool {
    if !starts_with(chars, at, word) {
        return false;
    }
    match chars.get(at + word.chars().count()) {
        None => true,
        Some(c) => c.is_whitespace(),
    }
}

/// Whether `chars` is the line `marker` followed only by whitespace.
fn is_marker_line(chars: &[char], marker: &str) -> bool {
    starts_with(chars, 0, marker)
        && chars[marker.chars().count()..]
            .iter()
            .all(|c| c.is_whitespace())
}

/// Whether the line opens a Perl POD block (`=` + letter at column 0).
fn is_pod_start(chars: &[char]) -> bool {
    chars.first() == Some(&'=') && chars.get(1).is_some_and(|c| c.is_ascii_alphabetic())
}

/// Scan a nested block comment body from `start` with `depth` open levels.
/// Returns `(end_after_close, remaining_depth)`; `end_after_close` is `None`
/// when the comment is still open at the end of the line.
fn scan_nested_comment(
    chars: &[char],
    start: usize,
    open: &str,
    close: &str,
    mut depth: u8,
) -> (Option<usize>, u8) {
    let n = chars.len();
    let mut k = start;
    while k < n {
        if starts_with(chars, k, open) {
            depth = depth.saturating_add(1);
            k += open.chars().count();
        } else if starts_with(chars, k, close) {
            depth -= 1;
            k += close.chars().count();
            if depth == 0 {
                return (Some(k), 0);
            }
        } else {
            k += 1;
        }
    }
    (None, depth)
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

const JSON_URI_SCHEMES: &[&str] = &[
    "https://", "http://", "ssh://", "git://", "svn://", "ftp://", "mailto:",
];

fn json_string_close(chars: &[char], open: usize, quote: char) -> Option<usize> {
    let n = chars.len();
    let mut j = open + 1;
    while j < n {
        if chars[j] == '\\' {
            j += 2;
        } else if chars[j] == quote {
            return Some(j);
        } else {
            j += 1;
        }
    }
    None
}

/// Whether the opening quote at `open` starts a property name: its closing
/// quote is followed (after up to 50 spaces and no newline) by `:`.
fn json_is_property_name(chars: &[char], open: usize, quote: char) -> bool {
    let mut escaped = false;
    for offset in 1..=100 {
        let Some(&ch) = chars.get(open + offset) else {
            return false;
        };
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            let mut spaces = 0usize;
            let mut k = open + offset + 1;
            while spaces < 50 {
                let Some(&next) = chars.get(k) else {
                    return false;
                };
                if next == ':' {
                    return true;
                }
                if next == '\r' || next == '\n' || !next.is_whitespace() {
                    return false;
                }
                spaces += 1;
                k += 1;
            }
            return false;
        }
    }
    false
}

fn is_json_word_start(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '$' | '_')
}

fn is_json_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '$' | '_')
}

fn is_json_compact_iri_char(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '$' | '_' | '-')
}

fn is_json_ld_keyword_char(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, ':' | '@')
}

fn is_json_uri_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '-' | '.'
                | '_'
                | '~'
                | ':'
                | '/'
                | '?'
                | '#'
                | '['
                | ']'
                | '@'
                | '!'
                | '$'
                | '&'
                | '\''
                | '('
                | ')'
                | '*'
                | '+'
                | ','
                | '='
        )
}

fn json_uri_starts_at(chars: &[char], i: usize) -> bool {
    JSON_URI_SCHEMES
        .iter()
        .any(|scheme| starts_with(chars, i, scheme))
}

/// Length of a valid RFC 8259 escape sequence starting at `slash` (including
/// the backslash), or `None` when it is invalid or incomplete.
fn json_escape_len(chars: &[char], slash: usize, close: usize, quote: char) -> Option<usize> {
    let next = *chars.get(slash + 1)?;
    if next == quote || matches!(next, '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') {
        return Some(2);
    }
    if next == 'u' {
        if slash + 6 > close {
            return None;
        }
        let digits = chars.get(slash + 2..slash + 6)?;
        digits.iter().all(|c| c.is_ascii_hexdigit()).then_some(6)
    } else {
        None
    }
}

/// Whether the content of a closed JSON string is a JSON-LD compact IRI
/// (exactly one colon and only prefix/suffix characters from upstream's
/// `setCompactIRI`).
fn json_is_compact_iri(
    chars: &[char],
    start: usize,
    close: usize,
    quote: char,
    keywords2: &HashSet<String>,
) -> bool {
    let mut colon_count = 0usize;
    let mut invalid = false;
    let mut j = start;
    while j < close {
        let c = chars[j];
        if c == '\\' {
            match json_escape_len(chars, j, close, quote) {
                Some(len) => {
                    j += len;
                    continue;
                }
                None => return false,
            }
        }
        if json_uri_starts_at(chars, j) {
            return false;
        }
        if c == '@' {
            let mut end = j;
            let mut word = String::new();
            while end < close && end - j < 50 && is_json_ld_keyword_char(chars[end]) {
                word.push(chars[end]);
                end += 1;
            }
            if keywords2.contains(word.as_str()) {
                end = j;
                while end < close && is_json_ld_keyword_char(chars[end]) {
                    end += 1;
                }
                if end >= close {
                    return false;
                }
                j = end + 1;
                continue;
            }
            j += 1;
            continue;
        }
        if c == ':' {
            colon_count += 1;
        } else if !is_json_compact_iri_char(c) {
            invalid = true;
        }
        j += 1;
    }
    !invalid && colon_count == 1
}

fn json_number_end(chars: &[char], i: usize) -> Option<usize> {
    if !json_number_start_allowed(chars, i) {
        return None;
    }
    let c = *chars.get(i)?;
    let first_digit = if c == '-' || c == '+' {
        if !chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        i + 1
    } else if c.is_ascii_digit() {
        i
    } else {
        return None;
    };
    let n = chars.len();
    let mut j = first_digit;
    while j < n && chars[j].is_ascii_digit() {
        j += 1;
    }
    loop {
        if j < n && chars[j] == '.' && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit()) {
            j += 1;
            while j < n && chars[j].is_ascii_digit() {
                j += 1;
            }
            continue;
        }
        if j < n && matches!(chars[j], 'e' | 'E') {
            let mut k = j + 1;
            if k < n && matches!(chars[k], '+' | '-') {
                k += 1;
            }
            if k < n && chars[k].is_ascii_digit() {
                j = k;
                while j < n && chars[j].is_ascii_digit() {
                    j += 1;
                }
                continue;
            }
        }
        break;
    }
    Some(j)
}

fn json_number_start_allowed(chars: &[char], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = chars[i - 1];
    prev.is_whitespace() || matches!(prev, '{' | '}' | '[' | ']' | ':' | ',')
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

fn is_toml_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn is_toml_unquoted_key_char(ch: char) -> bool {
    is_toml_ident_char(ch) || ch == '-'
}

fn is_toml_operator(ch: char) -> bool {
    matches!(ch, '[' | ']' | '{' | '}' | ',' | '=' | '.' | '+' | '-')
}

fn is_toml_number_continue(prev: Option<char>, ch: char, next: Option<char>) -> bool {
    ((ch == '+' || ch == '-') && matches!(prev, Some('e' | 'E')))
        || (ch == '.' && next != Some('.'))
}

fn is_toml_datetime_continue(ch: char, next: Option<char>) -> bool {
    ((matches!(ch, '+' | '-' | ':' | '.')) && next.is_some_and(|n| n.is_ascii_digit()))
        || (ch == ' ' && next.is_some_and(|n| matches!(n, '+' | '-') || n.is_ascii_digit()))
}

/// Whether the next non-whitespace character after `after` makes the
/// preceding token a key inside an array or inline table.
fn toml_key_follows(chars: &[char], after: usize) -> bool {
    let mut j = after;
    while j < chars.len() && matches!(chars[j], ' ' | '\t') {
        j += 1;
    }
    matches!(chars.get(j), Some('=' | '.' | '-'))
}

/// Find the closing quote of a single-line TOML string starting at `start`.
fn toml_ends_with_continuation(chars: &[char]) -> bool {
    let trailing = chars.iter().rev().take_while(|&&ch| ch == '\\').count();
    trailing % 2 == 1
}

fn find_toml_single_line_close(chars: &[char], start: usize, quote: char) -> Option<usize> {
    let n = chars.len();
    let mut j = start + 1;
    while j < n {
        let ch = chars[j];
        if quote == '"' && ch == '\\' {
            j += if j + 1 < n { 2 } else { 1 };
            continue;
        }
        if ch == quote {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// Length in characters of a valid TOML escape sequence beginning with `\`
/// at `i`, or `None` when the escape is invalid or has too few hex digits.
fn toml_escape_len(chars: &[char], i: usize) -> Option<usize> {
    let next = *chars.get(i + 1)?;
    match next {
        'b' | 't' | 'n' | 'f' | 'r' | '"' | '\\' => Some(2),
        'x' if toml_hex_digits(chars, i + 2, 2) => Some(4),
        'u' if toml_hex_digits(chars, i + 2, 4) => Some(6),
        'U' if toml_hex_digits(chars, i + 2, 8) => Some(10),
        _ => None,
    }
}

fn toml_hex_digits(chars: &[char], start: usize, count: usize) -> bool {
    chars
        .get(start..start.saturating_add(count))
        .is_some_and(|slice| slice.len() == count && slice.iter().all(|c| c.is_ascii_hexdigit()))
}

/// Characters to consume for an invalid escape at `i` (never past the closing
/// quote, which is handled by the caller's string bounds).
fn toml_escape_error_len(chars: &[char], i: usize) -> usize {
    let n = chars.len();
    if i + 1 >= n {
        return 1;
    }
    let digits = match chars[i + 1] {
        'x' => 2,
        'u' => 4,
        'U' => 8,
        _ => return 2.min(n - i),
    };
    let mut len = 2;
    while len - 2 < digits && i + len < n && chars[i + len].is_ascii_hexdigit() {
        len += 1;
    }
    len.min(n - i)
}

fn emit_toml_string_tokens(
    chars: &[char],
    start: usize,
    end: usize,
    kind: TokenKind,
    tokens: &mut Vec<Token>,
) {
    let mut segment_start = start;
    let mut j = start + 1;
    while j + 1 < end {
        if chars[j] == '\\' {
            let (len, token_kind) = match toml_escape_len(chars, j) {
                Some(len) => (len, TokenKind::EscapeChar),
                None => (toml_escape_error_len(chars, j), TokenKind::Error),
            };
            let len = len.max(1).min(end - j);
            if j > segment_start {
                tokens.push(Token::new(segment_start, j, kind));
            }
            tokens.push(Token::new(j, j + len, token_kind));
            j += len;
            segment_start = j;
        } else {
            j += 1;
        }
    }
    if end > segment_start {
        tokens.push(Token::new(segment_start, end, kind));
    }
}

/// Scan a triple-quoted string from `content_start` (the token itself starts
/// at `token_start`, including the opening quotes). Returns the next index
/// and whether the closing delimiter was found.
fn scan_toml_triple_string(
    chars: &[char],
    token_start: usize,
    content_start: usize,
    quote: char,
    kind: TokenKind,
    tokens: &mut Vec<Token>,
) -> (usize, bool) {
    let n = chars.len();
    let mut i = content_start;
    let mut segment_start = token_start;
    while i < n {
        let ch = chars[i];
        if quote == '"' && ch == '\\' {
            if i + 1 < n {
                let (len, token_kind) = match toml_escape_len(chars, i) {
                    Some(len) => (len, TokenKind::EscapeChar),
                    None => (toml_escape_error_len(chars, i), TokenKind::Error),
                };
                if i > segment_start {
                    tokens.push(Token::new(segment_start, i, kind));
                }
                let escape_end = (i + len.max(1)).min(n);
                tokens.push(Token::new(i, escape_end, token_kind));
                i = escape_end;
                segment_start = i;
                continue;
            }
            i += 1;
            continue;
        }
        if ch == quote {
            let mut run_end = i;
            while run_end < n && chars[run_end] == quote {
                run_end += 1;
            }
            if run_end - i >= 3 {
                i = run_end;
                if i > segment_start {
                    tokens.push(Token::new(segment_start, i, kind));
                }
                return (i, true);
            }
            i = run_end;
            continue;
        }
        i += 1;
    }
    if i > segment_start {
        tokens.push(Token::new(segment_start, i, kind));
    }
    (i, false)
}

/// Scan a top-level line-start dotted/quoted key at `start`, emitting `Key`
/// tokens and `Operator` dots, and return the next index.
fn scan_toml_dotted_key(chars: &[char], start: usize, tokens: &mut Vec<Token>) -> usize {
    let n = chars.len();
    let mut i = start;
    loop {
        if i >= n {
            return i;
        }
        if chars[i] == '"' || chars[i] == '\'' {
            let quote = chars[i];
            match find_toml_single_line_close(chars, i, quote) {
                Some(close) => {
                    tokens.push(Token::new(i, close + 1, TokenKind::Key));
                    i = close + 1;
                }
                None => {
                    tokens.push(Token::new(i, n, TokenKind::Key));
                    return n;
                }
            }
        } else if is_toml_unquoted_key_char(chars[i]) {
            let component_start = i;
            while i < n && is_toml_unquoted_key_char(chars[i]) {
                i += 1;
            }
            tokens.push(Token::new(component_start, i, TokenKind::Key));
        } else {
            return i;
        }
        let mut dot = i;
        while dot < n && matches!(chars[dot], ' ' | '\t') {
            dot += 1;
        }
        if dot < n && chars[dot] == '.' {
            tokens.push(Token::new(dot, dot + 1, TokenKind::Operator));
            i = dot + 1;
            while i < n && matches!(chars[i], ' ' | '\t') {
                i += 1;
            }
            if i < n && (chars[i] == '"' || chars[i] == '\'' || is_toml_unquoted_key_char(chars[i]))
            {
                continue;
            }
            return i;
        }
        return i;
    }
}

/// Scan a `[table]` / `[[array.of.tables]]` header starting at `[`.
fn scan_toml_table_header(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let array = chars.get(start + 1) == Some(&'[');
    let mut i = start + if array { 2 } else { 1 };
    let mut quote: Option<char> = None;
    while i < n {
        let ch = chars[i];
        if let Some(q) = quote {
            if q == '"' && ch == '\\' {
                i += if i + 1 < n { 2 } else { 1 };
                continue;
            }
            if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            i += 1;
            continue;
        }
        if ch == ']' {
            i += 1;
            if array && chars.get(i) == Some(&']') {
                i += 1;
            }
            return i;
        }
        i += 1;
    }
    n
}

/// Scan a TOML number or date/time literal starting at a digit.
fn scan_toml_number_or_datetime(chars: &[char], start: usize) -> (usize, TokenKind) {
    let n = chars.len();
    let mut i = start + 1;
    while i < n {
        let prev = Some(chars[i - 1]);
        let ch = chars[i];
        let next = chars.get(i + 1).copied();
        if is_toml_ident_char(ch) || is_toml_number_continue(prev, ch, next) {
            i += 1;
        } else {
            break;
        }
    }
    if i < n && is_toml_datetime_continue(chars[i], chars.get(i + 1).copied()) {
        while i < n {
            let ch = chars[i];
            let next = chars.get(i + 1).copied();
            if is_toml_ident_char(ch) || is_toml_datetime_continue(ch, next) {
                i += 1;
            } else {
                break;
            }
        }
        return (i, TokenKind::Datetime);
    }
    (i, TokenKind::Number)
}

/// Number of leading spaces before the first non-space character in
/// `chars[..end]`.
fn yaml_space_count(chars: &[char], end: usize) -> usize {
    chars[..end].iter().take_while(|&&ch| ch == ' ').count()
}

/// Scan a YAML quoted string starting at `start` (which holds the opening
/// quote). Returns `(end, closed)`.
fn scan_yaml_quoted(chars: &[char], start: usize, quote: char, end: usize) -> (usize, bool) {
    scan_yaml_quote_body(chars, start + 1, quote, end)
}

/// Scan the body of a YAML quoted string (no opening quote at `start`).
/// Double-quoted strings use backslash escapes; single-quoted strings escape a
/// quote by doubling it (`''`).
fn scan_yaml_quote_body(chars: &[char], start: usize, quote: char, end: usize) -> (usize, bool) {
    let mut j = start;
    if quote == '"' {
        while j < end {
            if chars[j] == '\\' {
                j += 2;
                continue;
            }
            if chars[j] == '"' {
                return (j + 1, true);
            }
            j += 1;
        }
        (end, false)
    } else {
        while j < end {
            if chars[j] == '\'' {
                if j + 1 < end && chars[j + 1] == '\'' {
                    j += 2;
                    continue;
                }
                return (j + 1, true);
            }
            j += 1;
        }
        (end, false)
    }
}

/// Find a block-mapping `:` separator at top level in `chars[start..end]`,
/// ignoring quotes, flow collections, and comments.
fn find_yaml_key_colon(chars: &[char], start: usize, end: usize) -> Option<usize> {
    let mut i = start;
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    while i < end {
        let ch = chars[i];
        if let Some(q) = quote {
            if q == '"' {
                if ch == '\\' {
                    i += 2;
                    continue;
                }
                if ch == '"' {
                    quote = None;
                }
            } else if ch == '\'' {
                if i + 1 < end && chars[i + 1] == '\'' {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += 1;
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '[' | '{' => depth += 1,
            ']' | '}' => depth = depth.saturating_sub(1),
            '#' if i == start || chars[i - 1].is_whitespace() => return None,
            ':' if depth == 0 && yaml_colon_ends_token(chars, i, end) => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether the `:` at `at` terminates a mapping key / plain scalar token
/// (followed by whitespace, line end, or a flow indicator).
fn yaml_colon_ends_token(chars: &[char], at: usize, end: usize) -> bool {
    at + 1 >= end
        || chars[at + 1].is_whitespace()
        || matches!(chars[at + 1], '[' | ']' | '{' | '}' | ',')
}

fn is_yaml_anchor_delim(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, ',' | '[' | ']' | '{' | '}')
}

/// Scan a YAML tag (`!!str`, `!custom`, `!<verbatim>`) starting at `start`.
fn scan_yaml_tag(chars: &[char], start: usize, end: usize) -> usize {
    let mut j = start + 1;
    if j < end && chars[j] == '<' {
        j += 1;
        while j < end && chars[j] != '>' {
            j += 1;
        }
        if j < end {
            j += 1;
        }
        return j;
    }
    while j < end && !is_yaml_anchor_delim(chars[j]) {
        j += 1;
    }
    j
}

/// Emit tokens for a block mapping key `chars[start..colon]`: leading tags
/// and anchors/aliases become `REFERENCE`, a flow collection key is parsed
/// as flow syntax, and the key itself is `IDENTIFIER`.
fn emit_yaml_block_key(
    keywords: &HashSet<String>,
    chars: &[char],
    start: usize,
    colon: usize,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) {
    let mut key_end = colon;
    while key_end > start && chars[key_end - 1].is_whitespace() {
        key_end -= 1;
    }
    let mut i = start;
    while i < key_end {
        while i < key_end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i >= key_end {
            break;
        }
        match chars[i] {
            '!' => {
                let j = scan_yaml_tag(chars, i, key_end);
                tokens.push(Token::new(i, j, TokenKind::Reference));
                i = j;
            }
            '&' | '*' if i + 1 < key_end && !is_yaml_anchor_delim(chars[i + 1]) => {
                let mut j = i + 1;
                while j < key_end && !is_yaml_anchor_delim(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::new(i, j, TokenKind::Reference));
                i = j;
            }
            '[' | '{' => {
                let stack_len = state.yaml_flow_stack.len();
                state
                    .yaml_flow_stack
                    .push(YamlFlowContext::Mapping { expect_key: true });
                scan_yaml_inline(
                    keywords, chars, i, key_end, start, true, false, state, tokens,
                );
                state.yaml_flow_stack.truncate(stack_len);
                i = key_end;
            }
            _ => {
                tokens.push(Token::new(i, key_end, TokenKind::Identifier));
                i = key_end;
            }
        }
    }
}

/// Tokenize the key part of a standalone explicit key line (`? key`) or an
/// indented key body line, including block sequence/mapping and block scalar
/// nodes.
fn scan_yaml_explicit_key(
    keywords: &HashSet<String>,
    chars: &[char],
    start: usize,
    end: usize,
    line_indent: usize,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) {
    let mut i = start;
    while i < end && matches!(chars[i], ' ' | '\t') {
        i += 1;
    }
    loop {
        if i < end && chars[i] == '-' && (i + 1 >= end || chars[i + 1].is_whitespace()) {
            tokens.push(Token::new(i, i + 1, TokenKind::Operator));
            i += 1;
            while i < end && matches!(chars[i], ' ' | '\t') {
                i += 1;
            }
        } else {
            break;
        }
    }
    while i < end && matches!(chars[i], '!' | '&' | '*') {
        let j = if chars[i] == '!' {
            scan_yaml_tag(chars, i, end)
        } else {
            let mut j = i + 1;
            while j < end && !is_yaml_anchor_delim(chars[j]) {
                j += 1;
            }
            j
        };
        if j == i + 1 && matches!(chars[i], '&' | '*') {
            break;
        }
        tokens.push(Token::new(i, j, TokenKind::Reference));
        i = j;
        while i < end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
    }
    if i >= end {
        return;
    }
    if chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
        tokens.push(Token::new(i, end, TokenKind::Comment));
        return;
    }
    let c = chars[i];
    if c == '|' || c == '>' {
        emit_yaml_block_scalar_header(chars, i, end, line_indent, state, tokens);
        return;
    }
    if c == '[' {
        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
        state.yaml_flow_stack.push(YamlFlowContext::KeySequence);
        scan_yaml_inline(keywords, chars, i + 1, end, i, false, false, state, tokens);
        return;
    }
    if c == '{' {
        tokens.push(Token::new(i, i + 1, TokenKind::Operator));
        state
            .yaml_flow_stack
            .push(YamlFlowContext::Mapping { expect_key: true });
        scan_yaml_inline(keywords, chars, i + 1, end, i, false, false, state, tokens);
        return;
    }
    if c == '"' || c == '\'' {
        let (j, closed) = scan_yaml_quoted(chars, i, c, end);
        tokens.push(Token::new(i, j, TokenKind::Identifier));
        if !closed {
            state.in_string = Some(c);
            return;
        }
        let mut k = j;
        while k < end && matches!(chars[k], ' ' | '\t') {
            k += 1;
        }
        if k < end && chars[k] == '#' {
            tokens.push(Token::new(k, end, TokenKind::Comment));
        } else if k < end {
            scan_yaml_inline(
                keywords,
                chars,
                k,
                end,
                line_indent,
                false,
                false,
                state,
                tokens,
            );
        }
        return;
    }
    if let Some(colon) = find_yaml_key_colon(chars, i, end) {
        emit_yaml_block_key(keywords, chars, i, colon, state, tokens);
        tokens.push(Token::new(colon, colon + 1, TokenKind::Operator));
        scan_yaml_inline(
            keywords,
            chars,
            colon + 1,
            end,
            line_indent,
            true,
            false,
            state,
            tokens,
        );
        return;
    }
    let mut j = i;
    while j < end {
        if chars[j] == '#' && j > i && chars[j - 1].is_whitespace() {
            break;
        }
        j += 1;
    }
    let mut key_end = j;
    while key_end > i && chars[key_end - 1].is_whitespace() {
        key_end -= 1;
    }
    if key_end > i {
        tokens.push(Token::new(i, key_end, TokenKind::Identifier));
    }
    if j < end {
        tokens.push(Token::new(j, end, TokenKind::Comment));
    }
}

/// Scan a YAML block scalar header (`|` / `>`) at `start`. A valid header has
/// at most one chomping indicator (`+` / `-`) and at most one indentation
/// digit (`1`..=`9`), in either order, followed by whitespace, a comment, or
/// end of line. Returns the header end offset when valid.
fn scan_yaml_block_scalar_header(chars: &[char], start: usize, end: usize) -> Option<usize> {
    let mut j = start + 1;
    let mut chomp = false;
    let mut indent_digit = false;
    while j < end {
        match chars[j] {
            '+' | '-' if !chomp => {
                chomp = true;
                j += 1;
            }
            '1'..='9' if !indent_digit => {
                indent_digit = true;
                j += 1;
            }
            _ => break,
        }
    }
    if j >= end || chars[j].is_whitespace() || chars[j] == '#' {
        Some(j)
    } else {
        None
    }
}

/// Emit a block scalar header (`|` / `>`) and switch to block body mode, or
/// mark the indicator plus trailing text as `ERROR` when malformed.
fn emit_yaml_block_scalar_header(
    chars: &[char],
    start: usize,
    end: usize,
    line_indent: usize,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) {
    if let Some(header_end) = scan_yaml_block_scalar_header(chars, start, end) {
        let mut k = header_end;
        while k < end && matches!(chars[k], ' ' | '\t') {
            k += 1;
        }
        if k >= end || chars[k] == '#' {
            tokens.push(Token::new(start, header_end, TokenKind::Text));
            state.yaml_block_indent = Some(line_indent);
            if k < end {
                tokens.push(Token::new(k, end, TokenKind::Comment));
            }
            return;
        }
    }
    tokens.push(Token::new(start, end, TokenKind::Error));
}

/// Whether a flow collection starting at `start` (which holds `[` or `{`)
/// closes on this line.
fn yaml_flow_collection_closes_on_line(chars: &[char], start: usize, end: usize) -> bool {
    let mut i = start;
    let mut depth = 0usize;
    while i < end {
        let ch = chars[i];
        if ch == '"' || ch == '\'' {
            let (next, closed) = scan_yaml_quoted(chars, i, ch, end);
            if !closed {
                return false;
            }
            i = next;
            continue;
        }
        if ch == '#' && (i == start || chars[i - 1].is_whitespace()) {
            return false;
        }
        match ch {
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return true;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Whether the block node at `start` begins an unclosed flow sequence that can
/// act as a multi-line mapping key (`[a,\n b]: c`).
fn yaml_block_flow_key_candidate(chars: &[char], start: usize, end: usize) -> bool {
    let mut i = start;
    loop {
        while i < end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i >= end {
            return false;
        }
        match chars[i] {
            '!' => i = scan_yaml_tag(chars, i, end),
            '&' | '*' if i + 1 < end && !is_yaml_anchor_delim(chars[i + 1]) => {
                i += 1;
                while i < end && !is_yaml_anchor_delim(chars[i]) {
                    i += 1;
                }
            }
            _ => break,
        }
    }
    chars[i] == '[' && !yaml_flow_collection_closes_on_line(chars, i, end)
}

/// Tokenize a YAML value / scalar region `chars[start..end]`.
#[allow(clippy::too_many_arguments)]
fn scan_yaml_inline(
    keywords: &HashSet<String>,
    chars: &[char],
    start: usize,
    end: usize,
    line_indent: usize,
    mut at_value_start: bool,
    mut key_flow_candidate: bool,
    state: &mut LexState,
    tokens: &mut Vec<Token>,
) {
    let mut i = start;
    while i < end {
        while i < end && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i >= end {
            break;
        }
        let c = chars[i];
        if c == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
            tokens.push(Token::new(i, end, TokenKind::Comment));
            break;
        }
        if at_value_start && matches!(c, '|' | '>') {
            // Trailing junk after the header is an error and must not start a
            // block scalar body on following lines.
            emit_yaml_block_scalar_header(chars, i, end, line_indent, state, tokens);
            break;
        }
        let flow_expects_key = matches!(
            state.yaml_flow_stack.last(),
            Some(YamlFlowContext::Mapping { expect_key: true })
        );
        let in_key_sequence = matches!(
            state.yaml_flow_stack.last(),
            Some(YamlFlowContext::KeySequence)
        );
        let in_flow = !state.yaml_flow_stack.is_empty();
        let key_flow_here = key_flow_candidate;
        if !matches!(c, '!' | '&' | '*') {
            key_flow_candidate = false;
        }
        match c {
            '"' | '\'' => {
                at_value_start = false;
                let (j, closed) = scan_yaml_quoted(chars, i, c, end);
                let mut k = j;
                while k < end && matches!(chars[k], ' ' | '\t') {
                    k += 1;
                }
                let kind = if in_key_sequence || (flow_expects_key && k < end && chars[k] == ':') {
                    TokenKind::Identifier
                } else {
                    TokenKind::String
                };
                tokens.push(Token::new(i, j, kind));
                i = j;
                if !closed {
                    state.in_string = Some(c);
                    break;
                }
                continue;
            }
            '&' | '*' => {
                if i + 1 < end && !is_yaml_anchor_delim(chars[i + 1]) {
                    let mut j = i + 1;
                    while j < end && !is_yaml_anchor_delim(chars[j]) {
                        j += 1;
                    }
                    tokens.push(Token::new(i, j, TokenKind::Reference));
                    i = j;
                    // An anchor/alias may precede a block scalar indicator.
                    continue;
                }
                at_value_start = false;
            }
            '!' => {
                let j = scan_yaml_tag(chars, i, end);
                tokens.push(Token::new(i, j, TokenKind::Reference));
                i = j;
                // A tag may precede a block scalar indicator (`!!str |`).
                continue;
            }
            '?' if flow_expects_key && (i + 1 >= end || chars[i + 1].is_whitespace()) => {
                at_value_start = false;
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            '[' | '{' if in_flow || at_value_start => {
                at_value_start = false;
                let context = if c == '[' {
                    let parent_expects_key = matches!(
                        state.yaml_flow_stack.last(),
                        Some(YamlFlowContext::Mapping { expect_key: true })
                    );
                    if parent_expects_key || in_key_sequence || key_flow_here {
                        YamlFlowContext::KeySequence
                    } else {
                        YamlFlowContext::Sequence
                    }
                } else {
                    YamlFlowContext::Mapping { expect_key: true }
                };
                state.yaml_flow_stack.push(context);
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            ']' | '}' if in_flow => {
                at_value_start = false;
                let closes = matches!(
                    (c, state.yaml_flow_stack.last()),
                    (
                        ']',
                        Some(YamlFlowContext::Sequence | YamlFlowContext::KeySequence)
                    ) | ('}', Some(YamlFlowContext::Mapping { .. }))
                );
                if closes {
                    state.yaml_flow_stack.pop();
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            ',' if in_flow => {
                at_value_start = false;
                if let Some(YamlFlowContext::Mapping { expect_key }) =
                    state.yaml_flow_stack.last_mut()
                {
                    *expect_key = true;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            ':' => {
                at_value_start = false;
                if let Some(YamlFlowContext::Mapping { expect_key }) =
                    state.yaml_flow_stack.last_mut()
                {
                    *expect_key = false;
                }
                if state.yaml_flow_stack.is_empty() {
                    state.yaml_explicit_key = None;
                    // A block-level separator after a closed flow key starts
                    // a value that may itself be a flow collection.
                    at_value_start = true;
                }
                tokens.push(Token::new(i, i + 1, TokenKind::Operator));
                i += 1;
                continue;
            }
            _ => {
                at_value_start = false;
            }
        }
        // Plain scalar: runs to a comment, flow indicator (only inside a
        // flow collection; block plain scalars may contain `[`/`{`/`,`), or
        // `:` separator.
        let token_start = i;
        let mut j = i;
        while j < end {
            let d = chars[j];
            if matches!(d, '\r' | '\n') {
                break;
            }
            if in_flow && matches!(d, '[' | ']' | '{' | '}' | ',') {
                break;
            }
            if d == ':' && yaml_colon_ends_token(chars, j, end) {
                break;
            }
            if d == '#' && j > token_start && chars[j - 1].is_whitespace() {
                break;
            }
            j += 1;
        }
        let mut token_end = j;
        while token_end > token_start && chars[token_end - 1].is_whitespace() {
            token_end -= 1;
        }
        if token_end > token_start {
            let mut k = token_end;
            while k < end && matches!(chars[k], ' ' | '\t') {
                k += 1;
            }
            let kind = if in_key_sequence
                || (flow_expects_key
                    && k < end
                    && chars[k] == ':'
                    && yaml_colon_ends_token(chars, k, end))
            {
                TokenKind::Identifier
            } else {
                let text: String = chars[token_start..token_end].iter().collect();
                classify_yaml_scalar(keywords, &text)
            };
            tokens.push(Token::new(token_start, token_end, kind));
            i = token_end;
        } else {
            i = j.max(i + 1);
        }
    }
}

fn classify_yaml_scalar(keywords: &HashSet<String>, text: &str) -> TokenKind {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return TokenKind::String;
    }
    if is_yaml_keyword(keywords, trimmed) {
        return TokenKind::Keyword;
    }
    if is_yaml_number(trimmed) {
        return TokenKind::Number;
    }
    TokenKind::String
}

fn is_yaml_keyword(keywords: &HashSet<String>, text: &str) -> bool {
    if keywords.contains(text) {
        return true;
    }
    // `langs.model.xml` lists `true false yes no`; YAML also defines `null`
    // (and the YAML 1.1 forms) as core scalar keywords.
    let lower = text.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
    )
}

fn is_yaml_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut i = 0;
    if matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    if i >= bytes.len() {
        return false;
    }
    if i + 1 < bytes.len()
        && bytes[i] == b'0'
        && matches!(bytes[i + 1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B')
    {
        let kind = bytes[i + 1];
        i += 2;
        let mut digits = 0;
        while i < bytes.len() {
            let byte = bytes[i];
            let valid = match kind {
                b'x' | b'X' => byte.is_ascii_hexdigit(),
                b'o' | b'O' => matches!(byte, b'0'..=b'7'),
                _ => matches!(byte, b'0' | b'1'),
            };
            if valid {
                digits += 1;
                i += 1;
            } else if byte == b'_' {
                i += 1;
            } else {
                return false;
            }
        }
        return digits > 0;
    }
    let mut digits = 0;
    let mut saw_dot = false;
    while i < bytes.len() {
        match bytes[i] {
            b'0'..=b'9' => {
                digits += 1;
                i += 1;
            }
            b'_' => {
                i += 1;
            }
            b',' if i > 0
                && i + 1 < bytes.len()
                && bytes[i - 1].is_ascii_digit()
                && bytes[i + 1].is_ascii_digit() =>
            {
                i += 1;
            }
            b'.' if !saw_dot => {
                saw_dot = true;
                i += 1;
            }
            b'e' | b'E' => {
                if digits == 0 {
                    return false;
                }
                i += 1;
                if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
                    i += 1;
                }
                let mut exp_digits = 0;
                while i < bytes.len() {
                    match bytes[i] {
                        b'0'..=b'9' => {
                            exp_digits += 1;
                            i += 1;
                        }
                        b'_' => {
                            i += 1;
                        }
                        _ => return false,
                    }
                }
                return exp_digits > 0;
            }
            _ => return false,
        }
    }
    digits > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lexer(name: &str) -> Lexer {
        Lexer::for_language(Language::from_name(name)).unwrap()
    }

    fn tokens_of(lexer: &Lexer, line: &str) -> Vec<(TokenKind, String)> {
        let (tokens, _) = lexer.tokenize_line(line, LexState::default());
        token_texts(line, &tokens)
    }

    fn token_texts(line: &str, tokens: &[Token]) -> Vec<(TokenKind, String)> {
        tokens
            .iter()
            .map(|t| {
                let text: String = line.chars().skip(t.start).take(t.end - t.start).collect();
                (t.kind, text)
            })
            .collect()
    }

    #[test]
    fn plain_text_has_no_lexer() {
        assert!(Lexer::for_language(Language::plain()).is_none());
    }

    #[test]
    fn text_blocks_and_raw_strings() {
        // Java text block `"""…"""` (state carries across lines).
        let java = lexer("java");
        let (tokens, state) = java.tokenize_line("String s = \"\"\"line1", LexState::default());
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert_eq!(state.in_string, Some('"'));
        assert!(state.in_triple);

        // C++ raw string literal `R"(…)"`.
        let cpp = lexer("cpp");
        let kinds = tokens_of(&cpp, "auto s = R\"(a\\b)\";");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::String && s.starts_with("R\"(")),
            "{kinds:?}"
        );
    }

    #[test]
    fn template_literals() {
        let js = lexer("javascript");
        let kinds = tokens_of(&js, "const s = `hi ${name}!`;");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::TemplateString && s.starts_with('`')),
            "{kinds:?}"
        );
        // Multi-line template literals keep the string state, including a
        // closing backtick at column 0.
        let (_, state) = js.tokenize_line("let t = `line1", LexState::default());
        assert_eq!(state.in_string, Some('`'));
        let (tokens, state) = js.tokenize_line("line2`", state);
        assert_eq!(tokens[0].kind, TokenKind::TemplateString);
        assert_eq!(state.in_string, None);
        let (_, state) = js.tokenize_line("const x = `a", LexState::default());
        assert_eq!(state.in_string, Some('`'));
        let (tokens, state) = js.tokenize_line("`;", state);
        assert_eq!(tokens[0].kind, TokenKind::TemplateString);
        assert_eq!((tokens[0].start, tokens[0].end), (0, 1));
        assert_eq!(state.in_string, None);

        // Shell command substitution uses backticks and the BACKTICKS style.
        let sh = lexer("bash");
        let kinds = tokens_of(&sh, "echo `date`");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Backtick && s == "`date`"),
            "{kinds:?}"
        );
        // Ruby backticks use RUBY BACKTICKS; Perl backticks stay strings and
        // neither is a JS template literal.
        let ruby = lexer("ruby");
        let kinds = tokens_of(&ruby, "x = `echo hi`");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Backtick && s == "`echo hi`"),
            "ruby: {kinds:?}"
        );
        let perl = lexer("perl");
        let kinds = tokens_of(&perl, "x = `echo hi`");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::String && s == "`echo hi`"),
            "perl: {kinds:?}"
        );
    }

    #[test]
    fn html_embeds_javascript_and_css() {
        let lexer = lexer("html");
        let (_, state) = lexer.tokenize_line("<script>", LexState::default());
        assert_eq!(state.embedded, Embedded::Script);
        let (tokens, state) = lexer.tokenize_line("  let x = \"a\"; // c", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::CommentLine),
            "{tokens:?}"
        );
        let (tokens, state) = lexer.tokenize_line("</script>", state);
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::TagEnd),
            "{tokens:?}"
        );

        let (_, state) = lexer.tokenize_line("<style>", LexState::default());
        assert_eq!(state.embedded, Embedded::Style);
        let (tokens, _) = lexer.tokenize_line("body { color: red; } /* c */", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Comment),
            "{tokens:?}"
        );
    }

    #[test]
    fn html_embedded_css_and_script_use_dedicated_tokens() {
        let lexer = lexer("html");
        let (_, state) = lexer.tokenize_line("<style>", LexState::default());
        assert_eq!(state.embedded, Embedded::Style);
        let (tokens, state) = lexer.tokenize_line("nav.top:hover {", state);
        assert!(
            tokens.iter().all(|t| t.embedded == Embedded::Style),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Tag && t.start == 0 && t.end == 3),
            "{tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Class),
            "{tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Pseudo),
            "{tokens:?}"
        );
        assert_eq!(state.css_blocks, vec![true]);
        let (tokens, state) =
            lexer.tokenize_line("color: #ff0000 !important; }</style><p>x</p>", state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Identifier && t.embedded == Embedded::Style),
            "{tokens:?}"
        );
        let important = tokens
            .iter()
            .find(|t| t.kind == TokenKind::Important)
            .expect("important token");
        assert_eq!(important.embedded, Embedded::Style);
        let tag_end = tokens
            .iter()
            .find(|t| t.kind == TokenKind::TagEnd)
            .expect("closing style tag");
        assert_eq!(tag_end.embedded, Embedded::None);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Tag
                && t.start > tag_end.start
                && t.embedded == Embedded::None),
            "{tokens:?}"
        );
        assert_eq!(state.embedded, Embedded::None);
        assert!(state.css_blocks.is_empty());

        // CSS block comments carry across lines inside <style>.
        let (_, state) = lexer.tokenize_line("<style>/* start", LexState::default());
        assert!(state.in_block_comment);
        let (tokens, state) = lexer.tokenize_line("still */ .x { color: blue }", state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Comment && t.embedded == Embedded::Style),
            "{tokens:?}"
        );
        assert!(!state.in_block_comment);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Class && t.embedded == Embedded::Style),
            "{tokens:?}"
        );
        let (tokens, state) = lexer.tokenize_line("</style>", state);
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
            "{tokens:?}"
        );

        // <script> uses the JavaScript tokenizer and style scope.
        let (_, state) = lexer.tokenize_line("<script>", LexState::default());
        assert_eq!(state.embedded, Embedded::Script);
        let (tokens, state) = lexer.tokenize_line("const s = `hi ${name}`; // c", state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Keyword && t.embedded == Embedded::Script),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TemplateString && t.embedded == Embedded::Script),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::CommentLine && t.embedded == Embedded::Script),
            "{tokens:?}"
        );
        let (tokens, state) = lexer.tokenize_line("let r = /a+/gi;</script>", state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Regex && t.embedded == Embedded::Script),
            "{tokens:?}"
        );
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
            "{tokens:?}"
        );
        // Multi-line template strings carry over inside <script>.
        let (_, state) = lexer.tokenize_line("<script>`line1", LexState::default());
        assert_eq!(state.in_string, Some('`'));
        let (tokens, state) = lexer.tokenize_line("line2`</script>", state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TemplateString && t.embedded == Embedded::Script),
            "{tokens:?}"
        );
        assert_eq!(state.in_string, None);
        assert_eq!(state.embedded, Embedded::None);

        // CSS backslash-newline strings continue across lines in <style>.
        let (_, state) = lexer.tokenize_line("<style>a { content: \"x\\", LexState::default());
        assert_eq!(state.in_string, Some('"'));
        let (tokens, state) = lexer.tokenize_line("y\"; }</style>", state);
        assert_eq!(state.in_string, None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Style),
            "{tokens:?}"
        );
        assert_eq!(state.embedded, Embedded::None);

        // A JS block comment carries across lines, and an open string/comment
        // is cleared when the closing tag ends the embedded block.
        let (_, state) = lexer.tokenize_line("<script>/* start", LexState::default());
        assert!(state.in_block_comment);
        let (tokens, state) = lexer.tokenize_line("still */ const x = 1;", state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Comment && t.embedded == Embedded::Script),
            "{tokens:?}"
        );
        assert!(!state.in_block_comment);
        let (_, state) = lexer.tokenize_line("const s = \"open", state);
        assert_eq!(state.in_string, Some('"'));
        let (tokens, state) = lexer.tokenize_line("</script>", state);
        assert_eq!(state.in_string, None);
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
            "{tokens:?}"
        );

        // Same-line style content keeps offsets relative to the line.
        let (tokens, state) =
            lexer.tokenize_line("<style>.a{color:red}</style>", LexState::default());
        let class = tokens
            .iter()
            .find(|t| t.kind == TokenKind::Class)
            .expect("class selector");
        assert_eq!((class.start, class.end), (7, 9));
        assert_eq!(class.embedded, Embedded::Style);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Identifier && t.embedded == Embedded::Style),
            "{tokens:?}"
        );
        assert_eq!(state.embedded, Embedded::None);
    }

    #[test]
    fn html_embeds_php() {
        let html = lexer("html");
        let (tokens, state) = html.tokenize_line("<?php $x = 1; # note", LexState::default());
        assert_eq!(state.embedded, Embedded::Php);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Variable
                && t.embedded == Embedded::Php
                && t.start == 6
                && t.end == 8),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::CommentLine && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::Preprocessor),
            "PHP # comment must not be a preprocessor: {tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
                && t.embedded == Embedded::Php
                && t.start == 0
                && t.end == 5),
            "{tokens:?}"
        );
        let php_tokens: Vec<_> = tokens.iter().filter(|t| t.start >= 5).collect();
        assert!(!php_tokens.is_empty(), "{tokens:?}");
        assert!(
            php_tokens.iter().all(|t| t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        let (_, state) = html.tokenize_line("?>", state);
        assert_eq!(state.embedded, Embedded::None);

        // `?>` inside strings / block comments / heredoc bodies does not end
        // the PHP block.
        let line = "<p><?php $s = '?>'; $y = 2; ?></p>";
        let (tokens, state) = html.tokenize_line(line, LexState::default());
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Char && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        let line = "<?php /* ?> */ $x = 1; ?>";
        let (tokens, state) = html.tokenize_line(line, LexState::default());
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
        assert_eq!(state.embedded, Embedded::Php);
        assert!(state.heredoc.is_active());
        let (tokens, state) = html.tokenize_line("?>", state);
        assert_eq!(state.embedded, Embedded::Php);
        assert!(state.heredoc.is_active());
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        let (tokens, state) = html.tokenize_line("EOT;", state);
        assert_eq!(state.embedded, Embedded::Php);
        assert!(!state.heredoc.is_active());
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        let (_, state) = html.tokenize_line("?>", state);
        assert_eq!(state.embedded, Embedded::None);

        // A heredoc terminator and `?>` on the same line end both the heredoc
        // and the PHP block, leaving the following markup to HTML.
        let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
        assert!(state.heredoc.is_active());
        let (_, state) = html.tokenize_line("text", state);
        assert!(state.heredoc.is_active());
        let (tokens, state) = html.tokenize_line("EOT; ?></p>", state);
        assert!(!state.heredoc.is_active(), "{tokens:?}");
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
                && t.embedded == Embedded::Php
                && t.start == 5
                && t.end == 7),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
            "{tokens:?}"
        );

        // Flexible PHP heredoc: indented terminator may be followed by code
        // or a closing tag on the same line.
        let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
        assert!(state.heredoc.is_active());
        let (_, state) = html.tokenize_line("  body", state);
        assert!(state.heredoc.is_active());
        let (tokens, state) = html.tokenize_line("    EOT . \"!\";", state);
        assert!(!state.heredoc.is_active(), "{tokens:?}");
        assert_eq!(state.embedded, Embedded::Php);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String
                && t.embedded == Embedded::Php
                && t.start == 0
                && t.end == 7),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Operator && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php && t.start > 7),
            "{tokens:?}"
        );

        let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
        let (_, state) = html.tokenize_line("  body", state);
        let (tokens, state) = html.tokenize_line("  EOT; ?></p>", state);
        assert!(!state.heredoc.is_active(), "{tokens:?}");
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
                && t.embedded == Embedded::Php
                && t.start == 7
                && t.end == 9),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
            "{tokens:?}"
        );

        // Backtick strings and PHP attribute arguments containing `?>` do not
        // end the PHP block.
        let (tokens, state) =
            html.tokenize_line("<?php $x = `echo \"?>\"`; ?>", LexState::default());
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::String && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        let (tokens, state) =
            html.tokenize_line("<?php #[Foo(\"?>\")] $x = 1; ?>", LexState::default());
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );

        // Both `//` and `#` comments plus `$variables` work in PHP sources.
        let php = lexer("php");
        let kinds = tokens_of(&php, "<?php echo $name; // line");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "echo".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Variable, "$name".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::CommentLine, "// line".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&php, "<?php # hash comment");
        assert!(
            kinds.contains(&(TokenKind::CommentLine, "# hash comment".into())),
            "{kinds:?}"
        );
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| *kind == TokenKind::Preprocessor),
            "{kinds:?}"
        );
        let kinds = tokens_of(&php, "<?php #[Route('/')]");
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| *kind == TokenKind::CommentLine),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Operator, "#".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&php, "<?php $$name");
        assert!(
            kinds.contains(&(TokenKind::Variable, "$$name".into())),
            "{kinds:?}"
        );
        // PHP substyle keywords (predefined constants and built-in
        // functions/methods) and case-insensitive keyword matching.
        let kinds = tokens_of(&php, "<?php echo STRLEN($x); self::_GET;");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "echo".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Substyle(7), "STRLEN".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Substyle(6), "self".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Substyle(8), "_GET".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&php, "<?php static::strlen($x);");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "static".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Substyle(7), "strlen".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&php, "<?php ECHO TRUE;");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "ECHO".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Keyword, "TRUE".into())),
            "{kinds:?}"
        );
        // R `substyle1` built-in objects, including dot-prefixed/containing
        // identifiers.
        let r = lexer("r");
        let kinds = tokens_of(&r, "LETTERS + pi");
        assert!(
            kinds.contains(&(TokenKind::Substyle(1), "LETTERS".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&r, ".ArgsEnv + ..deparseOpts + month.abb");
        for name in [".ArgsEnv", "..deparseOpts", "month.abb"] {
            assert!(
                kinds.contains(&(TokenKind::Substyle(1), name.into())),
                "{name}: {kinds:?}"
            );
        }
        assert!(
            !kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Operator && text == "."),
            "{kinds:?}"
        );
        // Standalone PHP files use markup transitions: HTML outside `<?php ?>`
        // is not parsed as PHP code.
        let (tokens, state) = php.tokenize_line("<?php $x = 1; ?>", LexState::default());
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
                && t.embedded == Embedded::Php
                && t.start == 14
                && t.end == 16),
            "{tokens:?}"
        );
        let (tokens, state) = php.tokenize_line("<p class=note>C# tips $word</p>", state);
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::CommentLine),
            "{tokens:?}"
        );
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::Variable),
            "{tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Tag),
            "{tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Attribute),
            "{tokens:?}"
        );
        let (tokens, state) = php.tokenize_line("<?php $y = 2;", state);
        assert_eq!(state.embedded, Embedded::Php);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Variable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        // Variables are not recognised in other C-like languages.
        let cpp = lexer("cpp");
        assert!(
            !tokens_of(&cpp, "$x")
                .iter()
                .any(|(kind, _)| *kind == TokenKind::Variable)
        );
    }

    #[test]
    fn csharp_raw_string() {
        let lexer = lexer("cs");
        let (tokens, state) = lexer.tokenize_line("var s = \"\"\"line1", LexState::default());
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert!(state.in_triple);
    }

    #[test]
    fn lua_long_strings() {
        let lexer = lexer("lua");
        let kinds = tokens_of(&lexer, "local s = [[a ]]");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::LiteralString && s == "[[a ]]"),
            "{kinds:?}"
        );
        // `[==[` opens a level-3 long string that carries across lines.
        let (_, state) = lexer.tokenize_line("local t = [==[open", LexState::default());
        assert_eq!(state.in_long_bracket, 3);
        let (tokens, state) = lexer.tokenize_line("body ]==] done", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::LiteralString),
            "{tokens:?}"
        );
        assert_eq!(state.in_long_bracket, 0);
    }

    #[test]
    fn csharp_verbatim_and_interpolated_strings() {
        let lexer = lexer("cs");
        let kinds = tokens_of(&lexer, "var p = @\"C:\\dir\\file\";");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::String && s.starts_with("@\"")),
            "{kinds:?}"
        );
        // `""` is an escaped quote inside a verbatim string.
        let kinds = tokens_of(&lexer, "var q = @\"a\"\"b\";");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::String && s == "@\"a\"\"b\""),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "var r = $\"{x}\";");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::String && s.starts_with("$\"")),
            "{kinds:?}"
        );
    }

    #[test]
    fn php_heredoc() {
        let lexer = lexer("php");
        let (_, state) = lexer.tokenize_line("<?php $s = <<<EOT", LexState::default());
        assert_eq!(state.embedded, Embedded::Php);
        assert!(state.heredoc.is_active(), "php heredoc should be active");
        let (tokens, state) = lexer.tokenize_line("  hello $name", state);
        assert_eq!(tokens[0].kind, TokenKind::String);
        let (_, state) = lexer.tokenize_line("EOT;", state);
        assert!(!state.heredoc.is_active(), "terminator with ; ends it");
    }

    #[test]
    fn php_string_variable_interpolation() {
        let php = Lexer::for_php_code().expect("php code lexer");
        let kinds = tokens_of(&php, r#"echo "hello $name!";"#);
        assert!(
            kinds.contains(&(TokenKind::String, "\"hello ".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::StringVariable, "$name".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::String, "!\"".into())),
            "{kinds:?}"
        );

        // Identifier continuation characters and `$$var` are part of the
        // interpolated variable token.
        let kinds = tokens_of(&php, r#"echo "$name_suffix $$var";"#);
        assert!(
            kinds.contains(&(TokenKind::StringVariable, "$name_suffix".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::StringVariable, "$$var".into())),
            "{kinds:?}"
        );

        // A string without interpolation stays a single String token, and
        // single-quoted strings never interpolate.
        let kinds = tokens_of(&php, r#"$s = "plain $ text";"#);
        let strings: Vec<_> = kinds
            .iter()
            .filter(|(kind, _)| *kind == TokenKind::String)
            .collect();
        assert_eq!(strings.len(), 1, "{kinds:?}");
        assert_eq!(strings[0].1, "\"plain $ text\"");
        let kinds = tokens_of(&php, r#"$s = 'hi $name';"#);
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| *kind == TokenKind::StringVariable),
            "{kinds:?}"
        );

        // Escaped `\$` and `\{` do not start interpolation.
        let kinds = tokens_of(&php, r#"echo "\$name \{";"#);
        assert_eq!(
            kinds,
            vec![
                (TokenKind::Keyword, "echo".into()),
                (TokenKind::String, "\"\\$name \\{\"".into()),
                (TokenKind::Operator, ";".into()),
            ],
            "{kinds:?}"
        );
        let kinds = tokens_of(&php, r#"echo "\{$obj->name}";"#);
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| *kind == TokenKind::ComplexVariable),
            "{kinds:?}"
        );
        // Escaping only the `{` suppresses the complex interpolation; the
        // following `$obj->name` is still simple interpolated shorthand.
        assert!(
            kinds.contains(&(TokenKind::StringVariable, "$obj->name".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&php, r#"echo "\\{$name}";"#);
        assert!(
            kinds.contains(&(TokenKind::ComplexVariable, "{$name}".into())),
            "{kinds:?}"
        );

        // Complex interpolation `{$expr}` and `${name}`.
        let kinds = tokens_of(&php, r#"echo "{$obj->name} ${name} ${$var}";"#);
        for name in ["{$obj->name}", "${name}", "${$var}"] {
            assert!(
                kinds.contains(&(TokenKind::ComplexVariable, name.into())),
                "{name}: {kinds:?}"
            );
        }
        let kinds = tokens_of(&php, r#"echo "{$arr['key']}";"#);
        assert!(
            kinds.contains(&(TokenKind::ComplexVariable, "{$arr['key']}".into())),
            "{kinds:?}"
        );

        // Simple interpolation shorthand: array access and property access are
        // part of the StringVariable token.
        let kinds = tokens_of(&php, r#"echo "$arr[0] $obj->prop $arr['key']->name";"#);
        for name in ["$arr[0]", "$obj->prop", "$arr['key']->name"] {
            assert!(
                kinds.contains(&(TokenKind::StringVariable, name.into())),
                "{name}: {kinds:?}"
            );
        }
        // Incomplete shorthand does not swallow the closing quote.
        let kinds = tokens_of(&php, r#"echo "$arr[0";"#);
        assert!(
            kinds.contains(&(TokenKind::StringVariable, "$arr".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::String, "[0\"".into())),
            "{kinds:?}"
        );
        for (line, literal) in [
            (r#"echo "$obj->";"#, "->\""),
            (r#"echo "$obj-> prop";"#, "-> prop\""),
        ] {
            let kinds = tokens_of(&php, line);
            assert!(
                kinds.contains(&(TokenKind::StringVariable, "$obj".into())),
                "{line}: {kinds:?}"
            );
            assert!(
                kinds.contains(&(TokenKind::String, literal.into())),
                "{line}: {kinds:?}"
            );
        }

        // Complex interpolation may span multiple lines inside a string.
        let first = r#"$s = "x {$obj"#;
        let (tokens, state) = php.tokenize_line(first, LexState::default());
        let texts = token_texts(first, &tokens);
        assert!(
            texts.contains(&(TokenKind::ComplexVariable, "{$obj".into())),
            "{texts:?}"
        );
        assert_eq!(state.in_string, Some('"'));
        assert!(state.php_complex_depth > 0);
        let second = r#"->method('a')} y";"#;
        let (tokens, state) = php.tokenize_line(second, state);
        let texts = token_texts(second, &tokens);
        assert!(
            texts.contains(&(TokenKind::ComplexVariable, "->method('a')}".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::String, " y\"".into())),
            "{texts:?}"
        );
        assert_eq!(state.in_string, None);
        assert_eq!(state.php_complex_depth, 0);

        // `${...}` complex interpolation also carries across lines.
        let first = r#"$s = "x ${name"#;
        let (tokens, state) = php.tokenize_line(first, LexState::default());
        let texts = token_texts(first, &tokens);
        assert!(
            texts.contains(&(TokenKind::ComplexVariable, "${name".into())),
            "{texts:?}"
        );
        assert!(state.php_complex_depth > 0);
        let second = r#"} y";"#;
        let (tokens, state) = php.tokenize_line(second, state);
        let texts = token_texts(second, &tokens);
        assert!(
            texts.contains(&(TokenKind::ComplexVariable, "}".into())),
            "{texts:?}"
        );
        assert_eq!(state.in_string, None);
        assert_eq!(state.php_complex_depth, 0);

        // Quoted strings inside complex interpolation may span lines.
        let first = r#"$s = "x {$arr['a"#;
        let (tokens, state) = php.tokenize_line(first, LexState::default());
        let texts = token_texts(first, &tokens);
        assert!(
            texts.contains(&(TokenKind::ComplexVariable, "{$arr['a".into())),
            "{texts:?}"
        );
        assert_eq!(state.php_complex_quote, Some('\''));
        let second = r#"} b']} tail";"#;
        let (tokens, state) = php.tokenize_line(second, state);
        let texts = token_texts(second, &tokens);
        assert!(
            texts.contains(&(TokenKind::ComplexVariable, "} b']}".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::String, " tail\"".into())),
            "{texts:?}"
        );
        assert_eq!(state.php_complex_depth, 0);
        assert_eq!(state.php_complex_quote, None);
        assert_eq!(state.in_string, None);

        // Multi-line double-quoted strings keep interpolating per line.
        let first = r#"$s = "hello $name"#;
        let (tokens, state) = php.tokenize_line(first, LexState::default());
        let texts = token_texts(first, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "\"hello ".into())),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|(kind, text)| *kind == TokenKind::StringVariable && text == "$name"),
            "{texts:?}"
        );
        assert_eq!(state.in_string, Some('"'));
        let continuation = "and {$obj->x} tail\"";
        let (tokens, state) = php.tokenize_line(continuation, state);
        let texts = token_texts(continuation, &tokens);
        assert!(
            texts
                .iter()
                .any(|(kind, text)| *kind == TokenKind::ComplexVariable && text == "{$obj->x}"),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|(kind, text)| *kind == TokenKind::String && text == " tail\""),
            "{texts:?}"
        );
        assert_eq!(state.in_string, None);

        // Closing quote at column 0 of a continuation line.
        let (_, state) = php.tokenize_line(r#"$s = "open"#, LexState::default());
        assert_eq!(state.in_string, Some('"'));
        let close_line = r#""; $x = 1;"#;
        let (tokens, state) = php.tokenize_line(close_line, state);
        let texts = token_texts(close_line, &tokens);
        assert_eq!(state.in_string, None);
        assert!(
            texts
                .iter()
                .any(|(kind, text)| *kind == TokenKind::String && text == "\""),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Variable && text == "$x"),
            "{texts:?}"
        );
    }

    #[test]
    fn php_heredoc_interpolation_and_nowdoc() {
        let php = Lexer::for_php_code().expect("php code lexer");
        let (tokens, state) = php.tokenize_line("$s = <<<EOT", LexState::default());
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Operator),
            "{tokens:?}"
        );
        assert!(state.heredoc.is_active());
        assert!(state.heredoc.interpolates());
        let body = "  hello $name and {$obj->x}!";
        let (tokens, state) = php.tokenize_line(body, state);
        let texts = token_texts(body, &tokens);
        assert_eq!(
            texts,
            vec![
                (TokenKind::String, "  hello ".into()),
                (TokenKind::StringVariable, "$name".into()),
                (TokenKind::String, " and ".into()),
                (TokenKind::ComplexVariable, "{$obj->x}".into()),
                (TokenKind::String, "!".into()),
            ],
            "{texts:?}"
        );
        // Indented terminator followed by more code on the same line.
        let end_line = "  EOT; $after = 1;";
        let (tokens, state) = php.tokenize_line(end_line, state);
        assert!(!state.heredoc.is_active());
        let texts = token_texts(end_line, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "  EOT".into())),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Variable && text == "$after"),
            "{texts:?}"
        );

        // Double-quoted heredoc interpolates just like an unquoted one.
        let (_, state) = php.tokenize_line("$s = <<<\"EOT\"", LexState::default());
        assert!(state.heredoc.is_active());
        assert!(state.heredoc.interpolates());
        let body = "hi $name";
        let (tokens, _) = php.tokenize_line(body, state);
        let texts = token_texts(body, &tokens);
        assert!(
            texts.contains(&(TokenKind::StringVariable, "$name".into())),
            "{texts:?}"
        );

        // Complex interpolation may span heredoc body lines.
        let (_, mut state) = php.tokenize_line("$s = <<<EOT", LexState::default());
        let body = "{$obj";
        let (tokens, next) = php.tokenize_line(body, state);
        let texts = token_texts(body, &tokens);
        assert!(
            texts.contains(&(TokenKind::ComplexVariable, "{$obj".into())),
            "{texts:?}"
        );
        assert!(next.php_complex_depth > 0);
        state = next;
        let body = "->prop} tail";
        let (tokens, state_after) = php.tokenize_line(body, state);
        let texts = token_texts(body, &tokens);
        assert!(
            texts.contains(&(TokenKind::ComplexVariable, "->prop}".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::String, " tail".into())),
            "{texts:?}"
        );
        assert_eq!(state_after.php_complex_depth, 0);
        assert!(state_after.heredoc.is_active());
        let (_, state) = php.tokenize_line("EOT;", state_after);
        assert!(!state.heredoc.is_active());

        // Nowdoc (`<<<'EOT'`) is not interpolated.
        let (_, state) = php.tokenize_line("$s = <<<'EOT'", LexState::default());
        assert!(state.heredoc.is_active());
        assert!(!state.heredoc.interpolates());
        let body = "hi $name {$obj->x}";
        let (tokens, state) = php.tokenize_line(body, state);
        let texts = token_texts(body, &tokens);
        assert_eq!(texts, vec![(TokenKind::String, body.into())], "{texts:?}");
        let (_, state) = php.tokenize_line("EOT;", state);
        assert!(!state.heredoc.is_active());
    }

    #[test]
    fn php_interpolation_in_embedded_and_standalone_php() {
        let html = lexer("html");
        let line = r#"<p><?php echo "hi $name {$obj->x}"; ?></p>"#;
        let (tokens, state) = html.tokenize_line(line, LexState::default());
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::StringVariable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::ComplexVariable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );

        // Multi-line complex interpolation in embedded PHP, followed by `?>`
        // and HTML recovery.
        let first = r#"<p><?php echo "x {$obj"#;
        let (_, state) = html.tokenize_line(first, LexState::default());
        assert_eq!(state.embedded, Embedded::Php);
        assert_eq!(state.in_string, Some('"'));
        assert!(state.php_complex_depth > 0);
        let second = r#"->method('a')} y"; ?></p>"#;
        let (tokens, state) = html.tokenize_line(second, state);
        assert_eq!(state.embedded, Embedded::None);
        assert_eq!(state.in_string, None);
        assert_eq!(state.php_complex_depth, 0);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::ComplexVariable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::QuestionMark && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
            "{tokens:?}"
        );

        // A `?>` inside a quoted string within a multi-line complex
        // interpolation does not terminate PHP.
        let first = r#"<p><?php echo "{$arr["a?>"#;
        let (_, state) = html.tokenize_line(first, LexState::default());
        assert_eq!(state.embedded, Embedded::Php);
        assert_eq!(state.php_complex_quote, Some('"'));
        let second = r#"b"]} tail"; ?></p>"#;
        let (tokens, state) = html.tokenize_line(second, state);
        assert_eq!(state.embedded, Embedded::None);
        assert_eq!(state.php_complex_depth, 0);
        assert_eq!(state.php_complex_quote, None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::ComplexVariable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::QuestionMark && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
            "{tokens:?}"
        );

        // Unclosed complex interpolation in a heredoc does not prevent the
        // terminator line's `?>` from closing the PHP block.
        let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
        assert!(state.heredoc.is_active());
        let (_, state) = html.tokenize_line("{$obj", state);
        assert!(state.heredoc.is_active());
        assert!(state.php_complex_depth > 0);
        let (tokens, state) = html.tokenize_line("EOT; ?></p>", state);
        assert!(!state.heredoc.is_active());
        assert_eq!(state.embedded, Embedded::None);
        assert_eq!(state.php_complex_depth, 0);
        assert_eq!(state.php_complex_quote, None);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::QuestionMark
                && t.embedded == Embedded::Php
                && t.start == 5
                && t.end == 7),
            "{tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::TagEnd && t.embedded == Embedded::None),
            "{tokens:?}"
        );

        let php = lexer("php");
        let line = r#"<?php echo "hi $name"; ?>"#;
        let (tokens, state) = php.tokenize_line(line, LexState::default());
        assert_eq!(state.embedded, Embedded::None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::StringVariable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );

        // Interpolating heredoc inside embedded PHP.
        let (_, state) = html.tokenize_line("<?php $h = <<<EOT", LexState::default());
        assert!(state.heredoc.is_active());
        let body = "hello $name";
        let (tokens, state) = html.tokenize_line(body, state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::StringVariable && t.embedded == Embedded::Php),
            "{tokens:?}"
        );
        let (_, state) = html.tokenize_line("EOT;", state);
        assert!(!state.heredoc.is_active());
    }

    #[test]
    fn shell_heredoc_styles_delimiter_and_body() {
        let lexer = lexer("bash");
        let (tokens, state) = lexer.tokenize_line("cat <<EOF", LexState::default());
        let texts = token_texts("cat <<EOF", &tokens);
        assert!(
            texts.contains(&(TokenKind::HereDelim, "<<EOF".into())),
            "{texts:?}"
        );
        assert!(state.heredoc.is_active(), "heredoc should be active");
        let body = "hello $world";
        let (tokens, state) = lexer.tokenize_line(body, state);
        assert_eq!(
            token_texts(body, &tokens),
            vec![
                (TokenKind::HereQ, "hello ".into()),
                (TokenKind::Scalar, "$world".into())
            ]
        );
        assert!(state.heredoc.is_active());
        let (tokens, state) = lexer.tokenize_line("EOF", state);
        assert_eq!(tokens[0].kind, TokenKind::HereDelim);
        assert!(!state.heredoc.is_active(), "terminator ends the heredoc");
    }

    #[test]
    fn shell_heredoc_delimiters_use_here_delim() {
        let lexer = lexer("bash");
        for (line, expected, interpolates) in [
            ("cat <<EOF", "<<EOF", true),
            ("cat <<-EOF", "<<-EOF", true),
            ("cat <<'EOF'", "<<'EOF'", false),
            ("cat <<\"EOF\"", "<<\"EOF\"", false),
            ("cat <<\\EOF", "<<\\EOF", false),
            ("cat << EOF", "<< EOF", true),
        ] {
            let (tokens, state) = lexer.tokenize_line(line, LexState::default());
            let texts = token_texts(line, &tokens);
            assert!(
                texts.contains(&(TokenKind::HereDelim, expected.into())),
                "{line}: {texts:?}"
            );
            assert!(state.heredoc.is_active(), "{line}");
            // Bash heredoc bodies stay HERE Q; unquoted delimiters also split
            // shell expansions, quoted/escaped delimiters do not.
            let body = "hello $world";
            let (tokens, state) = lexer.tokenize_line(body, state);
            let expected_body = if interpolates {
                vec![
                    (TokenKind::HereQ, "hello ".into()),
                    (TokenKind::Scalar, "$world".into()),
                ]
            } else {
                vec![(TokenKind::HereQ, "hello $world".into())]
            };
            assert_eq!(token_texts(body, &tokens), expected_body, "{line}");
            let (tokens, state) = lexer.tokenize_line("EOF", state);
            assert_eq!(tokens[0].kind, TokenKind::HereDelim, "{line}");
            assert!(!state.heredoc.is_active(), "{line}");
        }
    }

    #[test]
    fn bash_double_quoted_string_interpolation() {
        let bash = lexer("bash");

        // All shell expansion forms inside a double-quoted string are split
        // out of the surrounding String tokens.
        let line = r#""hello $name ${foo:-bar} $1 $? $@ $* $# $$ $! $- $_ $(date) `date`""#;
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(state, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::String, "\"hello ".into()),
                (TokenKind::Scalar, "$name".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Param, "${foo:-bar}".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$1".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$?".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$@".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$*".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$#".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$$".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$!".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$-".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Scalar, "$_".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Backtick, "$(date)".into()),
                (TokenKind::String, " ".into()),
                (TokenKind::Backtick, "`date`".into()),
                (TokenKind::String, "\"".into()),
            ]
        );

        // Escaped quotes, dollar signs, command substitutions, and escaped
        // backticks stay literal; `\\` before `$var` leaves it expandable.
        let line = r#""a \"b\" \$var \${x} \$(date) \`date\` \\$var""#;
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(state, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (
                    TokenKind::String,
                    r#""a \"b\" \$var \${x} \$(date) \`date\` \\"#.into()
                ),
                (TokenKind::Scalar, "$var".into()),
                (TokenKind::String, "\"".into()),
            ]
        );

        // Single-quoted and ANSI-C `$'...'` strings never interpolate.
        for line in [
            r#"'$var ${x} $(date) `date`'"#,
            r#"$'$var ${x} $(date) `date`'"#,
        ] {
            let kinds = tokens_of(&bash, line);
            assert!(
                !kinds.iter().any(|(kind, _)| matches!(
                    kind,
                    TokenKind::Scalar | TokenKind::Param | TokenKind::Backtick
                )),
                "{line}: {kinds:?}"
            );
            assert!(
                kinds.iter().any(|(kind, _)| *kind == TokenKind::String),
                "{line}: {kinds:?}"
            );
        }
    }

    #[test]
    fn bash_multiline_string_and_heredoc_interpolation() {
        let bash = lexer("bash");

        // A double-quoted string that continues onto the next line keeps its
        // interpolations on both lines.
        let line1 = r#"echo "hello $name"#;
        let (tokens, state) = bash.tokenize_line(line1, LexState::default());
        assert_eq!(state.in_string, Some('"'));
        assert!(state.bash_expansion.is_empty());
        let texts = token_texts(line1, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "\"hello ".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Scalar, "$name".into())),
            "{texts:?}"
        );
        let line2 = r#"and ${x} $(date)" tail"#;
        let (tokens, state) = bash.tokenize_line(line2, state);
        assert_eq!(state, LexState::default());
        let texts = token_texts(line2, &tokens);
        assert_eq!(texts[0], (TokenKind::String, "and ".into()));
        assert!(
            texts.contains(&(TokenKind::Param, "${x}".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Backtick, "$(date)".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::String, "\"".into())),
            "{texts:?}"
        );

        // An expansion opened inside a string can span lines and return to
        // string tokenization on the closing line.
        let line1 = r#"echo "a $(echo"#;
        let (_, state) = bash.tokenize_line(line1, LexState::default());
        assert_eq!(state.in_string, Some('"'));
        assert!(!state.bash_expansion.is_empty());
        let line2 = r#"b) c $x" end"#;
        let (tokens, state) = bash.tokenize_line(line2, state);
        assert_eq!(state, LexState::default());
        let texts = token_texts(line2, &tokens);
        assert_eq!(texts[0], (TokenKind::Backtick, "b)".into()));
        assert!(
            texts.contains(&(TokenKind::String, " c ".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Scalar, "$x".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::String, "\"".into())),
            "{texts:?}"
        );

        // A backtick substitution opened inside a string also spans lines.
        let line1 = r#"echo "a `date"#;
        let (tokens, state) = bash.tokenize_line(line1, LexState::default());
        assert_eq!(state.in_string, Some('"'));
        let texts = token_texts(line1, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "\"a ".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Backtick, "`date".into())),
            "{texts:?}"
        );
        let line2 = r#"+%H` b $x" tail"#;
        let (tokens, state) = bash.tokenize_line(line2, state);
        assert_eq!(state.in_string, None);
        let texts = token_texts(line2, &tokens);
        assert_eq!(texts[0], (TokenKind::Backtick, "+%H`".into()));
        assert!(
            texts.contains(&(TokenKind::String, " b ".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Scalar, "$x".into())),
            "{texts:?}"
        );

        // Interpolating heredoc bodies split expansions, keep escapes, and
        // carry unclosed expansions across lines.
        let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
        assert!(state.heredoc.is_active());
        let body = r#"hello $name ${foo:-bar} $1 $(date) `date`"#;
        let (tokens, state) = bash.tokenize_line(body, state);
        assert!(state.heredoc.is_active());
        assert_eq!(
            token_texts(body, &tokens),
            vec![
                (TokenKind::HereQ, "hello ".into()),
                (TokenKind::Scalar, "$name".into()),
                (TokenKind::HereQ, " ".into()),
                (TokenKind::Param, "${foo:-bar}".into()),
                (TokenKind::HereQ, " ".into()),
                (TokenKind::Scalar, "$1".into()),
                (TokenKind::HereQ, " ".into()),
                (TokenKind::Backtick, "$(date)".into()),
                (TokenKind::HereQ, " ".into()),
                (TokenKind::Backtick, "`date`".into()),
            ]
        );
        let (_, state) = bash.tokenize_line("EOF", state);
        assert!(!state.heredoc.is_active());
        assert_eq!(state, LexState::default());

        let (_, state) = bash.tokenize_line("cat <<-EOF", LexState::default());
        let escaped = "val \\$x \\\\$y $z";
        let (tokens, state) = bash.tokenize_line(escaped, state);
        assert_eq!(
            token_texts(escaped, &tokens),
            vec![
                (TokenKind::HereQ, "val \\$x \\\\".into()),
                (TokenKind::Scalar, "$y".into()),
                (TokenKind::HereQ, " ".into()),
                (TokenKind::Scalar, "$z".into()),
            ]
        );
        let line1 = r#"start ${foo"#;
        let (tokens, state) = bash.tokenize_line(line1, state);
        assert_eq!(
            token_texts(line1, &tokens),
            vec![
                (TokenKind::HereQ, "start ".into()),
                (TokenKind::Param, "${foo".into()),
            ]
        );
        assert!(!state.bash_expansion.is_empty());
        let line2 = r#"bar} end $x"#;
        let (tokens, state) = bash.tokenize_line(line2, state);
        assert_eq!(
            token_texts(line2, &tokens),
            vec![
                (TokenKind::Param, "bar}".into()),
                (TokenKind::HereQ, " end ".into()),
                (TokenKind::Scalar, "$x".into()),
            ]
        );
        assert!(state.bash_expansion.is_empty());
        let (_, state) = bash.tokenize_line("EOF", state);
        assert!(!state.heredoc.is_active());
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn shell_here_string_is_not_a_heredoc() {
        let lexer = lexer("bash");
        let (tokens, state) = lexer.tokenize_line("cat <<<EOF", LexState::default());
        assert!(!state.heredoc.is_active(), "{tokens:?}");
        let texts = token_texts("cat <<<EOF", &tokens);
        assert!(
            texts.contains(&(TokenKind::Operator, "<<<".into())),
            "{texts:?}"
        );
    }

    #[test]
    fn shell_heredoc_handles_long_terminator() {
        let lexer = lexer("bash");
        let term = "VERY_LONG_HEREDOC_TERMINATOR_1234567890";
        let (_, state) = lexer.tokenize_line(&format!("cat <<{term}"), LexState::default());
        assert!(state.heredoc.is_active());
        let (_, state) = lexer.tokenize_line("body", state);
        assert!(state.heredoc.is_active());
        let (_, state) = lexer.tokenize_line(term, state);
        assert!(!state.heredoc.is_active());
    }

    #[test]
    fn shell_heredoc_dash_strips_tabs() {
        let lexer = lexer("bash");
        let (_, state) = lexer.tokenize_line("cat <<-'EOF'", LexState::default());
        assert!(state.heredoc.is_active());
        let (_, state) = lexer.tokenize_line("body", state);
        assert!(state.heredoc.is_active());
        let (_, state) = lexer.tokenize_line("\tEOF", state);
        assert!(!state.heredoc.is_active());
    }

    #[test]
    fn bash_multiple_heredocs_process_in_opener_order() {
        let bash = lexer("bash");
        let line = "cat <<A <<B";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        assert!(
            texts.contains(&(TokenKind::HereDelim, "<<A".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::HereDelim, "<<B".into())),
            "{texts:?}"
        );
        assert!(state.heredoc.is_active());
        assert!(!state.bash_heredoc_queue.is_empty());

        // `B` is still body text while `A` is the active terminator.
        let (tokens, state) = bash.tokenize_line("B", state);
        assert_eq!(
            token_texts("B", &tokens),
            vec![(TokenKind::HereQ, "B".into())]
        );
        assert!(state.heredoc.is_active());
        assert!(!state.bash_heredoc_queue.is_empty());

        // Finishing `A` promotes `B` to the active heredoc.
        let (tokens, state) = bash.tokenize_line("A", state);
        assert_eq!(
            token_texts("A", &tokens),
            vec![(TokenKind::HereDelim, "A".into())]
        );
        assert!(state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());

        let (tokens, state) = bash.tokenize_line("body b", state);
        assert_eq!(
            token_texts("body b", &tokens),
            vec![(TokenKind::HereQ, "body b".into())]
        );
        assert!(state.heredoc.is_active());

        let (tokens, state) = bash.tokenize_line("B", state);
        assert_eq!(
            token_texts("B", &tokens),
            vec![(TokenKind::HereDelim, "B".into())]
        );
        assert!(!state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn bash_multiple_heredocs_support_dash_quotes_and_whitespace() {
        let bash = lexer("bash");
        let line = "cat <<-A << 'B' <<\"C D\"";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        for expected in ["<<-A", "<< 'B'", "<<\"C D\""] {
            assert!(
                texts.contains(&(TokenKind::HereDelim, expected.into())),
                "{expected}: {texts:?}"
            );
        }
        assert!(state.heredoc.is_active());

        let (tokens, state) = bash.tokenize_line("a body", state);
        assert_eq!(
            token_texts("a body", &tokens),
            vec![(TokenKind::HereQ, "a body".into())]
        );
        let (tokens, state) = bash.tokenize_line("\tA", state);
        assert_eq!(
            token_texts("\tA", &tokens),
            vec![(TokenKind::HereDelim, "\tA".into())]
        );
        assert!(state.heredoc.is_active());

        let (tokens, state) = bash.tokenize_line("b body", state);
        assert_eq!(
            token_texts("b body", &tokens),
            vec![(TokenKind::HereQ, "b body".into())]
        );
        let (tokens, state) = bash.tokenize_line("B", state);
        assert_eq!(
            token_texts("B", &tokens),
            vec![(TokenKind::HereDelim, "B".into())]
        );
        assert!(state.heredoc.is_active());

        let (tokens, state) = bash.tokenize_line("c body", state);
        assert_eq!(
            token_texts("c body", &tokens),
            vec![(TokenKind::HereQ, "c body".into())]
        );
        let (tokens, state) = bash.tokenize_line("C D", state);
        assert_eq!(
            token_texts("C D", &tokens),
            vec![(TokenKind::HereDelim, "C D".into())]
        );
        assert!(!state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
        assert_eq!(state, LexState::default());

        // Whitespace between the operator and each delimiter is also accepted.
        let line = "cat << A << B";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        assert!(
            texts.contains(&(TokenKind::HereDelim, "<< A".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::HereDelim, "<< B".into())),
            "{texts:?}"
        );
        assert!(state.heredoc.is_active());
        assert!(!state.bash_heredoc_queue.is_empty());
        let (_, state) = bash.tokenize_line("A", state);
        assert!(state.heredoc.is_active());
        let (_, state) = bash.tokenize_line("B", state);
        assert!(!state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
    }

    #[test]
    fn bash_multiple_heredocs_with_trailing_code_on_opener_line() {
        let bash = lexer("bash");
        let line = "cat <<A <<B > out";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        assert!(
            texts.contains(&(TokenKind::HereDelim, "<<A".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::HereDelim, "<<B".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Operator, ">".into())),
            "{texts:?}"
        );
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::HereQ),
            "{tokens:?}"
        );
        let line_len = line.chars().count();
        assert!(tokens.iter().all(|t| t.end <= line_len), "{tokens:?}");
        assert!(state.heredoc.is_active());

        let (tokens, state) = bash.tokenize_line("a body", state);
        assert_eq!(tokens[0].kind, TokenKind::HereQ);
        let (tokens, state) = bash.tokenize_line("A", state);
        assert_eq!(tokens[0].kind, TokenKind::HereDelim);
        assert!(state.heredoc.is_active());
        let (tokens, state) = bash.tokenize_line("b body", state);
        assert_eq!(tokens[0].kind, TokenKind::HereQ);
        let (tokens, state) = bash.tokenize_line("B", state);
        assert_eq!(tokens[0].kind, TokenKind::HereDelim);
        assert!(!state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
    }

    #[test]
    fn bash_heredoc_queue_regressions() {
        let bash = lexer("bash");

        // Here-strings are not heredoc openers.
        let (tokens, state) = bash.tokenize_line("cat <<<EOF", LexState::default());
        assert!(!state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
        assert!(
            token_texts("cat <<<EOF", &tokens).contains(&(TokenKind::Operator, "<<<".into())),
            "{tokens:?}"
        );

        // `<<` inside arithmetic stays a shift operator.
        for line in ["echo $((1 << 2))", "(( x << 2 ))"] {
            let (tokens, state) = bash.tokenize_line(line, LexState::default());
            assert!(!state.heredoc.is_active(), "{line}: {tokens:?}");
            assert!(state.bash_heredoc_queue.is_empty(), "{line}");
            assert!(
                !tokens
                    .iter()
                    .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
                "{line}: {tokens:?}"
            );
        }

        // A single bash heredoc keeps using the existing state with an empty
        // queue.
        let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
        assert!(state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
        let (tokens, state) = bash.tokenize_line("body", state);
        assert_eq!(
            token_texts("body", &tokens),
            vec![(TokenKind::HereQ, "body".into())]
        );
        let (tokens, state) = bash.tokenize_line("EOF", state);
        assert_eq!(
            token_texts("EOF", &tokens),
            vec![(TokenKind::HereDelim, "EOF".into())]
        );
        assert!(!state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
        assert_eq!(state, LexState::default());

        // Non-bash heredocs remain String-styled and never use the bash queue.
        for (lang, opener) in [("ruby", "x = <<EOF"), ("perl", "my $x = <<'EOF';")] {
            let lexer = lexer(lang);
            let (_, state) = lexer.tokenize_line(opener, LexState::default());
            assert!(state.heredoc.is_active(), "{lang}");
            assert!(state.bash_heredoc_queue.is_empty(), "{lang}");
            let (tokens, state) = lexer.tokenize_line("body", state);
            assert_eq!(tokens[0].kind, TokenKind::String, "{lang}");
            let (tokens, state) = lexer.tokenize_line("EOF", state);
            assert_eq!(tokens[0].kind, TokenKind::String, "{lang}");
            assert!(!state.heredoc.is_active(), "{lang}");
            assert!(state.bash_heredoc_queue.is_empty(), "{lang}");
        }
        let php = lexer("php");
        let (_, state) = php.tokenize_line("<?php $s = <<<EOT", LexState::default());
        assert!(state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
        let (tokens, state) = php.tokenize_line("body", state);
        assert_eq!(tokens[0].kind, TokenKind::String);
        let (tokens, state) = php.tokenize_line("EOT;", state);
        assert_eq!(tokens[0].kind, TokenKind::String);
        assert!(!state.heredoc.is_active());
    }

    #[test]
    fn bash_heredoc_queue_reset_clears_pending_heredocs() {
        let bash = lexer("bash");
        assert!(LexState::default().bash_heredoc_queue.is_empty());

        let (_, state) = bash.tokenize_line("cat <<A <<B", LexState::default());
        assert!(state.heredoc.is_active());
        assert!(!state.bash_heredoc_queue.is_empty());
        let (_, mut state) = bash.tokenize_line("A body", state);
        assert!(state.heredoc.is_active());
        assert!(!state.bash_heredoc_queue.is_empty());

        state.reset_embedded_code_state();
        assert!(!state.heredoc.is_active());
        assert!(state.bash_heredoc_queue.is_empty());
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn python_string_prefixes() {
        let lexer = lexer("python");
        let kinds = tokens_of(&lexer, r#"x = f"{a} text" + r'\d' + b"bytes""#);
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::FStringDouble && s.starts_with("f\"")),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Char && s.starts_with("r'")),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::String && s.starts_with("b\"")),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "x = f'''triple''' + '''single'''");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::FTripleSingle && s.starts_with("f'''")),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::TripleSingle && s.starts_with("'''")),
            "{kinds:?}"
        );
        let kinds = tokens_of(
            &lexer,
            "x = F'hi' + RB'raw' + u\"text\" + rf\"\"\"doc\"\"\" + Fr'''more'''",
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::FStringSingle && s.starts_with("F'")),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Char && s.starts_with("RB'")),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::String && s.starts_with("u\"")),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::FTripleDouble && s.starts_with("rf\"\"\"")),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::FTripleSingle && s.starts_with("Fr'''")),
            "{kinds:?}"
        );
    }

    #[test]
    fn python_def_class_decorator_styles() {
        let lexer = lexer("python");
        let kinds = tokens_of(&lexer, "@app.route(\"/\")");
        assert!(
            kinds.contains(&(TokenKind::Decorator, "@app.route".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::String, "\"/\"".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "class Widget(Base):");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "class".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::ClassName, "Widget".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "def build(x):");
        assert!(
            kinds.contains(&(TokenKind::DefName, "build".into())),
            "{kinds:?}"
        );
        // Builtin / soft-keyword names are still class/def names.
        for (line, name) in [
            ("def format(self):", "format"),
            ("def print(self):", "print"),
            ("def match(self):", "match"),
        ] {
            let kinds = tokens_of(&lexer, line);
            assert!(
                kinds.contains(&(TokenKind::DefName, name.into())),
                "{line}: {kinds:?}"
            );
        }
        let kinds = tokens_of(&lexer, "class Exception(Exception): x = 1");
        let class_names: Vec<&str> = kinds
            .iter()
            .filter(|(k, _)| *k == TokenKind::ClassName)
            .map(|(_, s)| s.as_str())
            .collect();
        assert_eq!(class_names, vec!["Exception"], "{kinds:?}");
        assert!(
            !kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::ClassName && s == "x"),
            "{kinds:?}"
        );
        // Invalid/incomplete `def` must not leak a pending name to later
        // identifiers.
        let kinds = tokens_of(&lexer, "def (x):");
        assert!(
            !kinds.iter().any(|(k, _)| *k == TokenKind::DefName),
            "{kinds:?}"
        );
        // Backslash line continuation carries the pending name.
        let (_, state) = lexer.tokenize_line("def \\", LexState::default());
        assert_eq!(state.python_pending_name, Some(TokenKind::DefName));
        let (tokens, _) = lexer.tokenize_line("  foo():", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::DefName),
            "{tokens:?}"
        );

        // `@` inside an expression remains an operator.
        let kinds = tokens_of(&lexer, "value = a @ b");
        assert!(
            kinds.contains(&(TokenKind::Operator, "@".into())),
            "{kinds:?}"
        );
        // Continued expression lines and invalid dotted decorators are not
        // Decorator tokens.
        let (_, state) = lexer.tokenize_line("result = (a", LexState::default());
        assert_eq!(state.python_paren_depth, 1);
        let (tokens, state) = lexer.tokenize_line("  @b)", state);
        assert_eq!(state.python_paren_depth, 0);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Operator),
            "{tokens:?}"
        );
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::Decorator),
            "{tokens:?}"
        );
        let (_, state) = lexer.tokenize_line("x = a \\", LexState::default());
        assert!(state.python_backslash_continuation);
        let (tokens, _) = lexer.tokenize_line("  @b", state);
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::Decorator),
            "{tokens:?}"
        );
        assert!(
            !tokens_of(&lexer, "@foo.")
                .iter()
                .any(|(k, _)| *k == TokenKind::Decorator),
            "@foo. must not be a decorator"
        );
        assert!(
            !tokens_of(&lexer, "@foo..bar")
                .iter()
                .any(|(k, _)| *k == TokenKind::Decorator),
            "@foo..bar must not be a decorator"
        );
        let kinds = tokens_of(&lexer, "# @foo");
        assert!(
            !kinds.iter().any(|(k, _)| *k == TokenKind::Decorator),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "\"@foo\"");
        assert!(
            !kinds.iter().any(|(k, _)| *k == TokenKind::Decorator),
            "{kinds:?}"
        );

        // PEP 614 arbitrary decorator expressions.
        let kinds = tokens_of(&lexer, "@foo[0]");
        assert!(
            kinds.contains(&(TokenKind::Decorator, "@foo".into())),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Number && s == "0"),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "@buttons[0].clicked.connect");
        assert!(
            kinds.contains(&(TokenKind::Decorator, "@buttons".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "@factory().attr");
        assert!(
            kinds.contains(&(TokenKind::Decorator, "@factory".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "@(a + b)");
        assert!(
            kinds.contains(&(TokenKind::Decorator, "@".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Operator, "(".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "@ [f][0]");
        assert!(
            kinds.contains(&(TokenKind::Decorator, "@".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "@lambda x: x");
        assert!(
            kinds.contains(&(TokenKind::Decorator, "@lambda".into())),
            "{kinds:?}"
        );
        // Invalid trailing dots still stay operators.
        let kinds = tokens_of(&lexer, "@foo.");
        assert!(
            kinds.contains(&(TokenKind::Operator, "@".into())),
            "{kinds:?}"
        );
        // Other valid expression forms still mark the leading `@`.
        for line in ["@...", "@0", "@-x", "@'x'"] {
            let kinds = tokens_of(&lexer, line);
            assert!(
                kinds.contains(&(TokenKind::Decorator, "@".into())),
                "{line}: {kinds:?}"
            );
        }
    }

    #[test]
    fn c_include_header_is_preprocessor() {
        let lexer = lexer("cpp");
        let kinds = tokens_of(&lexer, "#include <stdio.h>");
        assert_eq!(kinds[0], (TokenKind::Preprocessor, "#include".to_string()));
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Preprocessor && s == "<stdio.h>"),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "#include \"local.h\"");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Preprocessor && s == "\"local.h\""),
            "{kinds:?}"
        );
    }

    #[test]
    fn javascript_regex_literals() {
        let lexer = lexer("javascript");
        // A regex literal after `=` (a character class may contain `/`).
        let kinds = tokens_of(&lexer, "const re = /ab[/]c/gi;");
        assert!(
            kinds.contains(&(TokenKind::Regex, "/ab[/]c/gi".to_string())),
            "{kinds:?}"
        );
        // Division after a value is not a regex.
        let kinds = tokens_of(&lexer, "let x = a / b / c;");
        assert!(
            !kinds.iter().any(|(k, _)| *k == TokenKind::Regex),
            "{kinds:?}"
        );
        // A regex after `return` (keyword, not a value).
        let kinds = tokens_of(&lexer, "return /x/.test(s);");
        assert!(
            kinds.contains(&(TokenKind::Regex, "/x/".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn doc_comments() {
        // Rust `///` → CommentDoc
        let l = lexer("rust");
        let kinds = tokens_of(&l, "/// foo");
        assert!(
            kinds.iter().any(|(k, _)| *k == TokenKind::CommentDoc),
            "{kinds:?}"
        );
        // Python/Ruby `##` → CommentDoc
        let l2 = lexer("python");
        let kinds = tokens_of(&l2, "## bar");
        assert!(
            kinds.iter().any(|(k, _)| *k == TokenKind::CommentDoc),
            "{kinds:?}"
        );
        // C `/** */` → CommentDoc
        let l3 = lexer("cpp");
        let kinds = tokens_of(&l3, "/** doc */");
        assert!(
            kinds.iter().any(|(k, _)| *k == TokenKind::CommentDoc),
            "{kinds:?}"
        );
        // Regular `#` is still CommentLine.
        let kinds2 = tokens_of(&l2, "# not doc");
        assert!(
            kinds2.iter().any(|(k, _)| *k == TokenKind::CommentLine),
            "{kinds:?}"
        );
    }

    #[test]
    fn shebang_line_as_comment() {
        let l = lexer("python");
        let kinds = tokens_of(&l, "#!/usr/bin/env python3");
        assert!(
            kinds.iter().any(|(k, _)| *k == TokenKind::CommentLine),
            "{kinds:?}"
        );
        let l2 = lexer("bash");
        let kinds = tokens_of(&l2, "#!/bin/bash");
        assert!(
            kinds.iter().any(|(k, _)| *k == TokenKind::CommentLine),
            "{kinds:?}"
        );
    }

    #[test]
    fn number_digit_separators_and_udl() {
        let l = lexer("cpp");
        // C++14 digit separator
        let kinds = tokens_of(&l, "auto x = 1\'000\'000;");
        assert!(
            kinds.contains(&(TokenKind::Number, "1\'000\'000".to_string())),
            "{kinds:?}"
        );
        // UDL suffix on integer
        let kinds = tokens_of(&l, "auto y = 42_km;");
        assert!(
            kinds.contains(&(TokenKind::Number, "42_km".to_string())),
            "{kinds:?}"
        );
        // UDL suffix on string
        let kinds = tokens_of(&l, "auto s = \"hello\"_s;");
        assert!(
            kinds.contains(&(TokenKind::String, "\"hello\"_s".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn d_token_strings() {
        let lexer = lexer("d");
        let kinds = tokens_of(&lexer, r#"auto s = q"(foo)";"#);
        assert!(
            kinds.contains(&(TokenKind::String, "q\"(foo)\"".to_string())),
            "{kinds:?}"
        );
        // Bracket delimiters nest.
        let kinds = tokens_of(&lexer, r#"auto t = q"[a[b]c]";"#);
        assert!(
            kinds.contains(&(TokenKind::String, "q\"[a[b]c]\"".to_string())),
            "{kinds:?}"
        );
        // A non-bracket delimiter closes at the next occurrence.
        let kinds = tokens_of(&lexer, r#"auto u = q"/foo/";"#);
        assert!(
            kinds.contains(&(TokenKind::String, "q\"/foo/\"".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn ruby_embedded_doc_comments() {
        let lexer = lexer("ruby");
        let (tokens, state) = lexer.tokenize_line("=begin", LexState::default());
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(state.in_doc_comment);
        let (tokens, state) = lexer.tokenize_line("puts 1", state);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(state.in_doc_comment);
        let (tokens, state) = lexer.tokenize_line("=end", state);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(!state.in_doc_comment);
        // Code after `=end` is highlighted again.
        let (tokens, _) = lexer.tokenize_line("puts 2", state);
        assert!(!tokens.iter().all(|t| t.kind == TokenKind::Comment));
        // A word starting with `=begin` is not a block opener.
        let (_, state) = lexer.tokenize_line("=beginning", LexState::default());
        assert!(!state.in_doc_comment);
    }

    #[test]
    fn perl_pod_comments() {
        let lexer = lexer("perl");
        let (tokens, state) = lexer.tokenize_line("=pod", LexState::default());
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(state.in_doc_comment);
        let (tokens, state) = lexer.tokenize_line("=head1 NAME", state);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(state.in_doc_comment);
        let (tokens, state) = lexer.tokenize_line("=cut", state);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(!state.in_doc_comment);
        let (tokens, _) = lexer.tokenize_line("my $x = 1;", state);
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Keyword));
        // `=` in the middle of a line does not open POD.
        let (_, state) = lexer.tokenize_line("my $x = 1;", LexState::default());
        assert!(!state.in_doc_comment);
    }

    #[test]
    fn haskell_nested_block_comments() {
        let lexer = lexer("haskell");
        let kinds = tokens_of(&lexer, "x = 1 {- a {- b -} c -} y");
        assert!(
            kinds.contains(&(TokenKind::Comment, "{- a {- b -} c -}".to_string())),
            "{kinds:?}"
        );
        // Nesting depth carries across lines.
        let (_, state) = lexer.tokenize_line("{- a {- b", LexState::default());
        assert!(state.in_block_comment);
        assert_eq!(state.comment_depth, 2);
        let (tokens, state) = lexer.tokenize_line("c -}", state);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(state.in_block_comment);
        assert_eq!(state.comment_depth, 1);
        let (tokens, state) = lexer.tokenize_line("d -}", state);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(!state.in_block_comment);
        assert_eq!(state.comment_depth, 0);
    }

    #[test]
    fn d_nested_block_comments() {
        let lexer = lexer("d");
        let kinds = tokens_of(&lexer, "int x; /+ a /+ b +/ c +/ int y;");
        assert!(
            kinds.contains(&(TokenKind::Comment, "/+ a /+ b +/ c +/".to_string())),
            "{kinds:?}"
        );
        // C-style `/* */` comments still close at the first `*/`.
        let kinds = tokens_of(&lexer, "/* a /* b */ int y;");
        assert!(
            kinds.contains(&(TokenKind::Comment, "/* a /* b */".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn gdscript_and_nim_multiline_strings() {
        for name in ["gdscript", "nim"] {
            let lexer = lexer(name);
            let (_, state) = lexer.tokenize_line("var s = \"\"\"line1", LexState::default());
            assert!(state.in_triple, "{name}: triple string should carry over");
        }
    }

    #[test]
    fn d_backtick_and_raku_quote_literals() {
        let d = lexer("d");
        let kinds = tokens_of(&d, "auto s = `raw \\n string`;");
        assert!(
            kinds.contains(&(TokenKind::String, "`raw \\n string`".to_string())),
            "{kinds:?}"
        );
        let raku = lexer("raku");
        let kinds = tokens_of(&raku, "my $x = q{hi};");
        assert!(
            kinds.contains(&(TokenKind::String, "q{hi}".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn swift_multiline_and_raw_strings() {
        let lexer = lexer("swift");
        // A `"""` multi-line string carries over.
        let (_, state) = lexer.tokenize_line("let s = \"\"\"line1", LexState::default());
        assert!(state.in_triple);
        // A raw string may embed quotes: `#"a"b"#`.
        let kinds = tokens_of(&lexer, "let r = #\"a\"b\"#");
        assert!(
            kinds.contains(&(TokenKind::String, "#\"a\"b\"#".to_string())),
            "{kinds:?}"
        );
        // A multi-line raw string carries over.
        let (_, state) = lexer.tokenize_line("let t = #\"\"\"line1", LexState::default());
        assert_eq!(state.raw_hashes, Some(1));
        assert!(state.raw_triple);
        let (tokens, state) = lexer.tokenize_line("line2\"\"\"#", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert_eq!(state.raw_hashes, None);
    }

    #[test]
    fn rust_raw_strings() {
        let lexer = lexer("rust");
        let kinds = tokens_of(&lexer, "let s = r\"\\d+\";");
        assert!(
            kinds.contains(&(TokenKind::String, "r\"\\d+\"".to_string())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "let s = r#\"a\"b\"#;");
        assert!(
            kinds.contains(&(TokenKind::String, "r#\"a\"b\"#".to_string())),
            "{kinds:?}"
        );
        // A raw string may span lines.
        let (_, state) = lexer.tokenize_line("let s = r#\"line1", LexState::default());
        assert_eq!(state.raw_hashes, Some(1));
        let (tokens, state) = lexer.tokenize_line("line2\"#;", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert_eq!(state.raw_hashes, None);
    }

    #[test]
    fn go_backtick_raw_string() {
        let lexer = lexer("go");
        let kinds = tokens_of(&lexer, "s := `raw \\n string`");
        assert!(
            kinds.contains(&(TokenKind::String, "`raw \\n string`".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn csharp_raw_interpolated_string() {
        let lexer = lexer("cs");
        let kinds = tokens_of(&lexer, "var s = $\"\"\"hello\"\"\";");
        assert!(
            kinds.contains(&(TokenKind::String, "$\"\"\"hello\"\"\"".to_string())),
            "{kinds:?}"
        );
        // A raw string may span lines.
        let (tokens, state) = lexer.tokenize_line("var t = $\"\"\"line1", LexState::default());
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert!(state.in_triple);
        let (tokens, state) = lexer.tokenize_line("line2\"\"\";", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert!(!state.in_triple);
    }

    #[test]
    fn csharp_verbatim_multiline() {
        let lexer = lexer("cs");
        let (_, state) = lexer.tokenize_line("var s = @\"line1", LexState::default());
        assert!(state.in_verbatim, "verbatim string should carry over");
        let (tokens, state) = lexer.tokenize_line("line2\";", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert!(!state.in_verbatim, "closing quote ends the string");
    }

    #[test]
    fn perl_two_part_literals() {
        let lexer = lexer("perl");
        let kinds = tokens_of(&lexer, "$x =~ s/foo/bar/g;");
        assert!(
            kinds.contains(&(TokenKind::String, "s/foo/bar/".to_string())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "tr/a-z/A-Z/;");
        assert!(
            kinds.contains(&(TokenKind::String, "tr/a-z/A-Z/".to_string())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "s{a}{b}");
        assert!(
            kinds.contains(&(TokenKind::String, "s{a}{b}".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn rust_lifetimes_are_not_strings() {
        let lexer = lexer("rust");
        let kinds = tokens_of(&lexer, "fn f<'a>(x: &'a str) {}");
        assert!(
            kinds.contains(&(TokenKind::Lifetime, "'a".to_string())),
            "{kinds:?}"
        );
        assert!(
            !kinds
                .iter()
                .any(|(k, _)| *k == TokenKind::String || *k == TokenKind::Char),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "fn f<'static>(x: &'static str) {}");
        assert!(
            kinds.contains(&(TokenKind::Lifetime, "'static".to_string())),
            "{kinds:?}"
        );
        // A real character literal is still a `Char`.
        let kinds = tokens_of(&lexer, "let c = 'x';");
        assert!(
            kinds.contains(&(TokenKind::Char, "'x'".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn rust_macros_are_classified() {
        let lexer = lexer("rust");
        let kinds = tokens_of(&lexer, "println!(\"{}\", x);");
        assert!(
            kinds.contains(&(TokenKind::Macro, "println!".to_string())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "let v = vec![1, 2, 3];");
        assert!(
            kinds.contains(&(TokenKind::Macro, "vec!".to_string())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "macro_rules! m { () => {} }");
        assert!(
            kinds.contains(&(TokenKind::Macro, "macro_rules!".to_string())),
            "{kinds:?}"
        );
        // `!=` and a unary `!` are operators, not macros.
        let kinds = tokens_of(&lexer, "if a != b && !flag { x!(); }");
        assert!(
            !kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Macro && (s == "!" || s.contains("!="))),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Operator && s == "!="),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Operator && s == "!"),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Macro, "x!".to_string())),
            "{kinds:?}"
        );

        // `'_` is a lifetime, `'\n'` is a character literal.
        let kinds = tokens_of(&lexer, r"fn f<'a, '_>(x: &'a str) { let c = '\n'; }");
        assert!(
            kinds.contains(&(TokenKind::Lifetime, "'_".to_string())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Char, "'\\n'".to_string())),
            "{kinds:?}"
        );
        // Strings/comments containing `!` are not macros.
        let kinds = tokens_of(&lexer, "let s = \"x!\"; // y!");
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::Macro),
            "{kinds:?}"
        );

        // Raw identifiers are one identifier (not a `#` preprocessor token).
        let kinds = tokens_of(&lexer, "let r#match = 1;");
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| kind == &TokenKind::Preprocessor),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "r#foo!();");
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| matches!(kind, TokenKind::Preprocessor | TokenKind::Macro)),
            "{kinds:?}"
        );
    }

    #[test]
    fn ruby_percent_literals() {
        let lexer = lexer("ruby");
        let kinds = tokens_of(&lexer, "w = %w[a b c]");
        assert!(
            kinds.contains(&(TokenKind::String, "%w[a b c]".to_string())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "re = %r{ab}");
        assert!(
            kinds.contains(&(TokenKind::Regex, "%r{ab}".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn perl_quote_like_single_quote_delimiters_win_over_legacy_package_separator() {
        let perl = lexer("perl");
        for (line, expected_kind, expected_text) in [
            ("my $q = q'foo';", TokenKind::String, "q'foo'"),
            ("my $q = qq'hello';", TokenKind::String, "qq'hello'"),
            ("my $q = qw'foo bar';", TokenKind::String, "qw'foo bar'"),
            ("my $q = qr'foo';", TokenKind::Regex, "qr'foo'"),
            ("my $q = qx'ls';", TokenKind::String, "qx'ls'"),
            ("my $q = m'foo';", TokenKind::Regex, "m'foo'"),
            ("my $q = s'foo'bar';", TokenKind::String, "s'foo'bar'"),
            ("my $q = tr'a-z'A-Z';", TokenKind::String, "tr'a-z'A-Z'"),
            ("my $q = y'a-z'A-Z';", TokenKind::String, "y'a-z'A-Z'"),
        ] {
            let (tokens, state) = perl.tokenize_line(line, LexState::default());
            assert_eq!(state.in_string, None, "{line}");
            let kinds = token_texts(line, &tokens);
            assert!(
                kinds
                    .iter()
                    .any(|(k, t)| *k == expected_kind && t == expected_text),
                "{line}: {kinds:?}"
            );
        }
        // Legacy package separators on plain identifiers still work.
        assert_eq!(
            token_texts(
                "package Foo'Bar;",
                &perl
                    .tokenize_line("package Foo'Bar;", LexState::default())
                    .0
            ),
            vec![
                (TokenKind::Keyword, "package".to_string()),
                (TokenKind::Operator, ";".to_string()),
            ]
        );
        assert_eq!(
            perl.tokenize_line("package Foo'Bar;", LexState::default())
                .1
                .in_string,
            None
        );
        // A multi-line q'...' literal keeps its state.
        let (tokens, state) = perl.tokenize_line("my $q = q'line1", LexState::default());
        assert_eq!(
            token_texts("my $q = q'line1", &tokens),
            vec![
                (TokenKind::Keyword, "my".to_string()),
                (TokenKind::PerlScalar, "$q".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "q'line1".to_string()),
            ]
        );
        assert!(state.perl_quote.is_some());
        let (tokens, state) = perl.tokenize_line("line2';", state);
        assert_eq!(
            token_texts("line2';", &tokens),
            vec![
                (TokenKind::String, "line2'".to_string()),
                (TokenKind::Operator, ";".to_string()),
            ]
        );
        assert!(state.perl_quote.is_none());
    }

    #[test]
    fn perl_quote_like_literals() {
        let lexer = lexer("perl");
        let kinds = tokens_of(&lexer, "my $x = q{hello};");
        assert!(
            kinds.contains(&(TokenKind::String, "q{hello}".to_string())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "if ($s =~ m{foo}) { }");
        assert!(
            kinds.contains(&(TokenKind::Regex, "m{foo}".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn perl_variables_use_dedicated_styles() {
        let perl = lexer("perl");
        let kinds = tokens_of(&perl, "my ($scalar, @array, %hash, *glob) = @_;");
        for (kind, text) in [
            (TokenKind::PerlScalar, "$scalar"),
            (TokenKind::PerlArray, "@array"),
            (TokenKind::PerlHash, "%hash"),
            (TokenKind::PerlSymbolTable, "*glob"),
            (TokenKind::PerlArray, "@_"),
        ] {
            assert!(
                kinds.contains(&(kind, text.to_string())),
                "{text}: {kinds:?}"
            );
        }

        // Special variables, array last-index syntax, and package-qualified
        // identifiers follow the upstream LexPerl classification.
        let kinds = tokens_of(
            &perl,
            "my @special = ($_, @_, %ENV, $1, $?, $@, $!, $$, $&, $#array, $Foo::Bar);",
        );
        for (kind, text) in [
            (TokenKind::PerlScalar, "$_"),
            (TokenKind::PerlArray, "@_"),
            (TokenKind::PerlHash, "%ENV"),
            (TokenKind::PerlScalar, "$1"),
            (TokenKind::PerlScalar, "$?"),
            (TokenKind::PerlScalar, "$@"),
            (TokenKind::PerlScalar, "$!"),
            (TokenKind::PerlScalar, "$$"),
            (TokenKind::PerlScalar, "$&"),
            (TokenKind::PerlScalar, "$#array"),
            (TokenKind::PerlScalar, "$Foo::Bar"),
        ] {
            assert!(
                kinds.contains(&(kind, text.to_string())),
                "{text}: {kinds:?}"
            );
        }
        let kinds = tokens_of(
            &perl,
            "my ($Foo::Bar, @Baz::Qux, %Main::Hash, *STDOUT::Handle) = @_;",
        );
        for (kind, text) in [
            (TokenKind::PerlScalar, "$Foo::Bar"),
            (TokenKind::PerlArray, "@Baz::Qux"),
            (TokenKind::PerlHash, "%Main::Hash"),
            (TokenKind::PerlSymbolTable, "*STDOUT::Handle"),
        ] {
            assert!(
                kinds.contains(&(kind, text.to_string())),
                "{text}: {kinds:?}"
            );
        }

        // Bare sigils and `%` / `*` operators are not variables.
        let kinds = tokens_of(&perl, "my $ = 10 % 3 * 2;");
        assert!(
            kinds.contains(&(TokenKind::Operator, "$".to_string())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Operator, "%".to_string())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Operator, "*".to_string())),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(kind, _)| matches!(
                kind,
                TokenKind::PerlScalar
                    | TokenKind::PerlArray
                    | TokenKind::PerlHash
                    | TokenKind::PerlSymbolTable
            )),
            "{kinds:?}"
        );
        let kinds = tokens_of(&perl, "$a % $b");
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| matches!(kind, TokenKind::PerlHash | TokenKind::PerlSymbolTable)),
            "{kinds:?}"
        );
        // `%` / `*` immediately after a closing brace are operators.
        let kinds = tokens_of(&perl, "my $h = $x{$i}%$n;");
        assert!(
            kinds.contains(&(TokenKind::Operator, "%".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::PerlScalar, "$n".into())),
            "{kinds:?}"
        );
        assert!(
            !kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::PerlHash && text == "%$n"),
            "{kinds:?}"
        );
        let kinds = tokens_of(&perl, "my $a = $h{k}*$n;");
        assert!(
            kinds.contains(&(TokenKind::Operator, "*".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::PerlScalar, "$n".into())),
            "{kinds:?}"
        );
        // Array dereference sigil is styled like `${...}` / `%{...}`.
        let kinds = tokens_of(&perl, "my @x = @{$ref};");
        assert!(
            kinds.contains(&(TokenKind::PerlArray, "@".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Operator, "{".into())),
            "{kinds:?}"
        );

        let table = crate::style::StyleTable::embedded();
        let perl_styles = table.lexer("perl").expect("perl styles");
        for (kind, name, color) in [
            (TokenKind::PerlScalar, "SCALAR", 0xFF8000),
            (TokenKind::PerlArray, "ARRAY", 0xCF34CF),
            (TokenKind::PerlHash, "HASH", 0x8080C0),
            (TokenKind::PerlSymbolTable, "SYMBOL TABLE", 0xFF0000),
        ] {
            let style = perl_styles.style_for_kind(kind).expect("perl style");
            assert_eq!(style.name, name, "{kind:?}");
            assert_eq!(style.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn perl_legacy_package_separator_variables() {
        let perl = lexer("perl");
        let kinds = tokens_of(
            &perl,
            "my ($Foo'Bar, @Foo'Bar, %Foo'Bar, *Foo'Bar, $Foo'Bar'Baz, $Foo::Bar'Baz) = @_;",
        );
        for (kind, text) in [
            (TokenKind::PerlScalar, "$Foo'Bar"),
            (TokenKind::PerlArray, "@Foo'Bar"),
            (TokenKind::PerlHash, "%Foo'Bar"),
            (TokenKind::PerlSymbolTable, "*Foo'Bar"),
            (TokenKind::PerlScalar, "$Foo'Bar'Baz"),
            (TokenKind::PerlScalar, "$Foo::Bar'Baz"),
        ] {
            assert!(
                kinds.contains(&(kind, text.to_string())),
                "{text}: {kinds:?}"
            );
        }

        // Combined with array last-index, dereference, and leading package
        // separator forms.
        let kinds = tokens_of(
            &perl,
            "my @x = ($#Foo'Bar, @$Foo'Bar, %$Foo::Bar'Baz, *$Main'Glob);",
        );
        for (kind, text) in [
            (TokenKind::PerlScalar, "$#Foo'Bar"),
            (TokenKind::PerlArray, "@$Foo'Bar"),
            (TokenKind::PerlHash, "%$Foo::Bar'Baz"),
            (TokenKind::PerlSymbolTable, "*$Main'Glob"),
        ] {
            assert!(
                kinds.contains(&(kind, text.to_string())),
                "{text}: {kinds:?}"
            );
        }

        // A standalone trailing quote is not part of the variable name.
        let kinds = tokens_of(&perl, "my $x' = 1;");
        assert!(
            kinds.contains(&(TokenKind::PerlScalar, "$x".to_string())),
            "{kinds:?}"
        );
        assert!(
            !kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::PerlScalar && text == "$x'"),
            "{kinds:?}"
        );
        let kinds = tokens_of(&perl, "$x = 'str';");
        assert!(
            kinds.contains(&(TokenKind::PerlScalar, "$x".to_string())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::String, "'str'".to_string())),
            "{kinds:?}"
        );

        // Bare package names and qualified identifiers consume the legacy
        // separator too, so no unclosed string state leaks to the next line.
        for line in ["package Foo'Bar;", "use Foo'Bar;", "my $x = Foo'Bar;"] {
            let (tokens, state) = perl.tokenize_line(line, LexState::default());
            assert_eq!(state.in_string, None, "{line}");
            let kinds = token_texts(line, &tokens);
            assert!(
                !kinds
                    .iter()
                    .any(|(kind, text)| *kind == TokenKind::String && text.starts_with('\'')),
                "{line}: {kinds:?}"
            );
        }
        let (tokens, state) = perl.tokenize_line("my $x' = 1;", LexState::default());
        assert_eq!(
            state.in_string,
            Some('\''),
            "trailing quote still opens a string"
        );
        let kinds = token_texts("my $x' = 1;", &tokens);
        assert!(kinds.contains(&(TokenKind::PerlScalar, "$x".to_string())));

        // The special `$'` scalar remains a single two-character variable.
        let kinds = tokens_of(&perl, "my @s = ($', $x);");
        assert!(
            kinds.contains(&(TokenKind::PerlScalar, "$'".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn perl_variables_not_highlighted_in_literals() {
        let perl = lexer("perl");
        let is_perl_var = |kind: TokenKind| {
            matches!(
                kind,
                TokenKind::PerlScalar
                    | TokenKind::PerlArray
                    | TokenKind::PerlHash
                    | TokenKind::PerlSymbolTable
            )
        };
        let perl_vars = |line: &str| -> Vec<(TokenKind, String)> {
            tokens_of(&perl, line)
                .into_iter()
                .filter(|(kind, _)| is_perl_var(*kind))
                .collect()
        };

        // Comments, strings, quote-like literals, regexes, heredocs, and POD.
        assert!(perl_vars("# $notvar @notarray %nothash *notglob").is_empty());
        assert!(perl_vars("'$notvar @notarray'").is_empty());
        assert!(perl_vars("\"$notvar @notarray %nothash *notglob\"").is_empty());
        assert_eq!(
            perl_vars("my $q = q{$notvar @array};"),
            vec![(TokenKind::PerlScalar, "$q".to_string())]
        );
        assert_eq!(
            perl_vars("my $qq = qq{hello $notvar};"),
            vec![(TokenKind::PerlScalar, "$qq".to_string())]
        );
        assert_eq!(
            perl_vars("$x =~ s/foo/$bar/g;"),
            vec![(TokenKind::PerlScalar, "$x".to_string())]
        );
        assert_eq!(
            perl_vars("my $re = /$notvar\\d+/;"),
            vec![(TokenKind::PerlScalar, "$re".to_string())]
        );
        assert_eq!(
            perl_vars("my $m = m{$notvar};"),
            vec![(TokenKind::PerlScalar, "$m".to_string())]
        );

        let (tokens, state) = perl.tokenize_line("my $x = <<'EOF';", LexState::default());
        assert!(state.heredoc.is_active());
        let vars: Vec<String> = token_texts("my $x = <<'EOF';", &tokens)
            .into_iter()
            .filter(|(kind, _)| is_perl_var(*kind))
            .map(|(_, text)| text)
            .collect();
        assert_eq!(vars, vec!["$x".to_string()]);
        let body = "body $notvar @notarray %nothash";
        let (tokens, state) = perl.tokenize_line(body, state);
        assert!(
            tokens.iter().all(|token| !is_perl_var(token.kind)),
            "{tokens:?}"
        );
        assert_eq!(
            token_texts(body, &tokens),
            vec![(TokenKind::String, body.to_string())]
        );
        let (tokens, state) = perl.tokenize_line("EOF", state);
        assert!(
            tokens.iter().all(|token| !is_perl_var(token.kind)),
            "{tokens:?}"
        );
        assert!(!state.heredoc.is_active());

        let (tokens, state) = perl.tokenize_line("=pod", LexState::default());
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(state.in_doc_comment);
        let (tokens, state) = perl.tokenize_line("my $notvar = @notarray;", state);
        assert!(
            tokens.iter().all(|token| !is_perl_var(token.kind)),
            "{tokens:?}"
        );
        let (tokens, state) = perl.tokenize_line("=cut", state);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(!state.in_doc_comment);
        let kinds = tokens_of(&perl, "my $y = 1;");
        assert!(kinds.contains(&(TokenKind::PerlScalar, "$y".to_string())));
    }

    #[test]
    fn perl_interpolated_variables_in_strings_and_backticks() {
        let perl = lexer("perl");
        let is_interpolated = |kind: TokenKind| {
            matches!(
                kind,
                TokenKind::PerlVarInString
                    | TokenKind::PerlVarInBackticks
                    | TokenKind::PerlVarInHeredocDoubleQuote
                    | TokenKind::PerlVarInHeredocBacktick
                    | TokenKind::PerlVarInStringQq
                    | TokenKind::PerlVarInStringQx
                    | TokenKind::PerlVarInStringQr
                    | TokenKind::PerlVarInRegex
                    | TokenKind::PerlVarInRegexSubstitution
            )
        };
        let vars = |line: &str| -> Vec<(TokenKind, String)> {
            tokens_of(&perl, line)
                .into_iter()
                .filter(|(kind, _)| is_interpolated(*kind))
                .collect()
        };

        assert_eq!(
            vars(r#"my $s = "hello $name and @items and $1 $? $_ ${braced} $#array @$ref $^W";"#),
            vec![
                (TokenKind::PerlVarInString, "$name".to_string()),
                (TokenKind::PerlVarInString, "@items".to_string()),
                (TokenKind::PerlVarInString, "$1".to_string()),
                (TokenKind::PerlVarInString, "$?".to_string()),
                (TokenKind::PerlVarInString, "$_".to_string()),
                (TokenKind::PerlVarInString, "${braced}".to_string()),
                (TokenKind::PerlVarInString, "$#array".to_string()),
                (TokenKind::PerlVarInString, "@$ref".to_string()),
                (TokenKind::PerlVarInString, "$^W".to_string()),
            ]
        );
        // `%hash` and `*glob` are not interpolated in double-quoted strings.
        assert_eq!(
            vars(r#"my $s = "%nothash *notglob";"#),
            Vec::<(TokenKind, String)>::new()
        );
        // Escapes: `\$` is literal, `\\$` interpolates.
        assert_eq!(
            vars(r#"my $s = "cost \$notvar and $real";"#),
            vec![(TokenKind::PerlVarInString, "$real".to_string())]
        );
        assert_eq!(
            vars(r#"my $s = "\\$real";"#),
            vec![(TokenKind::PerlVarInString, "$real".to_string())]
        );
        // A trailing sigil before the closing quote is not a variable.
        assert_eq!(
            vars(r#"my $s = "trailing $";"#),
            Vec::<(TokenKind, String)>::new()
        );
        // Single-quoted strings are not interpolated.
        assert_eq!(
            vars(r#"my $s = 'single $notvar @nope';"#),
            Vec::<(TokenKind, String)>::new()
        );
        // Multiline double-quoted strings keep interpolating.
        let line1 = r#"my $s = "hello $name"#;
        let (tokens, state) = perl.tokenize_line(line1, LexState::default());
        assert_eq!(state.in_string, Some('"'));
        assert!(
            token_texts(line1, &tokens)
                .contains(&(TokenKind::PerlVarInString, "$name".to_string()))
        );
        let line2 = r#"and @more";"#;
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert_eq!(state.in_string, None);
        assert!(
            token_texts(line2, &tokens)
                .contains(&(TokenKind::PerlVarInString, "@more".to_string()))
        );

        // Backticks use VAR IN BACKTICKS.
        assert_eq!(
            vars(r#"my $out = `echo $dir $1`;"#),
            vec![
                (TokenKind::PerlVarInBackticks, "$dir".to_string()),
                (TokenKind::PerlVarInBackticks, "$1".to_string()),
            ]
        );
        assert_eq!(
            vars(r#"my $out = `echo \$notvar`;"#),
            Vec::<(TokenKind, String)>::new()
        );
    }

    #[test]
    fn perl_interpolated_variables_in_heredocs() {
        let perl = lexer("perl");
        let is_interpolated = |kind: TokenKind| {
            matches!(
                kind,
                TokenKind::PerlVarInString
                    | TokenKind::PerlVarInBackticks
                    | TokenKind::PerlVarInHeredocDoubleQuote
                    | TokenKind::PerlVarInHeredocBacktick
                    | TokenKind::PerlVarInStringQq
                    | TokenKind::PerlVarInStringQx
                    | TokenKind::PerlVarInStringQr
                    | TokenKind::PerlVarInRegex
                    | TokenKind::PerlVarInRegexSubstitution
            )
        };

        // Unquoted and double-quoted heredocs interpolate.
        for opener in [r#"my $x = <<EOF;"#, r#"my $x = <<"EOF";"#] {
            let (_, state) = perl.tokenize_line(opener, LexState::default());
            assert!(state.heredoc.is_active(), "{opener}");
            let body = r#"hello $name and @items and $1 and %nothash"#;
            let (tokens, state) = perl.tokenize_line(body, state);
            assert_eq!(
                token_texts(body, &tokens),
                vec![
                    (TokenKind::String, "hello ".to_string()),
                    (TokenKind::PerlVarInHeredocDoubleQuote, "$name".to_string()),
                    (TokenKind::String, " and ".to_string()),
                    (TokenKind::PerlVarInHeredocDoubleQuote, "@items".to_string()),
                    (TokenKind::String, " and ".to_string()),
                    (TokenKind::PerlVarInHeredocDoubleQuote, "$1".to_string()),
                    (TokenKind::String, " and %nothash".to_string()),
                ],
                "{body}"
            );
            let (_, state) = perl.tokenize_line("EOF", state);
            assert!(!state.heredoc.is_active());
        }

        // Backtick heredocs use VAR IN HEREDOC BACKTICK.
        let (_, state) = perl.tokenize_line(r#"my $x = <<`EOF`;"#, LexState::default());
        assert!(state.heredoc.is_active());
        let body = r#"out $file"#;
        let (tokens, state) = perl.tokenize_line(body, state);
        assert_eq!(
            token_texts(body, &tokens),
            vec![
                (TokenKind::String, "out ".to_string()),
                (TokenKind::PerlVarInHeredocBacktick, "$file".to_string()),
            ]
        );
        let (_, state) = perl.tokenize_line("EOF", state);
        assert!(!state.heredoc.is_active());

        // Single-quoted heredocs are not interpolated.
        let (_, state) = perl.tokenize_line(r#"my $x = <<'EOF';"#, LexState::default());
        assert!(state.heredoc.is_active());
        let body = r#"body $notvar @notarray %nothash"#;
        let (tokens, state) = perl.tokenize_line(body, state);
        assert_eq!(
            token_texts(body, &tokens),
            vec![(TokenKind::String, body.to_string())]
        );
        assert!(
            tokens.iter().all(|token| !is_interpolated(token.kind)),
            "{tokens:?}"
        );
        let (_, state) = perl.tokenize_line("EOF", state);
        assert!(!state.heredoc.is_active());
    }

    #[test]
    fn perl_quote_like_interpolated_variables() {
        let perl = lexer("perl");
        let is_interpolated = |kind: TokenKind| {
            matches!(
                kind,
                TokenKind::PerlVarInString
                    | TokenKind::PerlVarInBackticks
                    | TokenKind::PerlVarInHeredocDoubleQuote
                    | TokenKind::PerlVarInHeredocBacktick
                    | TokenKind::PerlVarInStringQq
                    | TokenKind::PerlVarInStringQx
                    | TokenKind::PerlVarInStringQr
                    | TokenKind::PerlVarInRegex
                    | TokenKind::PerlVarInRegexSubstitution
            )
        };
        let vars = |line: &str| -> Vec<(TokenKind, String)> {
            tokens_of(&perl, line)
                .into_iter()
                .filter(|(kind, _)| is_interpolated(*kind))
                .collect()
        };

        // Non-interpolating quote-like literals.
        assert_eq!(vars("my $q = q{hi $name};"), Vec::new());
        assert_eq!(vars("my $qw = qw($name @items);"), Vec::new());
        assert_eq!(vars("my $tr = tr/a-z/$foo/;"), Vec::new());
        // `qq` and `qx` interpolate.
        assert_eq!(
            vars("my $qq = qq{hi $name @vals};"),
            vec![
                (TokenKind::PerlVarInStringQq, "$name".to_string()),
                (TokenKind::PerlVarInStringQq, "@vals".to_string()),
            ]
        );
        assert_eq!(
            vars(r#"my $qq = qq{hi \$notvar $name};"#),
            vec![(TokenKind::PerlVarInStringQq, "$name".to_string())]
        );
        assert_eq!(
            vars("my $qx = qx{ls $dir $1};"),
            vec![
                (TokenKind::PerlVarInStringQx, "$dir".to_string()),
                (TokenKind::PerlVarInStringQx, "$1".to_string()),
            ]
        );
        assert_eq!(
            vars(r#"my $qr = qr/^$prefix\d+$/;"#),
            vec![(TokenKind::PerlVarInStringQr, "$prefix".to_string())]
        );
        assert_eq!(vars("my $qr = qr'^$notvar';"), Vec::new());
        // Regex match interpolation, including `$` at the end staying literal.
        assert_eq!(
            vars(r#"my $m = m{^$prefix\d+$};"#),
            vec![(TokenKind::PerlVarInRegex, "$prefix".to_string())]
        );
        assert_eq!(
            vars(r#"my $re = /^$prefix\d+$/;"#),
            vec![(TokenKind::PerlVarInRegex, "$prefix".to_string())]
        );
        assert_eq!(vars(r#"my $re = /foo$/;"#), Vec::new());
        // Substitution patterns and replacements interpolate.
        assert_eq!(
            vars(r#"$x =~ s/$pat/$rep/g;"#),
            vec![
                (TokenKind::PerlVarInRegexSubstitution, "$pat".to_string()),
                (TokenKind::PerlVarInRegexSubstitution, "$rep".to_string()),
            ]
        );
        assert_eq!(
            vars(r#"my $x = s{foo}{$bar};"#),
            vec![(TokenKind::PerlVarInRegexSubstitution, "$bar".to_string())]
        );
        // Variable-free substitutions stay one token.
        let kinds = tokens_of(&perl, "s{a}{b}");
        assert!(
            kinds.contains(&(TokenKind::String, "s{a}{b}".to_string())),
            "{kinds:?}"
        );
        // Escaped delimiters do not close a quote-like literal early.
        assert_eq!(
            vars(r#"my $qq = qq{a \} $name};"#),
            vec![(TokenKind::PerlVarInStringQq, "$name".to_string())]
        );
    }

    #[test]
    fn perl_multiline_quote_like_literals_keep_state() {
        let perl = lexer("perl");
        for (word, kind) in [
            ("q", TokenKind::String),
            ("qq", TokenKind::String),
            ("qw", TokenKind::String),
            ("qr", TokenKind::Regex),
            ("qx", TokenKind::String),
            ("m", TokenKind::Regex),
        ] {
            let line1 = format!("my $x = {word}{{line1");
            let (tokens, state) = perl.tokenize_line(&line1, LexState::default());
            assert!(state.perl_quote.is_some(), "{word}: {state:?}");
            assert!(
                token_texts(&line1, &tokens).contains(&(kind, format!("{word}{{line1"))),
                "{word}: {tokens:?}"
            );
            let line2 = "line2};";
            let (tokens, state) = perl.tokenize_line(line2, state);
            assert!(state.perl_quote.is_none(), "{word}: {state:?}");
            let texts = token_texts(line2, &tokens);
            assert!(
                texts.contains(&(kind, "line2}".to_string())),
                "{word}: {texts:?}"
            );
            assert!(
                texts.contains(&(TokenKind::Operator, ";".to_string())),
                "{word}: {texts:?}"
            );
        }
    }

    #[test]
    fn perl_multiline_quote_like_nesting_escapes_and_interpolation() {
        let perl = lexer("perl");
        // Bracket nesting spans lines; interpolation splits continuation lines.
        let (tokens, state) = perl.tokenize_line("my $s = qq{outer {", LexState::default());
        assert!(state.perl_quote.is_some());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::String));
        let line2 = "inner $name }";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(
            state.perl_quote.is_some(),
            "nested open brace keeps literal open"
        );
        assert_eq!(
            token_texts(line2, &tokens),
            vec![
                (TokenKind::String, "inner ".to_string()),
                (TokenKind::PerlVarInStringQq, "$name".to_string()),
                (TokenKind::String, " }".to_string()),
            ]
        );
        let line3 = "end} tail;";
        let (tokens, state) = perl.tokenize_line(line3, state);
        assert!(state.perl_quote.is_none());
        let texts = token_texts(line3, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "end}".to_string())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Operator, ";".to_string())),
            "{texts:?}"
        );

        // Escaped delimiters do not close or open nested delimiters.
        let (_, state) = perl.tokenize_line(r"my $s = qq{hello \}", LexState::default());
        assert!(state.perl_quote.is_some());
        let line = "world} tail;";
        let (tokens, state) = perl.tokenize_line(line, state);
        assert!(state.perl_quote.is_none());
        assert!(
            token_texts(line, &tokens).contains(&(TokenKind::String, "world}".to_string())),
            "{tokens:?}"
        );
        let (_, state) = perl.tokenize_line(r"my $s = q{a \{", LexState::default());
        assert!(state.perl_quote.is_some());
        let line = "b} tail;";
        let (tokens, state) = perl.tokenize_line(line, state);
        assert!(
            state.perl_quote.is_none(),
            "escaped open brace does not nest"
        );
        assert!(
            token_texts(line, &tokens).contains(&(TokenKind::String, "b}".to_string())),
            "{tokens:?}"
        );

        // Non-interpolating forms keep the text literal on continuation lines.
        let (_, state) = perl.tokenize_line("my $q = q{literal $x", LexState::default());
        assert!(state.perl_quote.is_some());
        let line = "still $y and @z};";
        let (tokens, state) = perl.tokenize_line(line, state);
        assert!(state.perl_quote.is_none());
        let texts = token_texts(line, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "still $y and @z}".to_string())),
            "{texts:?}"
        );
        assert!(
            texts.iter().all(|(kind, _)| !matches!(
                kind,
                TokenKind::PerlVarInString | TokenKind::PerlScalar | TokenKind::PerlArray
            )),
            "{texts:?}"
        );
    }

    #[test]
    fn perl_multiline_two_part_quote_like_literals() {
        let perl = lexer("perl");
        // Same delimiter: the first part closes at end of line and the
        // replacement continues on the next line.
        let line1 = "$x =~ s/foo/";
        let (tokens, state) = perl.tokenize_line(line1, LexState::default());
        assert!(state.perl_quote.is_some());
        assert!(
            token_texts(line1, &tokens).contains(&(TokenKind::String, "s/foo/".to_string())),
            "{tokens:?}"
        );
        let line2 = "bar/g;";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_none());
        let texts = token_texts(line2, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "bar/".to_string())),
            "{texts:?}"
        );

        // Bracketed first part closed at end of line: the second delimiter
        // is taken from the next line.
        let line1 = "$x =~ s{foo}";
        let (tokens, state) = perl.tokenize_line(line1, LexState::default());
        assert!(state.perl_quote.is_some());
        assert!(
            token_texts(line1, &tokens).contains(&(TokenKind::String, "s{foo}".to_string())),
            "{tokens:?}"
        );
        let line2 = "{bar}g;";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_none());
        assert!(
            token_texts(line2, &tokens).contains(&(TokenKind::String, "{bar}".to_string())),
            "{tokens:?}"
        );

        // Both parts span multiple lines.
        let (_, state) = perl.tokenize_line("my $x = s{first", LexState::default());
        assert!(state.perl_quote.is_some());
        let line2 = "part}";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_some(), "awaiting second delimiter");
        assert!(
            token_texts(line2, &tokens).contains(&(TokenKind::String, "part}".to_string())),
            "{tokens:?}"
        );
        let line3 = "{second";
        let (tokens, state) = perl.tokenize_line(line3, state);
        assert!(state.perl_quote.is_some());
        assert!(
            token_texts(line3, &tokens).contains(&(TokenKind::String, "{second".to_string())),
            "{tokens:?}"
        );
        let line4 = "part};";
        let (tokens, state) = perl.tokenize_line(line4, state);
        assert!(state.perl_quote.is_none());
        let texts = token_texts(line4, &tokens);
        assert!(
            texts.contains(&(TokenKind::String, "part}".to_string())),
            "{texts:?}"
        );

        // Substitution patterns and replacements interpolate across lines.
        let sub_vars = |line: &str, tokens: &[Token]| -> Vec<(TokenKind, String)> {
            token_texts(line, tokens)
                .into_iter()
                .filter(|(kind, _)| *kind == TokenKind::PerlVarInRegexSubstitution)
                .collect()
        };
        let line1 = "$x =~ s/$pat/";
        let (tokens, state) = perl.tokenize_line(line1, LexState::default());
        assert!(state.perl_quote.is_some());
        assert_eq!(
            sub_vars(line1, &tokens),
            vec![(TokenKind::PerlVarInRegexSubstitution, "$pat".to_string())]
        );
        let line2 = "$rep/g;";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_none());
        assert_eq!(
            sub_vars(line2, &tokens),
            vec![(TokenKind::PerlVarInRegexSubstitution, "$rep".to_string())]
        );

        // tr / y do not interpolate and also continue across lines.
        for op in ["tr", "y"] {
            let line1 = format!("{op}/a-z/");
            let (tokens, state) = perl.tokenize_line(&line1, LexState::default());
            assert!(state.perl_quote.is_some(), "{op}: {state:?}");
            assert!(
                token_texts(&line1, &tokens).contains(&(TokenKind::String, format!("{op}/a-z/"))),
                "{op}: {tokens:?}"
            );
            let line2 = "A-Z/;";
            let (tokens, state) = perl.tokenize_line(line2, state);
            assert!(state.perl_quote.is_none(), "{op}: {state:?}");
            let texts = token_texts(line2, &tokens);
            assert!(
                texts.contains(&(TokenKind::String, "A-Z/".to_string())),
                "{op}: {texts:?}"
            );
            assert!(
                texts
                    .iter()
                    .all(|(kind, _)| *kind != TokenKind::PerlVarInRegexSubstitution),
                "{op}: {texts:?}"
            );
        }
    }

    #[test]
    fn perl_two_part_literal_comments_between_delimiters() {
        let perl = lexer("perl");
        for op in ["s", "tr", "y"] {
            // Same-line comment after the first part; second part on next line.
            let line1 = format!("$x =~ {op}{{foo}} # note");
            let (tokens, state) = perl.tokenize_line(&line1, LexState::default());
            assert!(state.perl_quote.is_some(), "{op}: {state:?}");
            let texts = token_texts(&line1, &tokens);
            assert!(
                texts.contains(&(TokenKind::String, format!("{op}{{foo}}"))),
                "{op}: {texts:?}"
            );
            assert!(
                texts.contains(&(TokenKind::CommentLine, "# note".to_string())),
                "{op}: {texts:?}"
            );
            let line2 = "{bar};";
            let (tokens, state) = perl.tokenize_line(line2, state);
            assert!(state.perl_quote.is_none(), "{op}: {state:?}");
            let texts = token_texts(line2, &tokens);
            assert!(
                texts.contains(&(TokenKind::String, "{bar}".to_string())),
                "{op}: {texts:?}"
            );
            assert!(
                texts.contains(&(TokenKind::Operator, ";".to_string())),
                "{op}: {texts:?}"
            );

            // Comment-only and blank lines between the two parts stay in the
            // awaiting-second-delimiter state.
            let line1 = format!("{op}{{foo}}");
            let (_, state) = perl.tokenize_line(&line1, LexState::default());
            assert!(state.perl_quote.is_some(), "{op}: {state:?}");
            let comment1 = "# first comment";
            let (tokens, state) = perl.tokenize_line(comment1, state);
            assert_eq!(
                token_texts(comment1, &tokens),
                vec![(TokenKind::CommentLine, comment1.to_string())],
                "{op}"
            );
            assert!(state.perl_quote.is_some(), "{op}: {state:?}");
            let (tokens, state) = perl.tokenize_line("   ", state);
            assert!(tokens.is_empty(), "{op}: {tokens:?}");
            assert!(state.perl_quote.is_some(), "{op}: {state:?}");
            let comment2 = "  # second comment";
            let (tokens, state) = perl.tokenize_line(comment2, state);
            assert_eq!(
                token_texts(comment2, &tokens),
                vec![(TokenKind::CommentLine, "# second comment".to_string())],
                "{op}"
            );
            assert!(state.perl_quote.is_some(), "{op}: {state:?}");
            let line2 = "{bar}";
            let (tokens, state) = perl.tokenize_line(line2, state);
            assert!(state.perl_quote.is_none(), "{op}: {state:?}");
            assert_eq!(
                token_texts(line2, &tokens),
                vec![(TokenKind::String, "{bar}".to_string())],
                "{op}"
            );
        }

        // Comments between multiline parts preserve interpolation in the
        // second part.
        let line1 = "my $x = s{first";
        let (_, state) = perl.tokenize_line(line1, LexState::default());
        assert!(state.perl_quote.is_some());
        let line2 = "part} # comment";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_some());
        assert_eq!(
            token_texts(line2, &tokens),
            vec![
                (TokenKind::String, "part}".to_string()),
                (TokenKind::CommentLine, "# comment".to_string()),
            ]
        );
        let line3 = "{$replacement}";
        let (tokens, state) = perl.tokenize_line(line3, state);
        assert!(state.perl_quote.is_none());
        assert_eq!(
            token_texts(line3, &tokens),
            vec![
                (TokenKind::String, "{".to_string()),
                (
                    TokenKind::PerlVarInRegexSubstitution,
                    "$replacement".to_string()
                ),
                (TokenKind::String, "}".to_string()),
            ]
        );

        // `#` without preceding whitespace is the second delimiter, matching
        // Perl and upstream LexPerl (`s{foo}#bar#`).
        let line = "s{foo}#bar#";
        let (tokens, state) = perl.tokenize_line(line, LexState::default());
        assert!(state.perl_quote.is_none());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::String, "s{foo}#bar#".to_string())]
        );

        // With an unpaired delimiter, `#` after the first part is replacement
        // text, not a comment (`s/foo/ # note` continues as the replacement).
        let line1 = "s/foo/ # note";
        let (tokens, state) = perl.tokenize_line(line1, LexState::default());
        assert!(state.perl_quote.is_some());
        assert_eq!(
            token_texts(line1, &tokens),
            vec![(TokenKind::String, "s/foo/ # note".to_string())]
        );
        let line2 = "bar/;";
        let (tokens, state) = perl.tokenize_line(line2, state);
        assert!(state.perl_quote.is_none());
        assert!(
            token_texts(line2, &tokens).contains(&(TokenKind::String, "bar/".to_string())),
            "{tokens:?}"
        );
    }

    #[test]
    fn perl_multiple_heredocs_on_same_line_process_in_order() {
        let perl = lexer("perl");
        let line = "my ($a, $b) = (<<A, <<B);";
        let (tokens, state) = perl.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        for opener in ["<<A", "<<B"] {
            assert!(
                texts.contains(&(TokenKind::Operator, opener.to_string())),
                "{opener}: {texts:?}"
            );
        }
        assert!(state.heredoc.is_active());
        assert!(!state.perl_heredoc_queue.is_empty());
        assert!(state.bash_heredoc_queue.is_empty());

        let body_a = "first $x";
        let (tokens, state) = perl.tokenize_line(body_a, state);
        assert_eq!(
            token_texts(body_a, &tokens),
            vec![
                (TokenKind::String, "first ".to_string()),
                (TokenKind::PerlVarInHeredocDoubleQuote, "$x".to_string()),
            ]
        );
        assert!(state.heredoc.is_active());
        assert!(!state.perl_heredoc_queue.is_empty());

        let (tokens, state) = perl.tokenize_line("A", state);
        assert_eq!(
            token_texts("A", &tokens),
            vec![(TokenKind::String, "A".to_string())]
        );
        assert!(state.heredoc.is_active(), "B is promoted");
        assert!(state.perl_heredoc_queue.is_empty());

        let body_b = "second $y";
        let (tokens, state) = perl.tokenize_line(body_b, state);
        assert_eq!(
            token_texts(body_b, &tokens),
            vec![
                (TokenKind::String, "second ".to_string()),
                (TokenKind::PerlVarInHeredocDoubleQuote, "$y".to_string()),
            ]
        );
        let (tokens, state) = perl.tokenize_line("B", state);
        assert_eq!(
            token_texts("B", &tokens),
            vec![(TokenKind::String, "B".to_string())]
        );
        assert!(!state.heredoc.is_active());
        assert!(state.perl_heredoc_queue.is_empty());
        assert_eq!(state, LexState::default());

        // Quoted and backtick styles are preserved per queued heredoc.
        let line = r#"print <<A, <<'B', <<`C`;"#;
        let (_, state) = perl.tokenize_line(line, LexState::default());
        assert!(state.heredoc.is_active());
        assert!(!state.perl_heredoc_queue.is_empty());
        let body_a = "alpha $a";
        let (tokens, state) = perl.tokenize_line(body_a, state);
        assert_eq!(
            token_texts(body_a, &tokens),
            vec![
                (TokenKind::String, "alpha ".to_string()),
                (TokenKind::PerlVarInHeredocDoubleQuote, "$a".to_string()),
            ]
        );
        let (_, state) = perl.tokenize_line("A", state);
        assert!(state.heredoc.is_active(), "single-quoted B is promoted");
        assert!(!state.perl_heredoc_queue.is_empty());

        let body_b = "beta $b";
        let (tokens, state) = perl.tokenize_line(body_b, state);
        assert_eq!(
            token_texts(body_b, &tokens),
            vec![(TokenKind::String, body_b.to_string())]
        );
        assert!(
            tokens
                .iter()
                .all(|token| !matches!(token.kind, TokenKind::PerlVarInHeredocDoubleQuote)),
            "{tokens:?}"
        );
        let (_, state) = perl.tokenize_line("B", state);
        assert!(state.heredoc.is_active(), "backtick C is promoted");
        assert!(state.perl_heredoc_queue.is_empty());

        let body_c = "gamma $c";
        let (tokens, state) = perl.tokenize_line(body_c, state);
        assert_eq!(
            token_texts(body_c, &tokens),
            vec![
                (TokenKind::String, "gamma ".to_string()),
                (TokenKind::PerlVarInHeredocBacktick, "$c".to_string()),
            ]
        );
        let (tokens, state) = perl.tokenize_line("C", state);
        assert_eq!(
            token_texts("C", &tokens),
            vec![(TokenKind::String, "C".to_string())]
        );
        assert!(!state.heredoc.is_active());
        assert!(state.perl_heredoc_queue.is_empty());
        assert_eq!(state, LexState::default());

        // A single heredoc still uses the active state without queueing.
        let (_, state) = perl.tokenize_line("my $x = <<'EOF';", LexState::default());
        assert!(state.heredoc.is_active());
        assert!(state.perl_heredoc_queue.is_empty());
        let (_, state) = perl.tokenize_line("EOF", state);
        assert!(!state.heredoc.is_active());
        assert!(state.perl_heredoc_queue.is_empty());

        // Resetting embedded state clears any queued Perl heredocs.
        let (_, state) = perl.tokenize_line("print <<A, <<B;", LexState::default());
        assert!(state.heredoc.is_active());
        assert!(!state.perl_heredoc_queue.is_empty());
        let (_, mut state) = perl.tokenize_line("body A", state);
        assert!(!state.perl_heredoc_queue.is_empty());
        state.reset_embedded_code_state();
        assert!(!state.heredoc.is_active());
        assert!(state.perl_heredoc_queue.is_empty());
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn perl_multiline_quote_like_state_resets_for_embedded_markup() {
        let perl = lexer("perl");
        let (_, mut state) = perl.tokenize_line("my $x = q{open", LexState::default());
        assert!(state.perl_quote.is_some());
        state.reset_embedded_code_state();
        assert!(state.perl_quote.is_none());
        let line = "my $y = 1;";
        let (tokens, state) = perl.tokenize_line(line, state);
        assert!(state.perl_quote.is_none());
        let texts = token_texts(line, &tokens);
        assert!(
            texts.iter().any(|(kind, _)| *kind == TokenKind::PerlScalar),
            "{texts:?}"
        );
    }

    #[test]
    fn perl_legacy_package_separator_interpolated_variables() {
        let perl = lexer("perl");
        let is_interpolated = |kind: TokenKind| {
            matches!(
                kind,
                TokenKind::PerlVarInString
                    | TokenKind::PerlVarInBackticks
                    | TokenKind::PerlVarInHeredocDoubleQuote
                    | TokenKind::PerlVarInHeredocBacktick
                    | TokenKind::PerlVarInStringQq
                    | TokenKind::PerlVarInStringQx
                    | TokenKind::PerlVarInStringQr
                    | TokenKind::PerlVarInRegex
                    | TokenKind::PerlVarInRegexSubstitution
            )
        };
        let vars = |line: &str| -> Vec<(TokenKind, String)> {
            tokens_of(&perl, line)
                .into_iter()
                .filter(|(kind, _)| is_interpolated(*kind))
                .collect()
        };

        assert_eq!(
            vars(r#"my $s = "hi $Foo'Bar and @Baz'Qux'Zed and $Foo::Bar";"#),
            vec![
                (TokenKind::PerlVarInString, "$Foo'Bar".to_string()),
                (TokenKind::PerlVarInString, "@Baz'Qux'Zed".to_string()),
                (TokenKind::PerlVarInString, "$Foo::Bar".to_string()),
            ]
        );
        // A trailing quote inside a double-quoted string stays literal.
        assert_eq!(
            vars(r#"my $s = "$x' tail";"#),
            vec![(TokenKind::PerlVarInString, "$x".to_string())]
        );
        assert_eq!(
            vars("my $qq = qq{$Foo'Bar'Baz};"),
            vec![(TokenKind::PerlVarInStringQq, "$Foo'Bar'Baz".to_string())]
        );
        assert_eq!(
            vars("my $qx = qx{ls $Foo'Bar};"),
            vec![(TokenKind::PerlVarInStringQx, "$Foo'Bar".to_string())]
        );
        assert_eq!(
            vars(r"my $qr = qr/^$Foo'Bar\d+$/;"),
            vec![(TokenKind::PerlVarInStringQr, "$Foo'Bar".to_string())]
        );
        assert_eq!(
            vars("my $m = m{^$Foo'Bar$};"),
            vec![(TokenKind::PerlVarInRegex, "$Foo'Bar".to_string())]
        );
        assert_eq!(
            vars("my $re = /^$Foo'Bar$/;"),
            vec![(TokenKind::PerlVarInRegex, "$Foo'Bar".to_string())]
        );
        assert_eq!(
            vars("$x =~ s/$Foo'Bar/$Baz'Qux/g;"),
            vec![
                (
                    TokenKind::PerlVarInRegexSubstitution,
                    "$Foo'Bar".to_string()
                ),
                (
                    TokenKind::PerlVarInRegexSubstitution,
                    "$Baz'Qux".to_string()
                ),
            ]
        );

        // Heredoc bodies interpolate the legacy package separator.
        let (_, state) = perl.tokenize_line(r#"my $x = <<EOF;"#, LexState::default());
        assert!(state.heredoc.is_active());
        let body = r#"hello $Foo'Bar and @Baz'Qux"#;
        let (tokens, state) = perl.tokenize_line(body, state);
        assert_eq!(
            token_texts(body, &tokens),
            vec![
                (TokenKind::String, "hello ".to_string()),
                (
                    TokenKind::PerlVarInHeredocDoubleQuote,
                    "$Foo'Bar".to_string()
                ),
                (TokenKind::String, " and ".to_string()),
                (
                    TokenKind::PerlVarInHeredocDoubleQuote,
                    "@Baz'Qux".to_string()
                ),
            ]
        );
        let (_, state) = perl.tokenize_line("EOF", state);
        assert!(!state.heredoc.is_active());

        // Non-interpolating forms keep the text literal.
        assert_eq!(vars("my $q = q{$Foo'Bar};"), Vec::new());
        assert_eq!(vars("my $qw = qw($Foo'Bar);"), Vec::new());
        let (_, state) = perl.tokenize_line(r#"my $x = <<'EOF';"#, LexState::default());
        let (tokens, _) = perl.tokenize_line("body $Foo'Bar", state);
        assert!(
            tokens.iter().all(|token| !is_interpolated(token.kind)),
            "{tokens:?}"
        );

        // When `'` is the active string delimiter it closes the literal rather
        // than extending the interpolated variable.
        assert_eq!(
            vars("my $s = qq'$Foo';"),
            vec![(TokenKind::PerlVarInStringQq, "$Foo".to_string())]
        );
    }

    #[test]
    fn perl_interpolated_variable_styles_match_upstream_names() {
        let table = crate::style::StyleTable::embedded();
        let perl_styles = table.lexer("perl").expect("perl styles");
        for (kind, name, color) in [
            (TokenKind::PerlVarInString, "VAR IN STRING", 0x808080),
            (TokenKind::PerlVarInBackticks, "VAR IN BACKTICKS", 0xFFFF00),
            (
                TokenKind::PerlVarInHeredocDoubleQuote,
                "VAR IN HEREDOC DOUBLEQUOTE",
                0x7F007F,
            ),
            (
                TokenKind::PerlVarInHeredocBacktick,
                "VAR IN HEREDOC BACKTICK",
                0x8000FF,
            ),
            (TokenKind::PerlVarInStringQq, "VAR IN STRING QQ", 0x804080),
            (TokenKind::PerlVarInStringQx, "VAR IN STRING QX", 0x8000FF),
            (TokenKind::PerlVarInStringQr, "VAR IN STRING QR", 0x8080FF),
            (TokenKind::PerlVarInRegex, "VAR IN REGEX", 0x8080FF),
            (
                TokenKind::PerlVarInRegexSubstitution,
                "VAR IN REGEX SUBSTITUTION",
                0x8080C0,
            ),
        ] {
            let style = perl_styles.style_for_kind(kind).expect("perl style");
            assert_eq!(style.name, name, "{kind:?}");
            assert_eq!(style.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn perl_variables_do_not_change_other_languages() {
        let ruby = lexer("ruby");
        let kinds = tokens_of(&ruby, "$global = 1");
        assert!(kinds.contains(&(TokenKind::Global, "$global".to_string())));
        assert!(!kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::PerlScalar
                | TokenKind::PerlArray
                | TokenKind::PerlHash
                | TokenKind::PerlSymbolTable
        )));

        let php = lexer("php");
        let kinds = tokens_of(&php, "<?php $var = 1; ?>");
        assert!(kinds.contains(&(TokenKind::Variable, "$var".to_string())));
        assert!(!kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::PerlScalar
                | TokenKind::PerlArray
                | TokenKind::PerlHash
                | TokenKind::PerlSymbolTable
        )));

        let bash = lexer("bash");
        let kinds = tokens_of(&bash, "echo $var ${name}");
        assert!(kinds.contains(&(TokenKind::Scalar, "$var".to_string())));
        assert!(kinds.contains(&(TokenKind::Param, "${name}".to_string())));
        assert!(!kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::PerlScalar
                | TokenKind::PerlArray
                | TokenKind::PerlHash
                | TokenKind::PerlSymbolTable
        )));

        let r = lexer("r");
        let kinds = tokens_of(&r, "x <- df$col");
        assert!(!kinds.iter().any(|(kind, _)| matches!(
            kind,
            TokenKind::PerlScalar
                | TokenKind::PerlArray
                | TokenKind::PerlHash
                | TokenKind::PerlSymbolTable
        )));
    }

    #[test]
    fn ruby_perl_regex_literals() {
        let ruby = lexer("ruby");
        let kinds = tokens_of(&ruby, "re = /ab[/]c/i");
        assert!(
            kinds.contains(&(TokenKind::Regex, "/ab[/]c/i".to_string())),
            "{kinds:?}"
        );
        let perl = lexer("perl");
        let kinds = tokens_of(&perl, "my $re = /foo\\d+/;");
        assert!(
            kinds.contains(&(TokenKind::Regex, "/foo\\d+/".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn sql_dollar_quoted_strings() {
        let lexer = lexer("sql");
        let kinds = tokens_of(&lexer, "SELECT $$hello world$$;");
        assert!(
            kinds.contains(&(TokenKind::String, "$$hello world$$".to_string())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "SELECT $tag$body$tag$;");
        assert!(
            kinds.contains(&(TokenKind::String, "$tag$body$tag$".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn number_literals() {
        let lexer = lexer("cpp");
        let kinds = tokens_of(&lexer, "x = 0xFF + 0b1010 + 1.5e-3f + 42u64 + 1_000;");
        let nums: Vec<String> = kinds
            .iter()
            .filter(|(k, _)| *k == TokenKind::Number)
            .map(|(_, s)| s.clone())
            .collect();
        for want in ["0xFF", "0b1010", "1.5e-3f", "42u64", "1_000"] {
            assert!(nums.contains(&want.to_string()), "{want} not in {nums:?}");
        }
    }

    #[test]
    fn udl_lexer_uses_custom_keywords_and_comments() {
        let xml = r#"<NotepadPlus><UserLang name="Mini" ext="mn">
            <KeywordLists>
                <Keywords name="Comments">00// 01 02/* 03*/</Keywords>
                <Keywords name="Keywords1">alpha beta</Keywords>
            </KeywordLists>
        </UserLang></NotepadPlus>"#;
        let defs = crate::udl::UdlDef::parse(xml);
        let lexer = Lexer::for_udl(&defs[0]);
        let (tokens, _) = lexer.tokenize_line("alpha beta // note", LexState::default());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Keyword));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::CommentLine));
        // Block comments from the UDL are honoured.
        let (tokens, state) = lexer.tokenize_line("code /* open", LexState::default());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment));
        assert!(state.in_block_comment);
    }

    #[test]
    fn lexer_exposes_words_for_autocomplete() {
        let lexer = lexer("cpp");
        let words: Vec<&str> = lexer.words().collect();
        assert!(words.contains(&"int"));
        assert!(words.contains(&"return"));
    }

    #[test]
    fn secondary_keyword_class_gets_distinct_kind() {
        // Python `instre2` lists builtin exception names.
        let lexer = lexer("python");
        let (tokens, _) = lexer.tokenize_line("ArithmeticError", LexState::default());
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Keyword2),
            "instre2 word should map to Keyword2: {tokens:?}"
        );
        // `instre1` keywords stay Keyword.
        let (tokens, _) = lexer.tokenize_line("return", LexState::default());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Keyword));
    }

    #[test]
    fn type_classes_map_to_distinct_kinds() {
        // asm uses type1 (registers), type2 (directives), type3 (operands).
        let lexer = lexer("asm");
        let (tokens, _) = lexer.tokenize_line("mov", LexState::default());
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Keyword),
            "{tokens:?}"
        );
    }

    #[test]
    fn keyword_classes_resolve_to_language_styles() {
        use crate::style::StyleTable;
        let table = StyleTable::embedded();
        let rust = table.lexer("rust").expect("rust styles");
        for (kind, name) in [
            (TokenKind::Keyword, "KEYWORDS 1"),
            (TokenKind::Keyword2, "KEYWORDS 2"),
            (TokenKind::Type, "KEYWORDS 3"),
            (TokenKind::Type2, "KEYWORDS 4"),
            (TokenKind::Type3, "KEYWORDS 5"),
            (TokenKind::Type4, "KEYWORDS 6"),
            (TokenKind::Type5, "KEYWORDS 7"),
            (TokenKind::Lifetime, "LIFETIME"),
            (TokenKind::Macro, "MACRO"),
        ] {
            assert_eq!(
                rust.style_for_kind(kind).map(|s| s.name.as_str()),
                Some(name),
                "{kind:?}"
            );
        }
        let rust_lexer = lexer("rust");
        let kinds = tokens_of(&rust_lexer, "fn main() { let x: i32 = 1; }");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "fn".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Keyword2, "i32".into())),
            "{kinds:?}"
        );

        let go_lang = crate::language::Language::from_name("go");
        assert_eq!(go_lang.lexer(), "go");
        let go = table.lexer(go_lang.lexer()).expect("go styles");
        assert_eq!(
            go.style_for_kind(TokenKind::Keyword2)
                .map(|s| s.name.as_str()),
            Some("PREDECLARED IDENTIFIERS")
        );
        assert_eq!(
            go.style_for_kind(TokenKind::Type).map(|s| s.name.as_str()),
            Some("TYPE WORD")
        );
        let go_lexer = Lexer::for_language(go_lang).expect("go lexer");
        let kinds = tokens_of(&go_lexer, "append");
        assert!(
            kinds.contains(&(TokenKind::Keyword2, "append".into())),
            "{kinds:?}"
        );

        let lua = table.lexer("lua").expect("lua styles");
        for (kind, name) in [
            (TokenKind::Keyword, "INSTRUCTION WORD"),
            (TokenKind::Keyword2, "FUNC1"),
            (TokenKind::Type, "FUNC2"),
            (TokenKind::Type2, "FUNC3"),
            (TokenKind::Type3, "USER KEYWORDS 1"),
            (TokenKind::Type4, "USER KEYWORDS 2"),
            (TokenKind::Type5, "USER KEYWORDS 3"),
            (TokenKind::Type6, "USER KEYWORDS 4"),
            (TokenKind::Substyle(1), "USER KEYWORDS 5"),
        ] {
            assert_eq!(
                lua.style_for_kind(kind).map(|s| s.name.as_str()),
                Some(name),
                "{kind:?}"
            );
        }

        let sql = table.lexer("sql").expect("sql styles");
        assert_eq!(
            sql.style_for_kind(TokenKind::Keyword)
                .map(|s| s.name.as_str()),
            Some("KEYWORD")
        );
        assert_eq!(
            sql.style_for_kind(TokenKind::Keyword2)
                .map(|s| s.name.as_str()),
            Some("USER1")
        );
        assert_eq!(
            sql.style_for_kind(TokenKind::Type3)
                .map(|s| s.name.as_str()),
            Some("KEYWORD2")
        );

        let ruby = table.lexer("ruby").expect("ruby styles");
        assert_eq!(
            ruby.style_for_kind(TokenKind::Keyword)
                .map(|s| s.name.as_str()),
            Some("INSTRUCTION")
        );
        let python = table.lexer("python").expect("python styles");
        assert_eq!(
            python
                .style_for_kind(TokenKind::Keyword2)
                .map(|s| s.name.as_str()),
            Some("BUILTINS")
        );
        let json = table.lexer("json").expect("json styles");
        assert_eq!(
            json.style_for_kind(TokenKind::Keyword2)
                .map(|s| s.name.as_str()),
            Some("LD KEYWORD")
        );
    }

    #[test]
    fn json_property_names_strings_and_escapes() {
        let json = lexer("json");
        let kinds = tokens_of(&json, r#"{"key": "value"}"#);
        assert_eq!(
            kinds,
            vec![
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::PropertyName, "\"key\"".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "\"value\"".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ],
            "{kinds:?}"
        );

        let line = r#""a\"b\\c\nd\u0041e""#;
        let kinds = tokens_of(&json, line);
        assert_eq!(
            kinds,
            vec![
                (TokenKind::String, "\"a".to_string()),
                (TokenKind::EscapeSequence, "\\\"".to_string()),
                (TokenKind::String, "b".to_string()),
                (TokenKind::EscapeSequence, "\\\\".to_string()),
                (TokenKind::String, "c".to_string()),
                (TokenKind::EscapeSequence, "\\n".to_string()),
                (TokenKind::String, "d".to_string()),
                (TokenKind::EscapeSequence, "\\u0041".to_string()),
                (TokenKind::String, "e\"".to_string()),
            ],
            "{kinds:?}"
        );

        // Escapes inside a property name stay separate from the name itself.
        let kinds = tokens_of(&json, r#""a\"b": 1"#);
        assert_eq!(
            kinds,
            vec![
                (TokenKind::PropertyName, "\"a".to_string()),
                (TokenKind::EscapeSequence, "\\\"".to_string()),
                (TokenKind::PropertyName, "b\"".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
            ],
            "{kinds:?}"
        );

        // An invalid escape is ERROR to end of line, as in LexJSON.
        let kinds = tokens_of(&json, r#""a\q""#);
        assert_eq!(
            kinds,
            vec![
                (TokenKind::String, "\"a".to_string()),
                (TokenKind::Error, "\\q\"".to_string()),
            ],
            "{kinds:?}"
        );
    }

    #[test]
    fn json_keywords_numbers_and_operators() {
        let json = lexer("json");
        let kinds = tokens_of(&json, "[true, false, null, 0, -1, +2, 1.5, -2.5e+10, 3E-2]");
        assert_eq!(
            kinds,
            vec![
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Keyword, "true".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Keyword, "false".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Keyword, "null".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Number, "0".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Number, "-1".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Number, "+2".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Number, "1.5".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Number, "-2.5e+10".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Number, "3E-2".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ],
            "{kinds:?}"
        );

        // LexJSON has no hex literals: `0` is a number and `x1F` is an error.
        let kinds = tokens_of(&json, "0x1F");
        assert_eq!(
            kinds,
            vec![
                (TokenKind::Number, "0".to_string()),
                (TokenKind::Error, "x1F".to_string()),
            ],
            "{kinds:?}"
        );

        // JSON-LD keywords (`instre2`) inside strings map to Keyword2.
        let kinds = tokens_of(&json, r#"{"@context": "@id"}"#);
        assert!(
            kinds.contains(&(TokenKind::Keyword2, "@context".to_string())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Keyword2, "@id".to_string())),
            "{kinds:?}"
        );
    }

    #[test]
    fn json_comments_follow_language_configuration() {
        // Plain JSON has no comment syntax in langs.model.xml, matching
        // LexJSON's default allow.comments=0.
        let json = lexer("json");
        let kinds = tokens_of(&json, r#"{"a": 1} // note"#);
        assert!(
            !kinds
                .iter()
                .any(|(kind, _)| matches!(kind, TokenKind::Comment | TokenKind::CommentLine)),
            "{kinds:?}"
        );
        assert!(
            kinds.iter().any(|(kind, _)| *kind == TokenKind::Error),
            "{kinds:?}"
        );

        let json5 = lexer("json5");
        let kinds = tokens_of(&json5, "// line note");
        assert_eq!(
            kinds,
            vec![(TokenKind::CommentLine, "// line note".to_string())]
        );

        // JSON5 extensions (unquoted keys and single-quoted strings) still
        // tokenize alongside comments.
        let kinds = tokens_of(&json5, "{a: 'b'} // c");
        assert_eq!(
            kinds,
            vec![
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Char, "'b'".to_string()),
                (TokenKind::Operator, "}".to_string()),
                (TokenKind::CommentLine, "// c".to_string()),
            ],
            "{kinds:?}"
        );

        let kinds = tokens_of(&json5, r#"{"a": 1} /* inline */"#);
        assert!(
            kinds.contains(&(TokenKind::Comment, "/* inline */".to_string())),
            "{kinds:?}"
        );

        // Multi-line block comments carry state across lines.
        let (tokens, state) = json5.tokenize_line("/* block start", LexState::default());
        assert_eq!(
            token_texts("/* block start", &tokens),
            vec![(TokenKind::Comment, "/* block start".to_string())]
        );
        assert!(state.in_block_comment);
        let (tokens, state) = json5.tokenize_line("still comment", state);
        assert_eq!(
            token_texts("still comment", &tokens),
            vec![(TokenKind::Comment, "still comment".to_string())]
        );
        assert!(state.in_block_comment);
        let (tokens, state) = json5.tokenize_line("end */", state);
        assert_eq!(
            token_texts("end */", &tokens),
            vec![(TokenKind::Comment, "end */".to_string())]
        );
        assert!(!state.in_block_comment);
    }

    #[test]
    fn json5_keywords_and_unicode_identifiers() {
        let json5 = lexer("json5");
        let kinds = tokens_of(&json5, "true");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "true".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&json5, "{foo1: null}");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "null".into())),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::Error),
            "{kinds:?}"
        );
        let kinds = tokens_of(&json5, "日本語: true");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "true".into())),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::Error),
            "{kinds:?}"
        );
        let kinds = tokens_of(&json5, r#""@id": 1"#);
        assert!(
            kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Keyword2 && text == "@id"),
            "{kinds:?}"
        );
    }

    #[test]
    fn json_unterminated_string_is_string_eol_and_resets() {
        let json = lexer("json");
        let (tokens, state) = json.tokenize_line(r#"{"a": "oops"#, LexState::default());
        assert_eq!(
            token_texts(r#"{"a": "oops"#, &tokens),
            vec![
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::PropertyName, "\"a\"".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::StringEol, "\"oops".to_string()),
            ],
            "{tokens:?}"
        );
        assert_eq!(state, LexState::default());

        // A trailing escaped quote does not close the string.
        let line = r#""abc\""#;
        let kinds = tokens_of(&json, line);
        assert_eq!(
            kinds,
            vec![(TokenKind::StringEol, line.to_string())],
            "{kinds:?}"
        );

        // The next line is tokenized normally rather than continuing a string.
        let (tokens, state) = json.tokenize_line(r#"{"b": 1}"#, state);
        assert_eq!(
            token_texts(r#"{"b": 1}"#, &tokens),
            vec![
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::PropertyName, "\"b\"".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ],
            "{tokens:?}"
        );
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn json_uri_compact_iri_and_nested_crlf_input() {
        let json = lexer("json");
        let kinds = tokens_of(&json, r#"{"u": "https://example.com/a?b=c#d"}"#);
        assert!(
            kinds.contains(&(TokenKind::Uri, "https://example.com/a?b=c#d".to_string())),
            "{kinds:?}"
        );

        let kinds = tokens_of(&json, "\"schema:name\"");
        assert_eq!(
            kinds,
            vec![(TokenKind::CompactIri, "\"schema:name\"".to_string())],
            "{kinds:?}"
        );
        let kinds = tokens_of(&json, "\"a:1\"");
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::CompactIri),
            "{kinds:?}"
        );
        let kinds = tokens_of(&json, "\"http://x\"");
        assert!(
            kinds.contains(&(TokenKind::Uri, "http://x".to_string())),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::CompactIri),
            "{kinds:?}"
        );

        // Nested objects/arrays across lines, whitespace and CRLF.
        let (tokens, state) = json.tokenize_line("{\r", LexState::default());
        assert_eq!(
            token_texts("{\r", &tokens),
            vec![(TokenKind::Operator, "{".to_string())]
        );
        let line2 = "  \"a\": [1, {\"b\": \"c\"}],\r";
        let (tokens, state) = json.tokenize_line(line2, state);
        let kinds = token_texts(line2, &tokens);
        for expected in [
            (TokenKind::PropertyName, "\"a\"".to_string()),
            (TokenKind::Number, "1".to_string()),
            (TokenKind::PropertyName, "\"b\"".to_string()),
            (TokenKind::String, "\"c\"".to_string()),
        ] {
            assert!(kinds.contains(&expected), "{kinds:?}");
        }
        let line3 = "}\r";
        let (tokens, state) = json.tokenize_line(line3, state);
        assert_eq!(
            token_texts(line3, &tokens),
            vec![(TokenKind::Operator, "}".to_string())]
        );
        assert_eq!(state, LexState::default());

        let (tokens, _) = json.tokenize_line(" \t\r", LexState::default());
        assert!(tokens.is_empty(), "{tokens:?}");
    }

    #[test]
    fn json_token_kinds_resolve_to_lexjson_styles() {
        use crate::style::StyleTable;
        let table = StyleTable::embedded();
        let json = table.lexer("json").expect("json styles");
        for (kind, name) in [
            (TokenKind::Keyword, "KEYWORD"),
            (TokenKind::Keyword2, "LD KEYWORD"),
            (TokenKind::Number, "NUMBER"),
            (TokenKind::String, "STRING"),
            (TokenKind::StringEol, "STRING EOL"),
            (TokenKind::PropertyName, "PROPERTY NAME"),
            (TokenKind::EscapeSequence, "ESCAPE SEQUENCE"),
            (TokenKind::Comment, "BLOCK COMMENT"),
            (TokenKind::CommentLine, "LINE COMMENT"),
            (TokenKind::Operator, "OPERATOR"),
            (TokenKind::Uri, "URI"),
            (TokenKind::CompactIri, "COMPACT IRI"),
            (TokenKind::Error, "ERROR"),
        ] {
            assert_eq!(
                json.style_for_kind(kind).map(|style| style.name.as_str()),
                Some(name),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn other_language_strings_do_not_split_escapes() {
        let cpp = lexer("cpp");
        let kinds = tokens_of(&cpp, r#"const char* s = "a\"b\nc";"#);
        assert!(
            kinds.contains(&(TokenKind::String, r#""a\"b\nc""#.to_string())),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(kind, _)| matches!(
                kind,
                TokenKind::EscapeSequence
                    | TokenKind::PropertyName
                    | TokenKind::CompactIri
                    | TokenKind::Uri
                    | TokenKind::StringEol
                    | TokenKind::Error
            )),
            "{kinds:?}"
        );

        let js = lexer("javascript.js");
        let kinds = tokens_of(&js, r#"let o = {"k": "v"};"#);
        assert!(
            !kinds.iter().any(|(kind, _)| matches!(
                kind,
                TokenKind::EscapeSequence
                    | TokenKind::PropertyName
                    | TokenKind::CompactIri
                    | TokenKind::Uri
            )),
            "{kinds:?}"
        );
    }

    #[test]
    fn cpp_keywords_comments_and_strings() {
        let lexer = lexer("cpp");
        let kinds = tokens_of(&lexer, "int x = 42; // hi");
        assert!(kinds.contains(&(TokenKind::Type, "int".into())));
        assert!(kinds.contains(&(TokenKind::Number, "42".into())));
        assert!(kinds.contains(&(TokenKind::CommentLine, "// hi".into())));
        let kinds = tokens_of(&lexer, "#include <stdio.h>");
        assert_eq!(kinds[0], (TokenKind::Preprocessor, "#include".into()));
        let kinds = tokens_of(&lexer, r#"const char* s = "hi";"#);
        assert!(kinds.contains(&(TokenKind::Type, "const".into())));
        assert!(kinds.contains(&(TokenKind::String, "\"hi\"".into())));
    }

    #[test]
    fn cpp_block_comment_spans_lines() {
        let lexer = lexer("cpp");
        let (tokens, state) = lexer.tokenize_line("code /* start", LexState::default());
        assert_eq!(tokens.last().unwrap().kind, TokenKind::Comment);
        assert!(state.in_block_comment);
        let (tokens, state) = lexer.tokenize_line("still comment", state);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(state.in_block_comment);
        let (tokens, state) = lexer.tokenize_line("end */ code", state);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert!(!state.in_block_comment);
    }

    #[test]
    fn python_triple_quoted_string() {
        let lexer = lexer("python");
        let (tokens, state) = lexer.tokenize_line("s = \"\"\"hello", LexState::default());
        assert_eq!(tokens.last().unwrap().kind, TokenKind::TripleDouble);
        assert_eq!(state.in_string, Some('"'));
        assert!(state.in_triple);
        assert!(!state.in_f_string);
        let (tokens, state) = lexer.tokenize_line("world\"\"\"", state);
        assert_eq!(tokens[0].kind, TokenKind::TripleDouble);
        assert_eq!(state.in_string, None);
        // Closing triple quote at column 0.
        let (_, state) = lexer.tokenize_line("s = \"\"\"hello", LexState::default());
        let (tokens, state) = lexer.tokenize_line("\"\"\" + \"x\"", state);
        assert_eq!(tokens[0].kind, TokenKind::TripleDouble);
        assert_eq!((tokens[0].start, tokens[0].end), (0, 3));
        assert_eq!(state.in_string, None);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::String && t.end - t.start == 3),
            "{tokens:?}"
        );

        let (tokens, state) = lexer.tokenize_line("s = f\"\"\"hello", LexState::default());
        assert_eq!(tokens.last().unwrap().kind, TokenKind::FTripleDouble);
        assert!(state.in_f_string);
        let (tokens, state) = lexer.tokenize_line("world\"\"\"", state);
        assert_eq!(tokens[0].kind, TokenKind::FTripleDouble);
        assert_eq!(state.in_string, None);
        assert!(!state.in_f_string);
        // Closing f-string triple quote at column 0.
        let (_, state) = lexer.tokenize_line("s = f\"\"\"hello", LexState::default());
        let (tokens, state) = lexer.tokenize_line("\"\"\" + \"x\"", state);
        assert_eq!(tokens[0].kind, TokenKind::FTripleDouble);
        assert_eq!((tokens[0].start, tokens[0].end), (0, 3));
        assert_eq!(state.in_string, None);
        assert!(!state.in_f_string);

        // Closing a normal string at column 0 works, including a leading
        // backslash escape on the continuation line.
        let (_, state) = lexer.tokenize_line("s = \"abc\\", LexState::default());
        assert_eq!(state.in_string, Some('"'));
        let (tokens, state) = lexer.tokenize_line("\" + 1", state);
        assert_eq!(tokens[0].kind, TokenKind::String);
        assert_eq!((tokens[0].start, tokens[0].end), (0, 1));
        assert_eq!(state.in_string, None);
        let (_, state) = lexer.tokenize_line("s = \"abc", LexState::default());
        let (tokens, state) = lexer.tokenize_line("\\\"still\"", state);
        assert_eq!(tokens[0].kind, TokenKind::String);
        assert_eq!(state.in_string, None);
    }

    #[test]
    fn hash_language_line_comment() {
        let lexer = lexer("bash");
        let kinds = tokens_of(&lexer, "echo hi # comment");
        assert!(kinds.contains(&(TokenKind::CommentLine, "# comment".into())));
    }

    #[test]
    fn bash_parameter_expansions() {
        let bash = lexer("bash");
        let line = "echo $var ${name} $1 $? $@ $* $# $$ $! $- $_";
        let kinds = tokens_of(&bash, line);
        for text in ["$var", "$1", "$?", "$@", "$*", "$#", "$$", "$!", "$-", "$_"] {
            assert!(
                kinds.contains(&(TokenKind::Scalar, text.into())),
                "{text}: {kinds:?}"
            );
        }
        assert!(
            kinds.contains(&(TokenKind::Param, "${name}".into())),
            "{kinds:?}"
        );
        let styles = crate::style::StyleTable::embedded();
        let bash_styles = styles.lexer("bash").expect("bash styles");
        assert_eq!(
            bash_styles
                .style_for_kind(TokenKind::Scalar)
                .map(|s| s.name.as_str()),
            Some("SCALAR")
        );
        assert_eq!(
            bash_styles
                .style_for_kind(TokenKind::Param)
                .map(|s| s.name.as_str()),
            Some("PARAM")
        );

        // A bare `$`, escaped `\$var`, and `$` followed by punctuation stay
        // operators instead of becoming parameter expansions.
        let kinds = tokens_of(&bash, "echo $");
        assert!(
            kinds.contains(&(TokenKind::Operator, "$".into())),
            "{kinds:?}"
        );
        assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));
        let kinds = tokens_of(&bash, "echo $%");
        assert!(
            kinds.contains(&(TokenKind::Operator, "$".into())),
            "{kinds:?}"
        );
        assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));
        for text in [r"echo \$var", r"echo \${var}", r"echo \\\$var"] {
            let kinds = tokens_of(&bash, text);
            assert!(
                !kinds
                    .iter()
                    .any(|(kind, _)| matches!(kind, TokenKind::Param | TokenKind::Scalar)),
                "{text}: {kinds:?}"
            );
        }
        // An even number of backslashes leaves `$var` expandable.
        let kinds = tokens_of(&bash, r"echo \\$var");
        assert!(
            kinds.contains(&(TokenKind::Scalar, "$var".into())),
            "{kinds:?}"
        );

        // Command substitution uses BACKTICKS; arithmetic stays operators.
        let kinds = tokens_of(&bash, "echo $(date) $((1+2))");
        assert!(
            kinds.contains(&(TokenKind::Backtick, "$(date)".into())),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::Param),
            "{kinds:?}"
        );
        let kinds = tokens_of(&bash, r#"echo $(nested $(pwd)) $(echo "a)b")"#);
        assert!(
            kinds.contains(&(TokenKind::Backtick, "$(nested $(pwd))".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Backtick, r#"$(echo "a)b")"#.into())),
            "{kinds:?}"
        );

        // `$'...'` / `$"..."` remain string literals as in upstream LexBash.
        let kinds = tokens_of(&bash, r#"echo $'x\ty' $"."#);
        assert!(
            kinds.contains(&(TokenKind::String, r#"$'x\ty'"#.into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::String, r#"$"."#.into())),
            "{kinds:?}"
        );

        // Other Hash-family languages do not treat `$name` as PARAM.
        let ruby = lexer("ruby");
        let kinds = tokens_of(&ruby, "$global");
        assert!(
            kinds.contains(&(TokenKind::Global, "$global".into())),
            "{kinds:?}"
        );
        assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));
        let php = lexer("php");
        let line = "<?php $x = 1; ?>";
        let kinds = tokens_of(&php, line);
        assert!(
            kinds.contains(&(TokenKind::Variable, "$x".into())),
            "{kinds:?}"
        );
        assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));
        let perl = lexer("perl");
        let kinds = tokens_of(&perl, "my $x = 1;");
        assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Param));

        // Heredoc styles stay unchanged for non-bash languages.
        let ruby = lexer("ruby");
        let (tokens, state) = ruby.tokenize_line("x = <<EOF", LexState::default());
        assert!(state.heredoc.is_active());
        assert!(
            token_texts("x = <<EOF", &tokens).contains(&(TokenKind::Operator, "<<EOF".into())),
            "{tokens:?}"
        );
        let (tokens, state) = ruby.tokenize_line("body", state);
        assert_eq!(tokens[0].kind, TokenKind::String);
        let (tokens, _) = ruby.tokenize_line("EOF", state);
        assert_eq!(tokens[0].kind, TokenKind::String);
    }

    #[test]
    fn bash_backticks_span_lines() {
        let bash = lexer("bash");
        let (tokens, state) = bash.tokenize_line("echo `date", LexState::default());
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Backtick),
            "{tokens:?}"
        );
        assert_eq!(state.in_string, Some('`'));
        let (tokens, state) = bash.tokenize_line("+%H`", state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Backtick && t.start == 0 && t.end == 4),
            "{tokens:?}"
        );
        assert_eq!(state.in_string, None);
    }

    #[test]
    fn bash_heredoc_edges_and_arithmetic_shift() {
        let bash = lexer("bash");

        // `<<` inside arithmetic is a shift operator, not a heredoc.
        for line in ["echo $((1 << 2))", "(( x << 2 ))"] {
            let (tokens, state) = bash.tokenize_line(line, LexState::default());
            assert!(!state.heredoc.is_active(), "{line}: {tokens:?}");
            assert!(
                !tokens
                    .iter()
                    .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
                "{line}: {tokens:?}"
            );
            assert!(
                token_texts(line, &tokens).contains(&(TokenKind::Operator, "<<".into())),
                "{line}: {tokens:?}"
            );
        }

        // Multi-line arithmetic carries its depth to the next line.
        let (_, state) = bash.tokenize_line("x=$((1 +", LexState::default());
        assert_eq!(state.bash_arith_depth, 2);
        let (tokens, state) = bash.tokenize_line("  2 << 3))", state);
        assert!(!state.heredoc.is_active(), "{tokens:?}");
        assert!(
            !tokens
                .iter()
                .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
            "{tokens:?}"
        );
        assert_eq!(state.bash_arith_depth, 0);
        let (_, state) = bash.tokenize_line("(( x = 1 +", LexState::default());
        assert_eq!(state.bash_arith_depth, 2);
        let (tokens, state) = bash.tokenize_line("  y << 2 ))", state);
        assert!(!state.heredoc.is_active(), "{tokens:?}");
        assert!(
            !tokens
                .iter()
                .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
            "{tokens:?}"
        );
        assert_eq!(state.bash_arith_depth, 0);

        // Comments and multi-line strings must not leak arithmetic depth.
        let (_, state) = bash.tokenize_line("# ((", LexState::default());
        assert_eq!(state.bash_arith_depth, 0);
        let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
        assert!(state.heredoc.is_active(), "{tokens:?}");
        assert!(
            token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
            "{tokens:?}"
        );
        let (_, state) = bash.tokenize_line("echo \"hello", LexState::default());
        assert_eq!(state.in_string, Some('"'));
        let (_, state) = bash.tokenize_line("(( world\"", state);
        assert_eq!(state.in_string, None);
        assert_eq!(state.bash_arith_depth, 0);
        let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
        assert!(state.heredoc.is_active(), "{tokens:?}");
        assert!(
            token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
            "{tokens:?}"
        );

        // Trailing code on the opener line is tokenized normally and does not
        // emit a HereQ token overlapping it.
        let line = "cat <<EOF > out";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert!(state.heredoc.is_active(), "{tokens:?}");
        let texts = token_texts(line, &tokens);
        assert!(
            texts.contains(&(TokenKind::HereDelim, "<<EOF".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Operator, ">".into())),
            "{texts:?}"
        );
        assert!(
            !tokens.iter().any(|t| t.kind == TokenKind::HereQ),
            "{tokens:?}"
        );
        let line_len = line.chars().count();
        assert!(tokens.iter().all(|t| t.end <= line_len), "{tokens:?}");
        let (tokens, state) = bash.tokenize_line("body", state);
        assert_eq!(tokens[0].kind, TokenKind::HereQ);
        assert!(state.heredoc.is_active());

        // `#` comments inside `$(...)` split into CommentLine and hide `)` on
        // the line, so the substitution stays open to the next line. `${...}`
        // skips `$()`.
        let line = "echo $(echo a # ) b)";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        assert!(
            texts.contains(&(TokenKind::Backtick, "$(echo a ".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::CommentLine, "# ) b)".into())),
            "{texts:?}"
        );
        assert!(!state.bash_expansion.is_empty(), "{state:?}");
        let (tokens, state) = bash.tokenize_line(")", state);
        assert_eq!(
            token_texts(")", &tokens),
            vec![(TokenKind::Backtick, ")".into())]
        );
        assert_eq!(state, LexState::default());
        let kinds = tokens_of(&bash, "echo ${var:-$(echo })}");
        assert!(
            kinds.contains(&(TokenKind::Param, "${var:-$(echo })}".into())),
            "{kinds:?}"
        );

        // Unclosed `${` falls back to the end of the line.
        let kinds = tokens_of(&bash, "echo ${var");
        assert!(
            kinds.contains(&(TokenKind::Param, "${var".into())),
            "{kinds:?}"
        );
    }

    #[test]
    fn bash_multiline_command_substitution_and_brace_param() {
        let bash = lexer("bash");

        // Command substitution: both lines stay Backtick, then state clears.
        let line = "echo $(echo a";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        assert_eq!(
            texts.last().map(|(kind, text)| (*kind, text.as_str())),
            Some((TokenKind::Backtick, "$(echo a"))
        );
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line("b)", state);
        assert_eq!(
            token_texts("b)", &tokens),
            vec![(TokenKind::Backtick, "b)".into())]
        );
        assert_eq!(state, LexState::default());

        // Nested parens, quotes, and `#` comments survive line breaks, and
        // tokens after the closing `)` are tokenized normally.
        let (_, state) = bash.tokenize_line("echo $(echo \"a)b\" $(pwd", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line("# ) comment", state);
        assert_eq!(
            token_texts("# ) comment", &tokens),
            vec![(TokenKind::CommentLine, "# ) comment".into())]
        );
        assert!(!state.bash_expansion.is_empty());
        let line = ")) echo done";
        let (tokens, state) = bash.tokenize_line(line, state);
        let texts = token_texts(line, &tokens);
        assert_eq!(texts[0], (TokenKind::Backtick, "))".into()));
        assert!(texts.iter().any(|(_, text)| text == "done"), "{texts:?}");
        assert_eq!(state, LexState::default());

        // Quotes and backslash escapes that span lines keep the expansion open.
        let (_, state) = bash.tokenize_line("echo $(echo \"a)b", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        let line = "c)\" d)";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Backtick, line.into())]
        );
        assert_eq!(state, LexState::default());
        let (_, state) = bash.tokenize_line("echo $(echo a \\)", LexState::default());
        assert!(!state.bash_expansion.is_empty());

        // Brace parameter expansion: both lines stay Param, then state clears.
        let line = "echo ${foo:-";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        assert_eq!(
            texts.last().map(|(kind, text)| (*kind, text.as_str())),
            Some((TokenKind::Param, "${foo:-"))
        );
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line("bar}", state);
        assert_eq!(
            token_texts("bar}", &tokens),
            vec![(TokenKind::Param, "bar}".into())]
        );
        assert_eq!(state, LexState::default());

        // A `}` inside a nested `$(...)` does not close the outer `${...}`.
        let line = "echo ${var:-$(echo }";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert!(
            token_texts(line, &tokens).contains(&(TokenKind::Param, "${var:-$(echo }".into())),
            "{tokens:?}"
        );
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line(")}", state);
        assert_eq!(
            token_texts(")}", &tokens),
            vec![(TokenKind::Param, ")}".into())]
        );
        assert_eq!(state, LexState::default());

        // Unclosed expansions keep carrying across more than one line.
        let (_, state) = bash.tokenize_line("echo $(a", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line("b", state);
        assert_eq!(
            token_texts("b", &tokens),
            vec![(TokenKind::Backtick, "b".into())]
        );
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line("c)", state);
        assert_eq!(
            token_texts("c)", &tokens),
            vec![(TokenKind::Backtick, "c)".into())]
        );
        assert_eq!(state, LexState::default());

        // Plain `$var`, arithmetic, plain heredoc bodies, single-quoted
        // strings, and comments do not enter the multi-line expansion state.
        let kinds = tokens_of(&bash, "echo $var");
        assert!(kinds.contains(&(TokenKind::Scalar, "$var".into())));
        let kinds = tokens_of(&bash, "echo $((1 << 2))");
        assert!(!kinds.iter().any(|(kind, _)| *kind == TokenKind::Backtick));
        let (tokens, state) = bash.tokenize_line("cat <<EOF", LexState::default());
        assert!(
            token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into()))
        );
        assert!(state.heredoc.is_active());
        let (tokens, state) = bash.tokenize_line("plain body", state);
        assert_eq!(tokens[0].kind, TokenKind::HereQ);
        assert!(!tokens.iter().any(|t| t.kind == TokenKind::Backtick));
        assert!(state.bash_expansion.is_empty());
        assert!(state.heredoc.is_active());
        // Double-quoted strings do expand `$(...)` across lines.
        let (tokens, state) = bash.tokenize_line("echo \"$(foo", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Backtick));
        assert_eq!(state.in_string, Some('"'));
        let kinds = tokens_of(&bash, "echo '$(foo'");
        assert!(
            !kinds.iter().any(|(kind, _)| matches!(
                kind,
                TokenKind::Backtick | TokenKind::Param | TokenKind::Scalar
            )),
            "{kinds:?}"
        );
        let kinds = tokens_of(&bash, "# $(foo");
        assert!(
            kinds.contains(&(TokenKind::CommentLine, "# $(foo".into())),
            "{kinds:?}"
        );

        // Assignment operators do not swallow the following expansion.
        let kinds = tokens_of(&bash, "x=$(date)");
        assert!(
            kinds.contains(&(TokenKind::Operator, "=".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Backtick, "$(date)".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&bash, "x=${var}");
        assert!(
            kinds.contains(&(TokenKind::Param, "${var}".into())),
            "{kinds:?}"
        );
        let (_, state) = bash.tokenize_line("x=$(echo a", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line("b)", state);
        assert_eq!(
            token_texts("b)", &tokens),
            vec![(TokenKind::Backtick, "b)".into())]
        );
        assert!(state.bash_expansion.is_empty());

        // `((` inside an expansion continuation does not leak arithmetic depth.
        let (_, state) = bash.tokenize_line("echo $(echo \"hello", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line("(( world\")", state);
        assert!(state.bash_expansion.is_empty(), "{tokens:?}");
        assert_eq!(state.bash_arith_depth, 0);
        let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
        assert!(state.heredoc.is_active(), "{tokens:?}");
        assert!(
            token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
            "{tokens:?}"
        );
        let (_, state) = bash.tokenize_line("echo ${x:- ((}", LexState::default());
        assert_eq!(state.bash_arith_depth, 0);
        let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
        assert!(state.heredoc.is_active(), "{tokens:?}");
        assert!(
            token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
            "{tokens:?}"
        );

        // ANSI-C quotes and nested backticks inside command substitutions.
        let kinds = tokens_of(&bash, r"echo $(printf $'a\')b')");
        assert!(
            kinds.contains(&(TokenKind::Backtick, r"$(printf $'a\')b')".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&bash, "echo $(echo `echo )`) tail");
        assert!(
            kinds.contains(&(TokenKind::Backtick, "$(echo `echo )`)".into())),
            "{kinds:?}"
        );
        assert!(kinds.iter().any(|(_, text)| text == "tail"), "{kinds:?}");

        // Scalar parameters after assignment/operators are still expanded.
        let kinds = tokens_of(&bash, "x=$var");
        assert!(
            kinds.contains(&(TokenKind::Operator, "=".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Scalar, "$var".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&bash, "x=$1");
        assert!(
            kinds.contains(&(TokenKind::Scalar, "$1".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&bash, "PATH=$PATH:/usr/bin");
        assert!(
            kinds.contains(&(TokenKind::Scalar, "$PATH".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&bash, "echo a=$var");
        assert!(
            kinds.contains(&(TokenKind::Scalar, "$var".into())),
            "{kinds:?}"
        );

        // Arithmetic that starts after a continued expansion closes on the
        // same line still records its depth.
        let (_, state) = bash.tokenize_line("echo $(a", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line(") x=$((1 +", state);
        assert!(state.bash_expansion.is_empty(), "{tokens:?}");
        assert_eq!(state.bash_arith_depth, 2);
        let (tokens, state) = bash.tokenize_line("2 << 3))", state);
        assert!(!state.heredoc.is_active(), "{tokens:?}");
        assert!(
            !tokens
                .iter()
                .any(|t| matches!(t.kind, TokenKind::HereDelim | TokenKind::HereQ)),
            "{tokens:?}"
        );
        assert_eq!(state.bash_arith_depth, 0);
        let (tokens, state) = bash.tokenize_line("cat <<EOF", state);
        assert!(state.heredoc.is_active(), "{tokens:?}");
        assert!(
            token_texts("cat <<EOF", &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
            "{tokens:?}"
        );

        // A heredoc later on the same line that closes a continued expansion
        // ignores `((` inside the expansion's quoted text.
        let (_, state) = bash.tokenize_line("echo $(echo \"hello", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        let line = "(( world\") cat <<EOF";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert!(state.heredoc.is_active(), "{tokens:?}");
        assert!(
            token_texts(line, &tokens).contains(&(TokenKind::HereDelim, "<<EOF".into())),
            "{tokens:?}"
        );
        assert_eq!(state.bash_arith_depth, 0);

        // Embedded-language resets clear pending bash expansion state.
        let (_, mut state) = bash.tokenize_line("echo $(foo", LexState::default());
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn bash_expansion_comments_split_into_comment_line() {
        let bash = lexer("bash");

        // A `#` at the start of or after whitespace in `$()` is a CommentLine
        // token, and the comment hides the closing `)` on the same line.
        let line = "$(echo a # comment)";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "$(echo a ".into()),
                (TokenKind::CommentLine, "# comment)".into())
            ]
        );
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line(")", state);
        assert_eq!(
            token_texts(")", &tokens),
            vec![(TokenKind::Backtick, ")".into())]
        );
        assert_eq!(state, LexState::default());

        // `#` after `;`, `&`, `|`, and `(` starts a comment too.
        for (line, prefix, comment) in [
            ("$(echo a;# c)", "$(echo a;", "# c)"),
            ("$(echo a & # c)", "$(echo a & ", "# c)"),
            ("$(echo a | # c)", "$(echo a | ", "# c)"),
            ("$(echo (# c)", "$(echo (", "# c)"),
            ("$(echo a <# c)", "$(echo a <", "# c)"),
            ("$(echo a ># c)", "$(echo a >", "# c)"),
        ] {
            let (tokens, _) = bash.tokenize_line(line, LexState::default());
            assert_eq!(
                token_texts(line, &tokens),
                vec![
                    (TokenKind::Backtick, prefix.into()),
                    (TokenKind::CommentLine, comment.into())
                ],
                "{line}"
            );
        }

        // `#` inside quotes is literal text, not a comment.
        let kinds = tokens_of(&bash, r##"$(echo "# not # comment")"##);
        assert_eq!(
            kinds,
            vec![(TokenKind::Backtick, r##"$(echo "# not # comment")"##.into())]
        );

        // `${#var}` / `${var#pattern}` / `${var:-a # b}` keep `#` as part of
        // the Param token; `#` is not a shell comment inside `${...}`.
        for (line, expected) in [
            ("${#var}", TokenKind::Param),
            ("${var#pattern}", TokenKind::Param),
            ("${var##*/}", TokenKind::Param),
            ("${var:-a # b}", TokenKind::Param),
            ("$(echo ${#var} ${var#pattern})", TokenKind::Backtick),
        ] {
            let kinds = tokens_of(&bash, line);
            assert_eq!(kinds, vec![(expected, line.to_string())], "{line}");
        }

        // A nested command substitution inside `${...}` still splits its own
        // comment, and the last line carries the outermost Param token.
        let line = "${var:-$(echo a # comment";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Param, "${var:-$(echo a ".into()),
                (TokenKind::CommentLine, "# comment".into())
            ]
        );
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line(")}", state);
        assert_eq!(
            token_texts(")}", &tokens),
            vec![(TokenKind::Param, ")}".into())]
        );
        assert_eq!(state, LexState::default());

        // Comments in a multi-line nested `$()` preserve every open frame.
        let line = "$(echo $(echo a # inner";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "$(echo $(echo a ".into()),
                (TokenKind::CommentLine, "# inner".into())
            ]
        );
        assert!(!state.bash_expansion.is_empty());
        let line = ")) echo done";
        let (tokens, state) = bash.tokenize_line(line, state);
        let texts = token_texts(line, &tokens);
        assert_eq!(texts[0], (TokenKind::Backtick, "))".into()));
        assert!(texts.iter().any(|(_, text)| text == "done"), "{texts:?}");
        assert_eq!(state, LexState::default());

        // A comment line inside a continued `$()` stays CommentLine and the
        // expansion remains open; tokens after the closing `)` resume normal
        // tokenization, including an outer comment.
        let (_, state) = bash.tokenize_line("$(echo a", LexState::default());
        let line = "# comment";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::CommentLine, "# comment".into())]
        );
        assert!(!state.bash_expansion.is_empty());
        let line = ") # outer";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, ")".into()),
                (TokenKind::CommentLine, "# outer".into())
            ]
        );
        assert_eq!(state, LexState::default());

        // A `#` glued to a word is not a comment even inside `$()`.
        let line = "$(echo a#b)";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Backtick, "$(echo a#b)".into())]
        );
        assert_eq!(state, LexState::default());

        // A comment that begins on the same line as an opener leaves the
        // prefix token and keeps the state open.
        let line = "$(# comment";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "$(".into()),
                (TokenKind::CommentLine, "# comment".into())
            ]
        );
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line(")", state);
        assert_eq!(
            token_texts(")", &tokens),
            vec![(TokenKind::Backtick, ")".into())]
        );
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn bash_expansion_backtick_comments_split_into_comment_line() {
        let bash = lexer("bash");

        // A `#` at the start of backtick content inside `$()` is a comment
        // and hides the closing backtick and `)`.
        let line = "$(echo `# comment`)";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "$(echo `".into()),
                (TokenKind::CommentLine, "# comment`)".into())
            ]
        );
        assert!(!state.bash_expansion.is_empty());
        let (tokens, state) = bash.tokenize_line("`)", state);
        assert_eq!(
            token_texts("`)", &tokens),
            vec![(TokenKind::Backtick, "`)".into())]
        );
        assert_eq!(state, LexState::default());

        // A `#` after whitespace or a shell metacharacter inside backticks
        // splits the Backtick token and the comment hides the stop of line.
        for (line, prefix, comment) in [
            ("$(echo `echo a # c`)", "$(echo `echo a ", "# c`)"),
            ("$(echo `echo a;# c`)", "$(echo `echo a;", "# c`)"),
            ("$(echo `echo a & # c`)", "$(echo `echo a & ", "# c`)"),
            ("$(echo `echo a | # c`)", "$(echo `echo a | ", "# c`)"),
            ("$(echo `echo a (# c`)", "$(echo `echo a (", "# c`)"),
            ("$(echo `echo a <# c`)", "$(echo `echo a <", "# c`)"),
            ("$(echo `echo a ># c`)", "$(echo `echo a >", "# c`)"),
        ] {
            let (tokens, state) = bash.tokenize_line(line, LexState::default());
            assert_eq!(
                token_texts(line, &tokens),
                vec![
                    (TokenKind::Backtick, prefix.into()),
                    (TokenKind::CommentLine, comment.into())
                ],
                "{line}"
            );
            assert!(!state.bash_expansion.is_empty(), "{line}");
        }

        // The comment hides both `)` and the closing backtick; the next line
        // continues inside the backtick and then closes the outer expansion.
        let line = "$(echo `date # hidden ) `";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "$(echo `date ".into()),
                (TokenKind::CommentLine, "# hidden ) `".into())
            ]
        );
        assert!(!state.bash_expansion.is_empty());
        let line = "next` ) tail";
        let (tokens, state) = bash.tokenize_line(line, state);
        let texts = token_texts(line, &tokens);
        assert_eq!(texts[0], (TokenKind::Backtick, "next` )".into()));
        assert!(texts.iter().any(|(_, text)| text == "tail"), "{texts:?}");
        assert_eq!(state, LexState::default());

        // Backtick comments keep every nested expansion frame.
        let line = "${var:-$(echo `date # c `";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Param, "${var:-$(echo `date ".into()),
                (TokenKind::CommentLine, "# c `".into())
            ]
        );
        assert!(!state.bash_expansion.is_empty());
        let line = "` ) }";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Param, "` ) }".into())]
        );
        assert_eq!(state, LexState::default());

        // A `#` glued to a word, escaped, or inside quotes is not a comment.
        for line in [
            "$(echo `echo a#b`)",
            r"$(echo `echo \# not`)",
            r#"$(echo `echo "a # b"`)"#,
            "$(echo `echo ' # b'`)",
        ] {
            let (tokens, state) = bash.tokenize_line(line, LexState::default());
            assert_eq!(
                token_texts(line, &tokens),
                vec![(TokenKind::Backtick, line.into())],
                "{line}"
            );
            assert_eq!(state, LexState::default(), "{line}");
        }

        // Escaped nested backticks and quotes inside expansions stay one
        // Backtick token, and a comment still starts only in command context.
        let line = r#"echo $(echo `echo \`date\``) tail"#;
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let texts = token_texts(line, &tokens);
        assert_eq!(
            texts[1],
            (TokenKind::Backtick, r"$(echo `echo \`date\``)".into())
        );
        assert!(texts.iter().any(|(_, text)| text == "tail"), "{texts:?}");
        assert_eq!(state, LexState::default());

        // Reset clears a state that is open inside a backtick comment.
        let (_, mut state) = bash.tokenize_line("$(echo `date # c", LexState::default());
        assert!(!state.bash_expansion.is_empty());
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn bash_backtick_escaped_boundaries_and_multiline_quotes() {
        let bash = lexer("bash");
        // An escaped space before `#` keeps it in the same word (no comment).
        let line = "x=`echo a\\ #b`";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let kinds = token_texts(line, &tokens);
        assert!(
            kinds
                .iter()
                .all(|(kind, _)| *kind != TokenKind::CommentLine),
            "{kinds:?}"
        );
        assert_eq!(state.in_string, None);
        assert!(
            kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Backtick && text.contains("a\\ #b`")),
            "{kinds:?}"
        );

        // The same escaped-boundary rule applies inside `$()`.
        let line = "x=$(echo a\\ #b)";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        let kinds = token_texts(line, &tokens);
        assert!(
            kinds
                .iter()
                .all(|(kind, _)| *kind != TokenKind::CommentLine),
            "{kinds:?}"
        );
        assert!(
            state.bash_expansion.is_empty(),
            "{:?}",
            state.bash_expansion
        );

        // A multi-line quoted string inside backticks carries its quote state
        // to the following lines, so `#` inside the string stays string text.
        let (_tokens, state) = bash.tokenize_line("x=`echo \"line1", LexState::default());
        assert_eq!(state.in_string, Some('`'));
        assert_eq!(state.bash_backtick_quote, Some('"'));
        let (tokens, state) = bash.tokenize_line("#not comment", state);
        let kinds = token_texts("#not comment", &tokens);
        assert!(
            kinds
                .iter()
                .all(|(kind, _)| *kind != TokenKind::CommentLine),
            "{kinds:?}"
        );
        assert_eq!(state.bash_backtick_quote, Some('"'));
        let (tokens, state) = bash.tokenize_line("\" # real comment", state);
        let kinds = token_texts("\" # real comment", &tokens);
        assert!(
            kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::CommentLine && text == "# real comment"),
            "{kinds:?}"
        );
        assert_eq!(state.in_string, Some('`'));
        assert_eq!(state.bash_backtick_quote, None);
        let (tokens, state) = bash.tokenize_line("`", state);
        let kinds = token_texts("`", &tokens);
        assert!(
            kinds.iter().any(|(kind, _)| *kind == TokenKind::Backtick),
            "{kinds:?}"
        );
        assert_eq!(state.in_string, None);
        assert_eq!(state.bash_backtick_quote, None);
    }

    #[test]
    fn bash_inside_expansion_comment_split() {
        let bash = lexer("bash");

        // Top-level backtick: a `#` at the start of the substituted command is
        // a CommentLine and hides the closing backtick on the same line.
        let line = "`# comment`";
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "`".into()),
                (TokenKind::CommentLine, "# comment`".into())
            ]
        );
        assert_eq!(state.in_string, Some('`'));
        let line = "tail` done";
        let (tokens, state) = bash.tokenize_line(line, state);
        let texts = token_texts(line, &tokens);
        assert_eq!(texts[0], (TokenKind::Backtick, "tail`".into()));
        assert!(texts.iter().any(|(_, text)| text == "done"), "{texts:?}");
        assert_eq!(state, LexState::default());

        // Top-level `#` after whitespace or a metacharacter splits the
        // Backtick token; a comment can hide the closing backtick and keep the
        // substitution open across the line break.
        for (line, prefix, comment) in [
            ("`echo a # c`", "`echo a ", "# c`"),
            ("`echo a;# c`", "`echo a;", "# c`"),
            ("`echo a & # c`", "`echo a & ", "# c`"),
            ("`echo a | # c`", "`echo a | ", "# c`"),
            ("`echo a (# c`", "`echo a (", "# c`"),
            ("`echo a <# c`", "`echo a <", "# c`"),
            ("`echo a ># c`", "`echo a >", "# c`"),
        ] {
            let (tokens, state) = bash.tokenize_line(line, LexState::default());
            assert_eq!(
                token_texts(line, &tokens),
                vec![
                    (TokenKind::Backtick, prefix.into()),
                    (TokenKind::CommentLine, comment.into())
                ],
                "{line}"
            );
            assert_eq!(state.in_string, Some('`'), "{line}");
        }

        // A line beginning with `#` while a top-level backtick continues is a
        // comment, and the next line resumes and closes the substitution.
        let (tokens, state) = bash.tokenize_line("`date", LexState::default());
        assert_eq!(
            token_texts("`date", &tokens),
            vec![(TokenKind::Backtick, "`date".into())]
        );
        let line = "# hidden `";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::CommentLine, "# hidden `".into())]
        );
        assert_eq!(state.in_string, Some('`'));
        let line = "next` done";
        let (tokens, state) = bash.tokenize_line(line, state);
        let texts = token_texts(line, &tokens);
        assert_eq!(texts[0], (TokenKind::Backtick, "next`".into()));
        assert!(texts.iter().any(|(_, text)| text == "done"), "{texts:?}");
        assert_eq!(state, LexState::default());

        // A `#` glued to a word, escaped, or inside quotes is not a comment.
        for line in [
            "`echo a#b`",
            r"`echo \# not`",
            r#"`echo "a # b"`"#,
            "`echo ' # b'`",
            r"`echo $'a \' # b'`",
        ] {
            let (tokens, state) = bash.tokenize_line(line, LexState::default());
            assert_eq!(
                token_texts(line, &tokens),
                vec![(TokenKind::Backtick, line.into())],
                "{line}"
            );
            assert_eq!(state, LexState::default(), "{line}");
        }

        // Double-quoted string: backtick comments split into Backtick +
        // CommentLine and keep both the string and backtick open across lines.
        let line = r##""a `echo b # c"##;
        let (tokens, state) = bash.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::String, "\"a ".into()),
                (TokenKind::Backtick, "`echo b ".into()),
                (TokenKind::CommentLine, "# c".into())
            ]
        );
        assert_eq!(state.in_string, Some('"'));
        let line = r#"next` tail""#;
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "next`".into()),
                (TokenKind::String, " tail\"".into())
            ]
        );
        assert_eq!(state, LexState::default());

        // String backticks also keep `#` literal when glued, escaped, or
        // inside quotes.
        for line in [
            r##""a `echo a#b` b""##,
            r##""a `echo \# not` b""##,
            r##""a `echo "x # y"` b""##,
            r##""a `echo ' # y'` b""##,
        ] {
            let kinds = tokens_of(&bash, line);
            assert!(
                !kinds
                    .iter()
                    .any(|(kind, _)| *kind == TokenKind::CommentLine),
                "{line}: {kinds:?}"
            );
            assert!(
                kinds
                    .iter()
                    .any(|(kind, text)| *kind == TokenKind::Backtick && text.starts_with('`')),
                "{line}: {kinds:?}"
            );
            assert!(
                kinds
                    .iter()
                    .any(|(kind, text)| *kind == TokenKind::String && text.ends_with('"')),
                "{line}: {kinds:?}"
            );
        }

        // Interpolating heredoc body: backtick comments split HereQ/Backtick
        // tokens and keep the backtick and heredoc open across lines.
        let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
        let line = "echo `echo a # c";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::HereQ, "echo ".into()),
                (TokenKind::Backtick, "`echo a ".into()),
                (TokenKind::CommentLine, "# c".into())
            ]
        );
        assert!(state.heredoc.is_active());
        let line = "next` more";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "next`".into()),
                (TokenKind::HereQ, " more".into())
            ]
        );
        assert!(state.heredoc.is_active());
        let (tokens, state) = bash.tokenize_line("EOF", state);
        assert_eq!(
            token_texts("EOF", &tokens),
            vec![(TokenKind::HereDelim, "EOF".into())]
        );
        assert_eq!(state, LexState::default());

        // `<<-EOF` with a comment right after the opening backtick, and a
        // non-comment glued/escaped/quoted `#` in a heredoc backtick.
        let (_, state) = bash.tokenize_line("cat <<-EOF", LexState::default());
        let line = "`# head";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Backtick, "`".into()),
                (TokenKind::CommentLine, "# head".into())
            ]
        );
        assert!(state.heredoc.is_active());
        let line = "close`";
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Backtick, "close`".into())]
        );
        let (tokens, state) = bash.tokenize_line("EOF", state);
        assert_eq!(
            token_texts("EOF", &tokens),
            vec![(TokenKind::HereDelim, "EOF".into())]
        );
        assert_eq!(state, LexState::default());

        let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
        let line = r#"echo `echo "a # b"` done"#;
        let (tokens, state) = bash.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::HereQ, "echo ".into()),
                (TokenKind::Backtick, r#"`echo "a # b"`"#.into()),
                (TokenKind::HereQ, " done".into())
            ]
        );
        assert!(state.heredoc.is_active());

        // Reset clears open top-level, string, and heredoc backtick state,
        // including a state hidden by a backtick comment.
        let (_, mut state) = bash.tokenize_line("echo `date # c", LexState::default());
        assert_eq!(state.in_string, Some('`'));
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());

        let (_, mut state) = bash.tokenize_line("\"`date # c", LexState::default());
        assert_eq!(state.in_string, Some('"'));
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());

        let (_, state) = bash.tokenize_line("cat <<EOF", LexState::default());
        let (_, mut state) = bash.tokenize_line("`date # c", state);
        assert!(state.heredoc.is_active());
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn markdown_tokenizer_handles_headings_and_code() {
        // Markdown is not in the shipped `langs.model.xml`, so build the lexer
        // directly through its tokenizer via a synthetic language.
        let lexer = Lexer {
            kind: LexerKind::Markdown,
            keywords: HashSet::new(),
            keywords2: HashSet::new(),
            types: HashSet::new(),
            types2: HashSet::new(),
            types3: HashSet::new(),
            types4: HashSet::new(),
            types5: HashSet::new(),
            types6: HashSet::new(),
            types7: HashSet::new(),
            types8: HashSet::new(),
            preprocessor: HashSet::new(),
            comment_line: None,
            comment_start: None,
            comment_end: None,
            slash_regex: false,
            heredoc: false,
            triple_quote: false,
            cpp_raw_string: false,
            csharp_strings: false,
            php_heredoc: false,
            lua_long: false,
            sql_dollar: false,
            sql_backslash_escape: true,
            rust_lifetime: false,
            rust_raw_string: false,
            rust_macro: false,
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
            case_ignored: false,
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
        };
        let (tokens, _) = lexer.tokenize_line("## Title", LexState::default());
        assert_eq!(tokens[0].kind, TokenKind::Keyword);
        let (tokens, _) = lexer.tokenize_line("use `code` here", LexState::default());
        let text: String = "use `code` here"
            .chars()
            .skip(tokens[0].start)
            .take(tokens[0].end - tokens[0].start)
            .collect();
        assert_eq!(tokens[0].kind, TokenKind::String);
        assert_eq!(text, "`code`");
    }

    #[test]
    fn markup_tags_and_comments() {
        let lexer = lexer("xml");
        let kinds = tokens_of(&lexer, "<a href=\"x\">text</a>");
        assert!(
            kinds.iter().any(|(k, s)| *k == TokenKind::Tag && s == "<a"),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Attribute && s == "href"),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::String && s == "\"x\""),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::TagEnd && s == "</a>"),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "<!-- c -->");
        assert_eq!(kinds[0].0, TokenKind::Comment);
        let kinds = tokens_of(&lexer, "<p class=note>&amp;</p>");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Attribute && s == "class"),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Value && s == "note"),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Entity && s == "&amp;"),
            "{kinds:?}"
        );
    }

    #[test]
    fn markup_edge_cases_and_embedded_state_reset() {
        let lexer = lexer("html");
        let kinds = tokens_of(&lexer, "<p>It's fine</p>");
        assert!(
            kinds.contains(&(TokenKind::TagEnd, "</p>".into())),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(k, _)| *k == TokenKind::Char),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "<日本語 attr='値'>");
        assert!(
            kinds.contains(&(TokenKind::Tag, "<日本語".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Attribute, "attr".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Char, "'値'".into())),
            "{kinds:?}"
        );
        let (tokens, state) = lexer.tokenize_line("<?target foo?>", LexState::default());
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::Directive);
        assert_eq!(state.embedded, Embedded::None);

        let (_, state) = lexer.tokenize_line("<SCRIPT>", LexState::default());
        assert_eq!(state.embedded, Embedded::Script);
        let (_, state) = lexer.tokenize_line("/* still open", state);
        assert!(state.in_block_comment);
        let (tokens, state) = lexer.tokenize_line("</SCRIPT>", state);
        assert_eq!(state.embedded, Embedded::None);
        assert!(!state.in_block_comment);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::TagEnd),
            "{tokens:?}"
        );
        let (tokens, _) = lexer.tokenize_line("<p>ok</p>", state);
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::Tag),
            "{tokens:?}"
        );
        assert!(
            tokens.iter().all(|t| t.kind != TokenKind::Comment),
            "{tokens:?}"
        );

        let (tokens, state) = lexer.tokenize_line("<![CDATA[x", LexState::default());
        assert_eq!(tokens[0].kind, TokenKind::CData);
        assert!(state.in_cdata);
        let (tokens, state) = lexer.tokenize_line("<a>&amp;</a>", state);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::CData);
        assert!(state.in_cdata);
        let (tokens, state) = lexer.tokenize_line("]]><b>", state);
        assert_eq!(tokens[0].kind, TokenKind::CData);
        assert_eq!(tokens[0].start, 0);
        assert_eq!(tokens[0].end, 3);
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Tag));
        assert!(!state.in_cdata);

        let (tokens, state) = lexer.tokenize_line("<!DOCTYPE note [", LexState::default());
        assert_eq!(tokens[0].kind, TokenKind::Directive);
        assert_eq!(state.markup_declaration_depth, Some(1));
        let (tokens, state) = lexer.tokenize_line("<!ELEMENT note (to)>", state);
        assert_eq!(tokens[0].kind, TokenKind::Directive);
        assert_eq!(tokens[0].end, "<!ELEMENT note (to)>".chars().count());
        assert_eq!(state.markup_declaration_depth, Some(1));
        let (tokens, state) = lexer.tokenize_line("]>", state);
        assert_eq!(tokens[0].kind, TokenKind::Directive);
        assert_eq!(tokens[0].end, 2);
        assert_eq!(state.markup_declaration_depth, None);
    }

    #[test]
    fn css_selectors_declarations_and_at_rules() {
        let lexer = lexer("css");
        let kinds = tokens_of(&lexer, "nav.top#main:hover::before > a[href=\"x\"] {");
        assert!(kinds.contains(&(TokenKind::Tag, "nav".into())), "{kinds:?}");
        assert!(
            kinds.contains(&(TokenKind::Class, ".top".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Id, "#main".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Pseudo, ":hover".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::PseudoElement, "::before".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Attribute, "href".into())),
            "{kinds:?}"
        );

        let (declaration, state) = lexer.tokenize_line(
            "color: #ff0000 !important;",
            LexState {
                css_blocks: vec![true],
                ..LexState::default()
            },
        );
        assert!(
            declaration.iter().any(|t| t.kind == TokenKind::Identifier),
            "{declaration:?}"
        );
        assert!(
            declaration.iter().any(|t| t.kind == TokenKind::Value),
            "{declaration:?}"
        );
        assert!(
            declaration.iter().any(|t| t.kind == TokenKind::Important),
            "{declaration:?}"
        );
        assert!(!state.css_in_value);

        let (comment, state) = lexer.tokenize_line("/* multi", LexState::default());
        assert_eq!(comment[0].kind, TokenKind::Comment);
        assert!(state.in_block_comment);
        let (comment, state) = lexer.tokenize_line("line */ color", state);
        assert_eq!(comment[0].kind, TokenKind::Comment);
        assert!(!state.in_block_comment);
        assert!(
            comment.iter().any(|t| t.kind == TokenKind::Tag),
            "{comment:?}"
        );
        let (unknown, _) = lexer.tokenize_line(
            "unknown-prop: 1;",
            LexState {
                css_blocks: vec![true],
                ..LexState::default()
            },
        );
        assert!(
            unknown
                .iter()
                .any(|t| t.kind == TokenKind::UnknownIdentifier),
            "{unknown:?}"
        );

        let (media, state) =
            lexer.tokenize_line("@media (max-width: 600px) {", LexState::default());
        assert!(
            media.iter().any(|t| t.kind == TokenKind::Media),
            "{media:?}"
        );
        assert!(
            media.iter().any(|t| t.kind == TokenKind::Identifier),
            "{media:?}"
        );
        assert!(!state.css_group_at_rule);
        assert_eq!(state.css_blocks, vec![false]);
        let (selector, state) = lexer.tokenize_line(".narrow:hover {", state);
        assert!(
            selector.iter().any(|t| t.kind == TokenKind::Class),
            "{selector:?}"
        );
        assert_eq!(state.css_blocks, vec![false, true]);
        let (body, state) = lexer.tokenize_line("display: grid; --gap: 1rem;", state);
        assert!(
            body.iter().any(|t| t.kind == TokenKind::Identifier),
            "{body:?}"
        );
        assert!(
            body.iter().any(|t| t.kind == TokenKind::Variable),
            "{body:?}"
        );
        assert_eq!(state.css_blocks, vec![false, true]);
        let (_, state) = lexer.tokenize_line("} }", state);
        assert!(state.css_blocks.is_empty());

        // CSS strings continue across a backslash-newline.
        let (tokens, state) = lexer.tokenize_line("a { content: \"x\\", LexState::default());
        assert!(
            tokens.iter().any(|t| t.kind == TokenKind::String),
            "{tokens:?}"
        );
        assert_eq!(state.in_string, Some('"'));
        let (tokens, state) = lexer.tokenize_line("y\"; }", state);
        assert_eq!(tokens[0].kind, TokenKind::String);
        assert_eq!((tokens[0].start, tokens[0].end), (0, 2));
        assert_eq!(state.in_string, None);
        // Single-quoted strings also continue and stay CHARACTER tokens.
        let (_, state) = lexer.tokenize_line("a { content: 'x\\", LexState::default());
        assert_eq!(state.in_string, Some('\''));
        let (tokens, state) = lexer.tokenize_line("y'; }", state);
        assert_eq!(tokens[0].kind, TokenKind::Char);
        assert_eq!((tokens[0].start, tokens[0].end), (0, 2));
        assert_eq!(state.in_string, None);
        // An even number of trailing backslashes is an escaped backslash, not
        // a line continuation, and an empty continuation line ends the string.
        let (_, state) = lexer.tokenize_line("a { content: \"x\\\\", LexState::default());
        assert_eq!(state.in_string, None);
        let (_, state) = lexer.tokenize_line("a { content: \"x\\", LexState::default());
        assert!(state.in_string.is_some());
        let (tokens, state) = lexer.tokenize_line("", state);
        assert!(tokens.is_empty());
        assert_eq!(state.in_string, None);
        // An unclosed string without a trailing backslash does not carry over.
        let (_, state) = lexer.tokenize_line("a { content: \"broken", LexState::default());
        assert_eq!(state.in_string, None);
    }

    #[test]
    fn css_selector_functions_and_at_rule_preludes() {
        let lexer = lexer("css");
        let kinds = tokens_of(&lexer, ":nth-child(2n+1)::after");
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Pseudo && s == ":nth-child"),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Value && s == "2n"),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Value && s == "+1"),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(k, _)| *k == TokenKind::Tag),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "nav:not(.hidden)");
        assert!(
            kinds.contains(&(TokenKind::Class, ".hidden".into())),
            "{kinds:?}"
        );

        let (declaration, _) = lexer.tokenize_line(
            "margin: calc(100% - 20px);",
            LexState {
                css_blocks: vec![true],
                ..LexState::default()
            },
        );
        assert!(
            declaration
                .iter()
                .any(|t| t.kind == TokenKind::Operator && t.start + 1 == t.end),
            "{declaration:?}"
        );
        let text = |token: &Token| -> String {
            "margin: calc(100% - 20px);"
                .chars()
                .skip(token.start)
                .take(token.end - token.start)
                .collect()
        };
        assert!(
            declaration
                .iter()
                .any(|t| t.kind == TokenKind::Operator && text(t) == "-"),
            "{declaration:?}"
        );
        assert!(
            !declaration
                .iter()
                .any(|t| t.kind == TokenKind::Value && text(t) == "-"),
            "{declaration:?}"
        );

        let kinds = tokens_of(
            &lexer,
            "@import url(\"x.css\") screen and (min-width: 1px);",
        );
        assert!(
            kinds.contains(&(TokenKind::Directive, "@import".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::String, "\"x.css\"".into())),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(k, s)| *k == TokenKind::Value && s == "1px"),
            "{kinds:?}"
        );
        assert!(
            !kinds.iter().any(|(k, _)| *k == TokenKind::Tag),
            "{kinds:?}"
        );
    }

    #[test]
    fn css_pseudo_classes_and_elements_classify_known_legacy_and_unknown() {
        let lexer = lexer("css");
        let kinds = tokens_of(
            &lexer,
            "a:hover:before::before:after:unknown::unknown::selection",
        );
        assert!(
            kinds.contains(&(TokenKind::Pseudo, ":hover".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Pseudo, ":before".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::PseudoElement, "::before".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::PseudoElement, "::selection".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::LegacyPseudoElement, ":after".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::UnknownPseudo, ":unknown".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::UnknownPseudo, "::unknown".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&lexer, "a:first-letter:first-line:HOVER");
        for name in [":first-letter", ":first-line", ":HOVER"] {
            assert!(
                kinds.contains(&(TokenKind::Pseudo, name.into())),
                "{name}: {kinds:?}"
            );
        }
    }

    #[test]
    fn r_raw_strings_infix_and_special_identifiers() {
        let r = lexer("r");
        let kinds = tokens_of(&r, r#"s <- r"(a ) b)""#);
        assert!(
            kinds.contains(&(TokenKind::RawStringDouble, r#"r"(a ) b)""#.into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&r, r#"t <- R'--[a ) -]--'"#);
        assert!(
            kinds.contains(&(TokenKind::RawStringSingle, r#"R'--[a ) -]--'"#.into())),
            "{kinds:?}"
        );
        let first = r#"s <- r"{line1"#;
        let (tokens, state) = r.tokenize_line(first, LexState::default());
        let texts = token_texts(first, &tokens);
        assert!(
            texts.contains(&(TokenKind::RawStringDouble, r#"r"{line1"#.into())),
            "{texts:?}"
        );
        assert!(state.r_raw.is_some());
        let second = "line2}\"";
        let (tokens, state) = r.tokenize_line(second, state);
        let texts = token_texts(second, &tokens);
        assert!(
            texts.contains(&(TokenKind::RawStringDouble, "line2}\"".into())),
            "{texts:?}"
        );
        assert!(state.r_raw.is_none());

        let kinds = tokens_of(&r, "x %in% y %>% f()");
        assert!(
            kinds.contains(&(TokenKind::Infix, "%in%".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Infix, "%>%".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&r, "x %unclosed");
        assert!(
            kinds.contains(&(TokenKind::InfixEol, "%unclosed".into())),
            "{kinds:?}"
        );

        let kinds = tokens_of(&r, "function( ... ) ..1 `my var`");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "...".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Keyword, "..1".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Backtick, "`my var`".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&r, ".5 + 0x1F");
        assert!(
            kinds.contains(&(TokenKind::Number, ".5".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Number, "0x1F".into())),
            "{kinds:?}"
        );

        let kinds = tokens_of(&r, "abbreviate + aareg");
        assert!(
            kinds.contains(&(TokenKind::Keyword2, "abbreviate".into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Type, "aareg".into())),
            "{kinds:?}"
        );

        // Non-opener `r` forms stay normal strings/identifiers, and raw
        // strings may be followed by code or contain `%`/`#`.
        let kinds = tokens_of(&r, r#"r "normal" + r"no opener" + r'foo'"#);
        assert!(
            !kinds.iter().any(|(kind, _)| matches!(
                kind,
                TokenKind::RawStringDouble | TokenKind::RawStringSingle
            )),
            "{kinds:?}"
        );
        let kinds = tokens_of(&r, r#"r"(x)" + 1"#);
        assert!(
            kinds.contains(&(TokenKind::RawStringDouble, r#"r"(x)""#.into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Number, "1".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&r, r#"r"(x)"%in%y"#);
        assert!(
            kinds.contains(&(TokenKind::RawStringDouble, r#"r"(x)""#.into())),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Infix, "%in%".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&r, r#"r"(100% # not comment)""#);
        assert_eq!(
            kinds,
            vec![(
                TokenKind::RawStringDouble,
                r#"r"(100% # not comment)""#.to_string()
            )],
            "{kinds:?}"
        );

        // Multi-line backtick identifiers keep their style across lines.
        let first = "`my";
        let (tokens, state) = r.tokenize_line(first, LexState::default());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Backtick));
        assert!(state.r_backtick);
        let second = "name` + 1";
        let (tokens, state) = r.tokenize_line(second, state);
        let texts = token_texts(second, &tokens);
        assert!(
            texts.contains(&(TokenKind::Backtick, "name`".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Number, "1".into())),
            "{texts:?}"
        );
        assert!(!state.r_backtick);
    }

    #[test]
    fn ruby_names_vars_symbols_and_backticks() {
        let ruby = lexer("ruby");
        let kinds = tokens_of(&ruby, "class Foo < Bar");
        assert!(
            kinds.contains(&(TokenKind::ClassName, "Foo".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&ruby, "def build(x)");
        assert!(
            kinds.contains(&(TokenKind::DefName, "build".into())),
            "{kinds:?}"
        );
        let kinds = tokens_of(&ruby, "def self.build(x)");
        assert!(
            kinds.contains(&(TokenKind::Keyword, "self".into())),
            "{kinds:?}"
        );
        assert!(
            !kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::DefName && text == "self"),
            "{kinds:?}"
        );
        let kinds = tokens_of(&ruby, "module MyMod; end");
        assert!(
            kinds.contains(&(TokenKind::ModuleName, "MyMod".into())),
            "{kinds:?}"
        );

        let kinds = tokens_of(
            &ruby,
            "@count += 1; @@total = $global; :sym; :@x; :$y; `echo hi`; 'c'; \"s\"",
        );
        for (kind, text) in [
            (TokenKind::InstanceVar, "@count"),
            (TokenKind::ClassVar, "@@total"),
            (TokenKind::Global, "$global"),
            (TokenKind::Symbol, ":sym"),
            (TokenKind::Symbol, ":@x"),
            (TokenKind::Symbol, ":$y"),
            (TokenKind::Backtick, "`echo hi`"),
            (TokenKind::Char, "'c'"),
            (TokenKind::String, "\"s\""),
        ] {
            assert!(kinds.contains(&(kind, text.into())), "{text}: {kinds:?}");
        }

        let kinds = tokens_of(&ruby, "Foo::Bar :foo?");
        assert!(
            kinds.contains(&(TokenKind::Operator, "::".into())),
            "{kinds:?}"
        );
        assert!(
            !kinds
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Symbol && text == "::"),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(TokenKind::Symbol, ":foo?".into())),
            "{kinds:?}"
        );

        // Ruby special global variables.
        let kinds = tokens_of(&ruby, "$! $~ $1 $-w $$ $&");
        for text in ["$!", "$~", "$1", "$-w", "$$", "$&"] {
            assert!(
                kinds.contains(&(TokenKind::Global, text.into())),
                "{text}: {kinds:?}"
            );
        }

        // Method calls after `.` are not keywords and must not start pending
        // class/def names.
        for line in [
            "obj.class then y end",
            "obj.class rescue nil",
            "obj.class if cond",
        ] {
            let kinds = tokens_of(&ruby, line);
            assert!(
                !kinds.iter().any(|(kind, _)| *kind == TokenKind::ClassName),
                "{line}: {kinds:?}"
            );
            assert!(
                !kinds
                    .iter()
                    .any(|(kind, text)| *kind == TokenKind::Keyword && text == "class"),
                "{line}: {kinds:?}"
            );
            let last = line.split_whitespace().nth(1).expect("keyword");
            assert!(
                kinds.contains(&(TokenKind::Keyword, last.into())),
                "{line}: {kinds:?}"
            );
        }

        // Multi-line single-quoted strings stay CHARACTER.
        let (tokens, state) = ruby.tokenize_line("x = 'line1", LexState::default());
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Char && t.start == 4),
            "{tokens:?}"
        );
        assert_eq!(state.in_string, Some('\''));
        let (tokens, state) = ruby.tokenize_line("line2'", state);
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Char && t.start == 0 && t.end == 6),
            "{tokens:?}"
        );
        assert_eq!(state.in_string, None);
    }

    #[test]
    fn style_names_resolve_css_and_markup_styles() {
        let table = crate::style::StyleTable::embedded();
        let css = table.lexer("css").expect("css styles");
        assert_eq!(
            css.first_of(TokenKind::Identifier.style_names())
                .map(|style| style.name.as_str()),
            Some("IDENTIFIER")
        );
        assert_eq!(
            css.first_of(TokenKind::Class.style_names())
                .map(|style| style.name.as_str()),
            Some("CLASS")
        );
        assert_eq!(
            css.first_of(TokenKind::UnknownPseudo.style_names())
                .map(|style| style.name.as_str()),
            Some("UNKNOWN PSEUDOCLASS")
        );
        assert_eq!(
            css.first_of(TokenKind::LegacyPseudoElement.style_names())
                .map(|style| style.name.as_str()),
            Some("LEGACY PSEUDOELEMENT")
        );
        let html = table.lexer("html").expect("html styles");
        assert_eq!(
            html.first_of(TokenKind::Tag.style_names())
                .map(|style| style.name.as_str()),
            Some("TAG")
        );
        assert_eq!(
            html.first_of(TokenKind::TagEnd.style_names())
                .map(|style| style.name.as_str()),
            Some("TAG END")
        );
        assert_eq!(
            html.first_of(TokenKind::String.style_names())
                .map(|style| style.name.as_str()),
            Some("DOUBLE STRING")
        );
        assert_eq!(
            html.first_of(TokenKind::Char.style_names())
                .map(|style| style.name.as_str()),
            Some("SINGLE STRING")
        );
        let php_styles = table.lexer("php").expect("php styles");
        assert_eq!(
            php_styles
                .first_of(TokenKind::QuestionMark.style_names())
                .map(|style| style.name.as_str()),
            Some("QUESTION MARK")
        );
        assert_eq!(
            php_styles
                .first_of(TokenKind::Substyle(6).style_names())
                .map(|style| style.name.as_str()),
            Some("PREDEFINED")
        );
        assert_eq!(
            php_styles
                .first_of(TokenKind::Substyle(7).style_names())
                .map(|style| style.name.as_str()),
            Some("FUNCS AND METHODS 1")
        );
        assert_eq!(
            php_styles
                .first_of(TokenKind::Substyle(8).style_names())
                .map(|style| style.name.as_str()),
            Some("FUNCS AND METHODS 2")
        );
        assert_eq!(
            php_styles
                .first_of(TokenKind::StringVariable.style_names())
                .map(|style| style.name.as_str()),
            Some("STRING VARIABLE")
        );
        assert_eq!(
            php_styles
                .first_of(TokenKind::ComplexVariable.style_names())
                .map(|style| style.name.as_str()),
            Some("COMPLEX VARIABLE")
        );
        let bash_styles = table.lexer("bash").expect("bash styles");
        for (kind, name) in [
            (TokenKind::Param, "PARAM"),
            (TokenKind::Scalar, "SCALAR"),
            (TokenKind::Backtick, "BACKTICKS"),
            (TokenKind::HereDelim, "HERE DELIM"),
            (TokenKind::HereQ, "HERE Q"),
        ] {
            assert_eq!(
                bash_styles
                    .first_of(kind.style_names())
                    .map(|style| style.name.as_str()),
                Some(name),
                "{kind:?}"
            );
        }
        let ruby_styles = table.lexer("ruby").expect("ruby styles");
        for (kind, name) in [
            (TokenKind::ClassName, "CLASS NAME"),
            (TokenKind::DefName, "DEF NAME"),
            (TokenKind::ModuleName, "MODULE NAME"),
            (TokenKind::Global, "GLOBAL"),
            (TokenKind::InstanceVar, "INSTANCE VAR"),
            (TokenKind::ClassVar, "CLASS VAR"),
            (TokenKind::Symbol, "SYMBOL"),
            (TokenKind::Backtick, "BACKTICKS"),
        ] {
            assert_eq!(
                ruby_styles
                    .first_of(kind.style_names())
                    .map(|style| style.name.as_str()),
                Some(name),
                "{kind:?}"
            );
        }
        let r_styles = table.lexer("r").expect("r styles");
        assert_eq!(
            r_styles
                .first_of(TokenKind::Substyle(1).style_names())
                .map(|style| style.name.as_str()),
            Some("BUILTIN OBJECTS")
        );
        assert_eq!(
            r_styles
                .first_of(TokenKind::Keyword2.style_names())
                .map(|style| style.name.as_str()),
            Some("BASE PKG FUNCTION")
        );
        assert_eq!(
            r_styles
                .first_of(TokenKind::Type.style_names())
                .map(|style| style.name.as_str()),
            Some("REC PKG FUNCTION")
        );
        for (kind, name) in [
            (TokenKind::RawStringDouble, "RAWSTRING"),
            (TokenKind::RawStringSingle, "RAWSTRING2"),
            (TokenKind::Infix, "INFIX"),
            (TokenKind::InfixEol, "INFIXEOL"),
            (TokenKind::Backtick, "BACKTICKS"),
        ] {
            assert_eq!(
                r_styles
                    .first_of(kind.style_names())
                    .map(|style| style.name.as_str()),
                Some(name),
                "{kind:?}"
            );
        }
        let js = table.lexer("javascript").expect("javascript styles");
        assert_eq!(
            js.first_of(TokenKind::String.style_names())
                .map(|style| style.name.as_str()),
            Some("DOUBLE STRING")
        );
        assert_eq!(
            js.first_of(TokenKind::TemplateString.style_names())
                .map(|style| style.name.as_str()),
            Some("TEMPLATE LIT. (CLIENT)")
        );
        let python_styles = table.lexer("python").expect("python styles");
        assert_eq!(
            python_styles
                .first_of(TokenKind::ClassName.style_names())
                .map(|style| style.name.as_str()),
            Some("CLASS NAME")
        );
        assert_eq!(
            python_styles
                .first_of(TokenKind::FStringDouble.style_names())
                .map(|style| style.name.as_str()),
            Some("F STRING")
        );
        assert_eq!(
            python_styles
                .first_of(TokenKind::TripleDouble.style_names())
                .map(|style| style.name.as_str()),
            Some("TRIPLE DOUBLE")
        );
        let python = table.lexer("python").expect("python styles");
        assert_eq!(
            python
                .first_of(TokenKind::String.style_names())
                .map(|style| style.name.as_str()),
            Some("STRING")
        );
        assert_eq!(
            python
                .first_of(TokenKind::DefName.style_names())
                .map(|style| style.name.as_str()),
            Some("DEF NAME")
        );
        assert_eq!(
            python
                .first_of(TokenKind::Decorator.style_names())
                .map(|style| style.name.as_str()),
            Some("DECORATOR")
        );
        assert_eq!(
            python
                .first_of(TokenKind::FStringSingle.style_names())
                .map(|style| style.name.as_str()),
            Some("F CHARACTER")
        );
        assert_eq!(
            python
                .first_of(TokenKind::FTripleDouble.style_names())
                .map(|style| style.name.as_str()),
            Some("F TRIPLEDOUBLE")
        );
        // TypeScript has no TEMPLATE LIT. style; falls back to STRING.
        let typescript = table.lexer("typescript").expect("typescript styles");
        assert_eq!(
            typescript
                .first_of(TokenKind::TemplateString.style_names())
                .map(|style| style.name.as_str()),
            Some("STRING")
        );
    }

    #[test]
    fn yaml_keys_comments_and_scalars() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "name: value # note"),
            vec![
                (TokenKind::Identifier, "name".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
                (TokenKind::Comment, "# note".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "  # full line"),
            vec![(TokenKind::Comment, "# full line".to_string())]
        );
        // `#` without preceding whitespace stays part of a plain scalar.
        assert_eq!(
            tokens_of(&yaml, "url: a#b"),
            vec![
                (TokenKind::Identifier, "url".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "a#b".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "key: value#not-comment"),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value#not-comment".to_string()),
            ]
        );
    }

    #[test]
    fn yaml_quoted_strings() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "desc: \"a # b\" # c"),
            vec![
                (TokenKind::Identifier, "desc".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "\"a # b\"".to_string()),
                (TokenKind::Comment, "# c".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "msg: 'it''s # ok'"),
            vec![
                (TokenKind::Identifier, "msg".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "'it''s # ok'".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "esc: \"a \\\"quoted\\\" # b\""),
            vec![
                (TokenKind::Identifier, "esc".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "\"a \\\"quoted\\\" # b\"".to_string()),
            ]
        );

        // Multi-line double-quoted string continuation.
        let (tokens, state) = yaml.tokenize_line("desc: \"first line", LexState::default());
        assert_eq!(
            token_texts("desc: \"first line", &tokens),
            vec![
                (TokenKind::Identifier, "desc".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "\"first line".to_string()),
            ]
        );
        let (tokens, state) = yaml.tokenize_line("  second # not comment\" # done", state);
        assert_eq!(
            token_texts("  second # not comment\" # done", &tokens),
            vec![
                (TokenKind::String, "  second # not comment\"".to_string()),
                (TokenKind::Comment, "# done".to_string()),
            ]
        );
        assert_eq!(state.in_string, None);

        // Multi-line single-quoted string continuation.
        let (_, state) = yaml.tokenize_line("msg: 'first", LexState::default());
        let (tokens, state) = yaml.tokenize_line("  second'", state);
        assert_eq!(
            token_texts("  second'", &tokens),
            vec![(TokenKind::String, "  second'".to_string())]
        );
        assert_eq!(state.in_string, None);
    }

    #[test]
    fn yaml_keywords_numbers_and_references() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "enabled: true"),
            vec![
                (TokenKind::Identifier, "enabled".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Keyword, "true".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "nothing: null"),
            vec![
                (TokenKind::Identifier, "nothing".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Keyword, "null".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "count: -42"),
            vec![
                (TokenKind::Identifier, "count".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "-42".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "ratio: 3.14"),
            vec![
                (TokenKind::Identifier, "ratio".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "3.14".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "hex: 0x1F"),
            vec![
                (TokenKind::Identifier, "hex".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "0x1F".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "base: &anchor"),
            vec![
                (TokenKind::Identifier, "base".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Reference, "&anchor".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "ref: *anchor # note"),
            vec![
                (TokenKind::Identifier, "ref".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Reference, "*anchor".to_string()),
                (TokenKind::Comment, "# note".to_string()),
            ]
        );
    }

    #[test]
    fn yaml_document_markers() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "---"),
            vec![(TokenKind::Document, "---".to_string())]
        );
        assert_eq!(
            tokens_of(&yaml, "..."),
            vec![(TokenKind::Document, "...".to_string())]
        );
        assert_eq!(
            tokens_of(&yaml, "--- # start"),
            vec![(TokenKind::Document, "--- # start".to_string())]
        );
        let kinds = tokens_of(&yaml, "---foo");
        assert!(
            !kinds.iter().any(|(kind, _)| *kind == TokenKind::Document),
            "{kinds:?}"
        );
    }

    #[test]
    fn yaml_sequence_block_scalars_and_anchors() {
        let yaml = lexer("yaml");
        let (tokens, state) = yaml.tokenize_line("- key: |", LexState::default());
        assert_eq!(state.yaml_block_indent, Some(2), "{tokens:?}");
        assert!(
            token_texts("- key: |", &tokens).contains(&(TokenKind::Text, "|".into())),
            "{tokens:?}"
        );
        let (tokens, state) = yaml.tokenize_line("    body", state);
        assert_eq!(
            token_texts("    body", &tokens),
            vec![(TokenKind::Text, "    body".to_string())]
        );
        let (tokens, state) = yaml.tokenize_line("  other: 1", state);
        let texts = token_texts("  other: 1", &tokens);
        assert!(
            texts.contains(&(TokenKind::Identifier, "other".into())),
            "{texts:?}"
        );
        assert!(
            texts.contains(&(TokenKind::Number, "1".into())),
            "{texts:?}"
        );
        assert_eq!(state.yaml_block_indent, None);

        let (tokens, state) = yaml.tokenize_line("val: &a |", LexState::default());
        let texts = token_texts("val: &a |", &tokens);
        assert!(
            texts.contains(&(TokenKind::Reference, "&a".into())),
            "{texts:?}"
        );
        assert!(texts.contains(&(TokenKind::Text, "|".into())), "{texts:?}");
        assert_eq!(state.yaml_block_indent, Some(0));
        let (tokens, state) = yaml.tokenize_line("  # literal", state);
        assert_eq!(
            token_texts("  # literal", &tokens),
            vec![(TokenKind::Text, "  # literal".to_string())]
        );
        assert_eq!(state.yaml_block_indent, Some(0));
    }

    #[test]
    fn yaml_block_scalars_span_lines() {
        let yaml = lexer("yaml");
        for indicator in ["|", "|-", "|+", ">", ">2", "|2-", ">-2"] {
            let line = format!("script: {indicator}");
            let (tokens, state) = yaml.tokenize_line(&line, LexState::default());
            assert_eq!(
                token_texts(&line, &tokens),
                vec![
                    (TokenKind::Identifier, "script".to_string()),
                    (TokenKind::Operator, ":".to_string()),
                    (TokenKind::Text, indicator.to_string()),
                ],
                "indicator {indicator}"
            );
            let (tokens, state) = yaml.tokenize_line("  echo hi", state);
            assert_eq!(
                token_texts("  echo hi", &tokens),
                vec![(TokenKind::Text, "  echo hi".to_string())],
                "body for {indicator}"
            );
            let (tokens, state) = yaml.tokenize_line("  echo # literal", state);
            assert_eq!(
                token_texts("  echo # literal", &tokens),
                vec![(TokenKind::Text, "  echo # literal".to_string())],
                "comment in body for {indicator}"
            );
            // Blank lines keep the block scalar active.
            let (tokens, state) = yaml.tokenize_line("", state);
            assert!(tokens.is_empty());
            let (tokens, state) = yaml.tokenize_line("next: value", state);
            assert_eq!(
                token_texts("next: value", &tokens),
                vec![
                    (TokenKind::Identifier, "next".to_string()),
                    (TokenKind::Operator, ":".to_string()),
                    (TokenKind::String, "value".to_string()),
                ],
                "dedent after {indicator}"
            );
            let (tokens, _) = yaml.tokenize_line("  still: text", state);
            assert!(tokens.iter().any(|t| t.kind == TokenKind::Identifier));
        }

        // Nested block scalar ends at the parent indentation.
        let (tokens, state) = yaml.tokenize_line("  run: >", LexState::default());
        assert_eq!(
            token_texts("  run: >", &tokens),
            vec![
                (TokenKind::Identifier, "run".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Text, ">".to_string()),
            ]
        );
        let (_, state) = yaml.tokenize_line("    line one", state);
        let (tokens, state) = yaml.tokenize_line("  after: 1", state);
        assert_eq!(
            token_texts("  after: 1", &tokens),
            vec![
                (TokenKind::Identifier, "after".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        let (tokens, _) = yaml.tokenize_line("    - 2", state);
        assert_eq!(
            token_texts("    - 2", &tokens),
            vec![
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Number, "2".to_string()),
            ]
        );

        // Comment after the indicator is still a comment; invalid text and
        // tab indentation are errors.
        let (tokens, state) = yaml.tokenize_line("key: | # note", LexState::default());
        assert_eq!(
            token_texts("key: | # note", &tokens),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Text, "|".to_string()),
                (TokenKind::Comment, "# note".to_string()),
            ]
        );
        let (_, state) = yaml.tokenize_line("  body", state);
        assert!(state.yaml_block_indent.is_some());
        assert_eq!(
            tokens_of(&yaml, "key: |bad"),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Error, "|bad".to_string()),
            ]
        );
        for line in ["key: | oops", "key: |2 oops", "key: >2- oops"] {
            let (tokens, state) = yaml.tokenize_line(line, LexState::default());
            assert_eq!(
                token_texts(line, &tokens),
                vec![
                    (TokenKind::Identifier, "key".to_string()),
                    (TokenKind::Operator, ":".to_string()),
                    (TokenKind::Error, line[5..].to_string()),
                ],
                "{line}"
            );
            assert_eq!(state.yaml_block_indent, None, "{line}");
            let (tokens, _) = yaml.tokenize_line("  next", state);
            assert_eq!(
                token_texts("  next", &tokens),
                vec![(TokenKind::String, "next".to_string())],
                "{line}"
            );
        }
        assert_eq!(
            tokens_of(&yaml, "\tkey: value"),
            vec![(TokenKind::Error, "\tkey: value".to_string())]
        );
    }

    #[test]
    fn yaml_nested_collections_and_crlf() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "server:"),
            vec![
                (TokenKind::Identifier, "server".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "  ports:"),
            vec![
                (TokenKind::Identifier, "ports".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "    - 80"),
            vec![
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Number, "80".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "- name: foo # item"),
            vec![
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Identifier, "name".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "foo".to_string()),
                (TokenKind::Comment, "# item".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "list: [1, true, \"x\"]"),
            vec![
                (TokenKind::Identifier, "list".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Keyword, "true".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::String, "\"x\"".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
        // CRLF line endings do not leak `\r` into the value or comment token.
        let (tokens, state) = yaml.tokenize_line("key: value\r", LexState::default());
        assert_eq!(
            token_texts("key: value\r", &tokens),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(state.yaml_block_indent, None);
        let (tokens, _) = yaml.tokenize_line("# note\r", LexState::default());
        assert_eq!(
            token_texts("# note\r", &tokens),
            vec![(TokenKind::Comment, "# note".to_string())]
        );
        let (_, state) = yaml.tokenize_line("key: |\r", LexState::default());
        let (tokens, _) = yaml.tokenize_line("  body\r", state);
        assert_eq!(
            token_texts("  body\r", &tokens),
            vec![(TokenKind::Text, "  body".to_string())]
        );
    }

    #[test]
    fn yaml_flow_mapping_keys_and_sequences() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "obj: {a: 1, b: [x, y]}"),
            vec![
                (TokenKind::Identifier, "obj".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::String, "x".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::String, "y".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
        // Nested flow mappings and sequences keep independent key positions.
        assert_eq!(
            tokens_of(&yaml, "outer: {a: {b: 2}, c: [d, {e: 3}]}"),
            vec![
                (TokenKind::Identifier, "outer".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, "}".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Identifier, "c".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::String, "d".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Identifier, "e".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "3".to_string()),
                (TokenKind::Operator, "}".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
        // Quoted keys inside flow mappings use the key style.
        assert_eq!(
            tokens_of(&yaml, "m: {\"a\": 1, 'b': 2}"),
            vec![
                (TokenKind::Identifier, "m".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Identifier, "\"a\"".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Identifier, "'b'".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
        // Flow sequence entries are values, not keys; a mapping inside a block
        // sequence still identifies its keys.
        assert_eq!(
            tokens_of(&yaml, "seq: [alpha, beta]"),
            vec![
                (TokenKind::Identifier, "seq".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::String, "alpha".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::String, "beta".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "- {a: 1}"),
            vec![
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
    }

    #[test]
    fn yaml_multiline_flow_mapping_state() {
        let yaml = lexer("yaml");
        let (tokens, state) = yaml.tokenize_line("obj: {a: 1,", LexState::default());
        assert_eq!(
            state.yaml_flow_stack,
            vec![YamlFlowContext::Mapping { expect_key: true }]
        );
        assert!(token_texts("obj: {a: 1,", &tokens).contains(&(TokenKind::Identifier, "a".into())));

        let (tokens, state) = yaml.tokenize_line("  b: [x,", state);
        assert_eq!(
            token_texts("  b: [x,", &tokens),
            vec![
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::String, "x".to_string()),
                (TokenKind::Operator, ",".to_string()),
            ]
        );
        assert_eq!(
            state.yaml_flow_stack,
            vec![
                YamlFlowContext::Mapping { expect_key: false },
                YamlFlowContext::Sequence,
            ]
        );

        let (tokens, state) = yaml.tokenize_line("    y]", state);
        assert_eq!(
            token_texts("    y]", &tokens),
            vec![
                (TokenKind::String, "y".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
        assert_eq!(
            state.yaml_flow_stack,
            vec![YamlFlowContext::Mapping { expect_key: false }]
        );

        let (tokens, state) = yaml.tokenize_line("}", state);
        assert_eq!(
            token_texts("}", &tokens),
            vec![(TokenKind::Operator, "}".to_string())]
        );
        assert!(state.yaml_flow_stack.is_empty());

        // After the flow collection closes, block mapping handling resumes.
        let (tokens, _) = yaml.tokenize_line("next: value", state);
        assert_eq!(
            token_texts("next: value", &tokens),
            vec![
                (TokenKind::Identifier, "next".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
    }

    #[test]
    fn yaml_tags_use_reference_style() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "key: !!str 123"),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Reference, "!!str".to_string()),
                (TokenKind::Number, "123".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "key: !!int value"),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Reference, "!!int".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "key: !custom value"),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Reference, "!custom".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "key: !<tag:yaml.org,2002:str> value"),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Reference, "!<tag:yaml.org,2002:str>".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "list: [!!str x, !custom y]"),
            vec![
                (TokenKind::Identifier, "list".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Reference, "!!str".to_string()),
                (TokenKind::String, "x".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Reference, "!custom".to_string()),
                (TokenKind::String, "y".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "!!str key: value"),
            vec![
                (TokenKind::Reference, "!!str".to_string()),
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
    }

    #[test]
    fn yaml_block_plain_scalars_and_tags_before_block_scalars() {
        let yaml = lexer("yaml");
        // Brackets/braces inside block plain scalars do not open flow state.
        for line in ["key: a[b", "key: a{b", "key: a,b]"] {
            let (tokens, state) = yaml.tokenize_line(line, LexState::default());
            assert!(
                state.yaml_flow_stack.is_empty(),
                "{line}: {:?}",
                state.yaml_flow_stack
            );
            let texts = token_texts(line, &tokens);
            assert_eq!(texts[0], (TokenKind::Identifier, "key".to_string()));
            assert_eq!(texts[1], (TokenKind::Operator, ":".to_string()));
            assert_eq!(texts.len(), 3, "{line}: {texts:?}");
        }
        let (tokens, state) = yaml.tokenize_line("key: a[b", LexState::default());
        assert_eq!(token_texts("key: a[b", &tokens)[2].1, "a[b");
        let (tokens, _) = yaml.tokenize_line("next: value", state);
        assert_eq!(
            token_texts("next: value", &tokens),
            vec![
                (TokenKind::Identifier, "next".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );

        // Tags may precede a block scalar indicator.
        let (tokens, state) = yaml.tokenize_line("key: !!str |", LexState::default());
        assert_eq!(
            token_texts("key: !!str |", &tokens),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Reference, "!!str".to_string()),
                (TokenKind::Text, "|".to_string()),
            ]
        );
        assert_eq!(state.yaml_block_indent, Some(0));
        let (tokens, _) = yaml.tokenize_line("  body line", state);
        assert_eq!(
            token_texts("  body line", &tokens),
            vec![(TokenKind::Text, "  body line".to_string())]
        );
        let (tokens, state) = yaml.tokenize_line("key: !tag >", LexState::default());
        assert_eq!(
            token_texts("key: !tag >", &tokens),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Reference, "!tag".to_string()),
                (TokenKind::Text, ">".to_string()),
            ]
        );
        assert_eq!(state.yaml_block_indent, Some(0));
    }

    #[test]
    fn yaml_explicit_keys() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "? key"),
            vec![
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Identifier, "key".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "? key # note"),
            vec![
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Comment, "# note".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "? \"quoted key\""),
            vec![
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Identifier, "\"quoted key\"".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "? key: value"),
            vec![
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "? [a, b]"),
            vec![
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
        let (tokens, state) = yaml.tokenize_line("? [a, b]", LexState::default());
        assert!(state.yaml_flow_stack.is_empty());
        assert_eq!(
            token_texts("? [a, b]", &tokens)
                .into_iter()
                .filter(|(kind, _)| *kind == TokenKind::Identifier)
                .map(|(_, text)| text)
                .collect::<Vec<_>>(),
            vec!["a".to_string(), "b".to_string()]
        );
        let (tokens, _) = yaml.tokenize_line(": value", state);
        assert_eq!(
            token_texts(": value", &tokens),
            vec![
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        // A `?` that is not followed by whitespace remains part of a plain key.
        assert_eq!(
            tokens_of(&yaml, "?foo: bar"),
            vec![
                (TokenKind::Identifier, "?foo".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "bar".to_string()),
            ]
        );
        // Explicit key indicator inside a flow mapping.
        assert_eq!(
            tokens_of(&yaml, "flow: {? key: value}"),
            vec![
                (TokenKind::Identifier, "flow".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
    }

    #[test]
    fn yaml_flow_compound_keys() {
        let yaml = lexer("yaml");
        assert_eq!(
            tokens_of(&yaml, "m: {[a]: b}"),
            vec![
                (TokenKind::Identifier, "m".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "b".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "flow: {? [a, b]: c}"),
            vec![
                (TokenKind::Identifier, "flow".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "c".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
        // A flow mapping used as a key keeps its own key/value classification.
        assert_eq!(
            tokens_of(&yaml, "m: { {a: 1}: b }"),
            vec![
                (TokenKind::Identifier, "m".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "}".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "b".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
        // Block-level single-line flow collection keys are parsed as flow too.
        assert_eq!(
            tokens_of(&yaml, "[a]: b"),
            vec![
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "b".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&yaml, "{a: 1}: b"),
            vec![
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "}".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "b".to_string()),
            ]
        );

        // Multiline compound key keeps its KeySequence context and closes it.
        let (tokens, state) = yaml.tokenize_line("obj: {[a,", LexState::default());
        assert_eq!(
            token_texts("obj: {[a,", &tokens),
            vec![
                (TokenKind::Identifier, "obj".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ",".to_string()),
            ]
        );
        assert_eq!(
            state.yaml_flow_stack,
            vec![
                YamlFlowContext::Mapping { expect_key: true },
                YamlFlowContext::KeySequence,
            ]
        );
        let (tokens, state) = yaml.tokenize_line("  b]: c}", state);
        assert_eq!(
            token_texts("  b]: c}", &tokens),
            vec![
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "c".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
        assert!(state.yaml_flow_stack.is_empty());
    }

    #[test]
    fn yaml_multiline_block_flow_keys() {
        let yaml = lexer("yaml");

        // Block-level multi-line flow sequence key promotes direct entries to
        // key tokens and closes both the collection and the block key.
        let (tokens, state) = yaml.tokenize_line("[a,", LexState::default());
        assert_eq!(
            token_texts("[a,", &tokens),
            vec![
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ",".to_string()),
            ]
        );
        assert_eq!(state.yaml_flow_stack, vec![YamlFlowContext::KeySequence]);
        let (tokens, state) = yaml.tokenize_line(" b]: c", state);
        assert_eq!(
            token_texts(" b]: c", &tokens),
            vec![
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "c".to_string()),
            ]
        );
        assert!(state.yaml_flow_stack.is_empty());

        // Quoted entries and nested sequences stay in key mode, while a
        // mapping value after the closing `]:` returns to normal flow/value
        // classification.
        let (tokens, state) = yaml.tokenize_line("[\"a\",", LexState::default());
        assert_eq!(
            token_texts("[\"a\",", &tokens),
            vec![
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "\"a\"".to_string()),
                (TokenKind::Operator, ",".to_string()),
            ]
        );
        let (tokens, state) = yaml.tokenize_line(" [b,", state);
        assert_eq!(
            token_texts(" [b,", &tokens),
            vec![
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, ",".to_string()),
            ]
        );
        assert_eq!(
            state.yaml_flow_stack,
            vec![YamlFlowContext::KeySequence, YamlFlowContext::KeySequence]
        );
        let (tokens, state) = yaml.tokenize_line("  c]]: [d, e]", state);
        assert_eq!(
            token_texts("  c]]: [d, e]", &tokens),
            vec![
                (TokenKind::Identifier, "c".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::String, "d".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::String, "e".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
        assert!(state.yaml_flow_stack.is_empty());

        // Multi-line flow mapping key keeps mapping key/value mode and closes.
        let (tokens, state) = yaml.tokenize_line("{", LexState::default());
        assert_eq!(
            token_texts("{", &tokens),
            vec![(TokenKind::Operator, "{".to_string())]
        );
        assert_eq!(
            state.yaml_flow_stack,
            vec![YamlFlowContext::Mapping { expect_key: true }]
        );
        let (tokens, state) = yaml.tokenize_line(" a: 1", state);
        assert_eq!(
            token_texts(" a: 1", &tokens),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        let (tokens, state) = yaml.tokenize_line("}: c", state);
        assert_eq!(
            token_texts("}: c", &tokens),
            vec![
                (TokenKind::Operator, "}".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "c".to_string()),
            ]
        );
        assert!(state.yaml_flow_stack.is_empty());

        // A block sequence item may itself be a mapping key collection.
        let (tokens, state) = yaml.tokenize_line("- [a,", LexState::default());
        assert_eq!(
            token_texts("- [a,", &tokens),
            vec![
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ",".to_string()),
            ]
        );
        let (tokens, state) = yaml.tokenize_line("   b]: c", state);
        assert_eq!(
            token_texts("   b]: c", &tokens),
            vec![
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "c".to_string()),
            ]
        );
        assert!(state.yaml_flow_stack.is_empty());

        // A single-line standalone flow sequence is not a key.
        assert_eq!(
            tokens_of(&yaml, "[a, b]"),
            vec![
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::String, "a".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::String, "b".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
    }

    #[test]
    fn yaml_explicit_key_multiline_block_nodes() {
        let yaml = lexer("yaml");

        // Indented block mapping key body.
        let (tokens, state) = yaml.tokenize_line("?", LexState::default());
        assert_eq!(
            token_texts("?", &tokens),
            vec![(TokenKind::Operator, "?".to_string())]
        );
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: false,
            })
        );
        let (tokens, state) = yaml.tokenize_line("  a: 1", state);
        assert_eq!(
            token_texts("  a: 1", &tokens),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        let (tokens, state) = yaml.tokenize_line("  b: two", state);
        assert_eq!(
            token_texts("  b: two", &tokens),
            vec![
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "two".to_string()),
            ]
        );
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: true,
            })
        );
        let (tokens, state) = yaml.tokenize_line(": value", state);
        assert_eq!(
            token_texts(": value", &tokens),
            vec![
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(state.yaml_explicit_key, None);

        // Indented block sequence key body, including mapping entries.
        let (_, state) = yaml.tokenize_line("?", LexState::default());
        let (tokens, state) = yaml.tokenize_line("  - a", state);
        assert_eq!(
            token_texts("  - a", &tokens),
            vec![
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Identifier, "a".to_string()),
            ]
        );
        let (tokens, state) = yaml.tokenize_line("  - k: 1", state);
        assert_eq!(
            token_texts("  - k: 1", &tokens),
            vec![
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Identifier, "k".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: true,
            })
        );
        let (_, state) = yaml.tokenize_line(": value", state);
        assert_eq!(state.yaml_explicit_key, None);

        // Block scalar header on the `?` line and its indented text body.
        let (tokens, state) = yaml.tokenize_line("? |", LexState::default());
        assert_eq!(
            token_texts("? |", &tokens),
            vec![
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Text, "|".to_string()),
            ]
        );
        assert_eq!(state.yaml_block_indent, Some(0));
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: true,
            })
        );
        let (tokens, state) = yaml.tokenize_line("  key text", state);
        assert_eq!(
            token_texts("  key text", &tokens),
            vec![(TokenKind::Text, "  key text".to_string())]
        );
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: true,
            })
        );
        let (tokens, state) = yaml.tokenize_line(": value", state);
        assert_eq!(
            token_texts(": value", &tokens),
            vec![
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(state.yaml_block_indent, None);
        assert_eq!(state.yaml_explicit_key, None);

        // Block scalar header on a separate indented key body line.
        let (_, state) = yaml.tokenize_line("?", LexState::default());
        let (tokens, state) = yaml.tokenize_line("  >", state);
        assert_eq!(
            token_texts("  >", &tokens),
            vec![(TokenKind::Text, ">".to_string())]
        );
        assert_eq!(state.yaml_block_indent, Some(2));
        let (tokens, state) = yaml.tokenize_line("    body", state);
        assert_eq!(
            token_texts("    body", &tokens),
            vec![(TokenKind::Text, "    body".to_string())]
        );
        let (_, state) = yaml.tokenize_line(": value", state);
        assert_eq!(state.yaml_explicit_key, None);
    }

    #[test]
    fn yaml_multiline_explicit_keys() {
        let yaml = lexer("yaml");
        let (tokens, state) = yaml.tokenize_line("? key", LexState::default());
        assert_eq!(
            token_texts("? key", &tokens),
            vec![
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Identifier, "key".to_string()),
            ]
        );
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: true,
            })
        );
        let (tokens, state) = yaml.tokenize_line(": value", state);
        assert_eq!(
            token_texts(": value", &tokens),
            vec![
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(state.yaml_explicit_key, None);

        // Bare `?` with the key on the next indented line.
        let (tokens, state) = yaml.tokenize_line("?", LexState::default());
        assert_eq!(
            token_texts("?", &tokens),
            vec![(TokenKind::Operator, "?".to_string())]
        );
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: false,
            })
        );
        let (tokens, state) = yaml.tokenize_line("  key", state);
        assert_eq!(
            token_texts("  key", &tokens),
            vec![(TokenKind::Identifier, "key".to_string())]
        );
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: true,
            })
        );
        let (tokens, state) = yaml.tokenize_line(": value", state);
        assert_eq!(
            token_texts(": value", &tokens),
            vec![
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(state.yaml_explicit_key, None);

        // Continuation line of a multi-line key stays a key token.
        let (_, state) = yaml.tokenize_line("? multi", LexState::default());
        let (tokens, state) = yaml.tokenize_line("  line key", state);
        assert_eq!(
            token_texts("  line key", &tokens),
            vec![(TokenKind::Identifier, "line key".to_string())]
        );
        assert_eq!(
            state.yaml_explicit_key,
            Some(YamlExplicitKey {
                indent: 0,
                has_key: true,
            })
        );

        // A lone `:` separator followed by an indented value line.
        let (tokens, state) = yaml.tokenize_line(":", state);
        assert_eq!(
            token_texts(":", &tokens),
            vec![(TokenKind::Operator, ":".to_string())]
        );
        assert_eq!(state.yaml_explicit_key, None);
        let (tokens, state) = yaml.tokenize_line("  value", state);
        assert_eq!(
            token_texts("  value", &tokens),
            vec![(TokenKind::String, "value".to_string())]
        );
        assert_eq!(state.yaml_explicit_key, None);

        // A dedented ordinary mapping line ends the pending explicit entry.
        let (_, state) = yaml.tokenize_line("? key", LexState::default());
        let (tokens, state) = yaml.tokenize_line("next: value", state);
        assert_eq!(
            token_texts("next: value", &tokens),
            vec![
                (TokenKind::Identifier, "next".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::String, "value".to_string()),
            ]
        );
        assert_eq!(state.yaml_explicit_key, None);
    }

    #[test]
    fn yaml_block_scalar_indent_indicator_validation() {
        let yaml = lexer("yaml");
        for indicator in ["|1", "|9", "|2-", "|-2", "|2+", "|+2", ">+2", ">2-"] {
            let line = format!("key: {indicator}");
            let (tokens, state) = yaml.tokenize_line(&line, LexState::default());
            assert_eq!(
                token_texts(&line, &tokens),
                vec![
                    (TokenKind::Identifier, "key".to_string()),
                    (TokenKind::Operator, ":".to_string()),
                    (TokenKind::Text, indicator.to_string()),
                ],
                "valid indicator {indicator}"
            );
            assert_eq!(state.yaml_block_indent, Some(0), "{indicator}");
        }
        let (tokens, state) = yaml.tokenize_line("key: |2- # note", LexState::default());
        assert_eq!(
            token_texts("key: |2- # note", &tokens),
            vec![
                (TokenKind::Identifier, "key".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Text, "|2-".to_string()),
                (TokenKind::Comment, "# note".to_string()),
            ]
        );
        assert_eq!(state.yaml_block_indent, Some(0));

        for indicator in [
            "|0", ">0", "|10", "|12", "|11", "|22", "|2+3", "|1-2", "|+-", "|-+", "|2--", "|1++",
            ">+2+", "|0-",
        ] {
            let line = format!("key: {indicator}");
            let (tokens, state) = yaml.tokenize_line(&line, LexState::default());
            assert_eq!(
                token_texts(&line, &tokens),
                vec![
                    (TokenKind::Identifier, "key".to_string()),
                    (TokenKind::Operator, ":".to_string()),
                    (TokenKind::Error, indicator.to_string()),
                ],
                "invalid indicator {indicator}"
            );
            assert_eq!(state.yaml_block_indent, None, "{indicator}");
        }
    }

    #[test]
    fn yaml_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let yaml = table.lexer("yaml").expect("yaml styles");
        for (kind, style, color) in [
            (TokenKind::Identifier, "IDENTIFIER", 0x000080),
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
            (TokenKind::Number, "NUMBER", 0xFF8040),
            (TokenKind::Reference, "REFERENCE", 0x804000),
            (TokenKind::Document, "DOCUMENT", 0x0000FF),
            (TokenKind::Text, "TEXT", 0x808080),
            (TokenKind::Error, "ERROR", 0xFF0000),
        ] {
            let resolved = yaml
                .style_for_kind(kind)
                .expect("style for yaml token kind");
            assert_eq!(resolved.name, style, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn yaml_state_resets_for_embedded_markup() {
        let mut state = LexState {
            in_string: Some('"'),
            yaml_block_indent: Some(2),
            yaml_flow_stack: vec![YamlFlowContext::Mapping { expect_key: false }],
            yaml_explicit_key: Some(YamlExplicitKey {
                indent: 0,
                has_key: true,
            }),
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert_eq!(state.in_string, None);
        assert_eq!(state.yaml_block_indent, None);
        assert!(state.yaml_flow_stack.is_empty());
        assert_eq!(state.yaml_explicit_key, None);
    }

    #[test]
    fn toml_tables_keys_and_operators() {
        let toml = lexer("toml");
        assert_eq!(
            tokens_of(&toml, "[table-1]"),
            vec![(TokenKind::Table, "[table-1]".to_string())]
        );
        assert_eq!(
            tokens_of(&toml, "  [[products]]  # empty"),
            vec![
                (TokenKind::Table, "[[products]]".to_string()),
                (TokenKind::CommentLine, "# empty".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "[ dog.\"tater.man\" ]"),
            vec![(TokenKind::Table, "[ dog.\"tater.man\" ]".to_string())]
        );
        assert_eq!(
            tokens_of(&toml, "\"127.0.0.1\" = \"value\""),
            vec![
                (TokenKind::Key, "\"127.0.0.1\"".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "\"value\"".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "'key2' = \"value\""),
            vec![
                (TokenKind::Key, "'key2'".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "\"value\"".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "site.\"google.com\" = true"),
            vec![
                (TokenKind::Key, "site".to_string()),
                (TokenKind::Operator, ".".to_string()),
                (TokenKind::Key, "\"google.com\"".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Keyword, "true".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "fruit . color = \"yellow\"  # c"),
            vec![
                (TokenKind::Key, "fruit".to_string()),
                (TokenKind::Operator, ".".to_string()),
                (TokenKind::Key, "color".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "\"yellow\"".to_string()),
                (TokenKind::CommentLine, "# c".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "1234 = \"value\""),
            vec![
                (TokenKind::Key, "1234".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "\"value\"".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "bare-key_1 = 1"),
            vec![
                (TokenKind::Key, "bare-key_1".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "invalid"),
            vec![(TokenKind::Key, "invalid".to_string())]
        );
        assert_eq!(
            tokens_of(&toml, "true = false"),
            vec![
                (TokenKind::Key, "true".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Keyword, "false".to_string()),
            ]
        );
    }

    #[test]
    fn toml_strings_and_escapes() {
        let toml = lexer("toml");
        assert_eq!(
            tokens_of(&toml, r#"str = "a\nb\"c""#),
            vec![
                (TokenKind::Key, "str".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "\"a".to_string()),
                (TokenKind::EscapeChar, "\\n".to_string()),
                (TokenKind::String, "b".to_string()),
                (TokenKind::EscapeChar, "\\\"".to_string()),
                (TokenKind::String, "c\"".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, r#"esc = "\x41\u00E9\U0001F600""#),
            vec![
                (TokenKind::Key, "esc".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "\"".to_string()),
                (TokenKind::EscapeChar, "\\x41".to_string()),
                (TokenKind::EscapeChar, "\\u00E9".to_string()),
                (TokenKind::EscapeChar, "\\U0001F600".to_string()),
                (TokenKind::String, "\"".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, r#"winpath = 'C:\Users\nodejs'"#),
            vec![
                (TokenKind::Key, "winpath".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Char, r#"'C:\Users\nodejs'"#.to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, r#"s = """are the same""""#),
            vec![
                (TokenKind::Key, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::TripleDouble, r#""""are the same""""#.to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "s = '''type'''"),
            vec![
                (TokenKind::Key, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::TripleSingle, "'''type'''".to_string()),
            ]
        );
        // Unterminated single-line strings are STRING EOL and reset next line.
        let (tokens, state) = toml.tokenize_line("key = \"unterminated", LexState::default());
        assert_eq!(
            token_texts("key = \"unterminated", &tokens),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::StringEol, "\"unterminated".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());
        let (tokens, state) = toml.tokenize_line("key = 'other", LexState::default());
        assert_eq!(
            token_texts("key = 'other", &tokens),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::StringEol, "'other".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn toml_invalid_escapes_are_errors() {
        let toml = lexer("toml");
        for line in [
            r#"s = "\q""#,
            r#"s = "\x4""#,
            r#"s = "\u12""#,
            r#"s = "\U1234""#,
        ] {
            let kinds = tokens_of(&toml, line);
            assert!(
                kinds.iter().any(|(kind, _)| *kind == TokenKind::Error),
                "{line}: {kinds:?}"
            );
            assert!(
                !kinds.iter().any(|(kind, _)| *kind == TokenKind::EscapeChar),
                "{line}: {kinds:?}"
            );
        }
    }

    #[test]
    fn toml_multiline_continuation_trims_leading_whitespace() {
        let toml = lexer("toml");
        let first = "s = \"\"\"line1\\";
        let (_, state) = toml.tokenize_line(first, LexState::default());
        assert!(state.in_triple);
        assert!(state.toml_trim_indent);
        let second = "    line2";
        let (tokens, state) = toml.tokenize_line(second, state);
        assert_eq!(
            token_texts(second, &tokens),
            vec![(TokenKind::TripleDouble, "line2".to_string())]
        );
        assert!(state.in_triple);
    }

    #[test]
    fn toml_multiline_strings() {
        let toml = lexer("toml");
        let first = "s = \"\"\"line1\\";
        let (tokens, state) = toml.tokenize_line(first, LexState::default());
        assert_eq!(
            token_texts(first, &tokens),
            vec![
                (TokenKind::Key, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::TripleDouble, "\"\"\"line1\\".to_string()),
            ]
        );
        assert_eq!(state.in_string, Some('"'));
        assert!(state.in_triple);

        let second = "line2\\nline3";
        let (tokens, state) = toml.tokenize_line(second, state);
        assert_eq!(
            token_texts(second, &tokens),
            vec![
                (TokenKind::TripleDouble, "line2".to_string()),
                (TokenKind::EscapeChar, "\\n".to_string()),
                (TokenKind::TripleDouble, "line3".to_string()),
            ]
        );
        assert!(state.in_triple);

        let third = "last\"\"\" # done";
        let (tokens, state) = toml.tokenize_line(third, state);
        assert_eq!(
            token_texts(third, &tokens),
            vec![
                (TokenKind::TripleDouble, "last\"\"\"".to_string()),
                (TokenKind::CommentLine, "# done".to_string()),
            ]
        );
        assert_eq!(state.in_string, None);
        assert!(!state.in_triple);

        let (tokens, state) = toml.tokenize_line("raw = '''line", LexState::default());
        assert_eq!(
            token_texts("raw = '''line", &tokens),
            vec![
                (TokenKind::Key, "raw".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::TripleSingle, "'''line".to_string()),
            ]
        );
        assert_eq!(state.in_string, Some('\''));
        assert!(state.in_triple);
        let second = "it's '' ok";
        let (tokens, state) = toml.tokenize_line(second, state);
        assert_eq!(
            token_texts(second, &tokens),
            vec![(TokenKind::TripleSingle, "it's '' ok".to_string())]
        );
        assert!(state.in_triple);
        let third = "end'''";
        let (tokens, state) = toml.tokenize_line(third, state);
        assert_eq!(
            token_texts(third, &tokens),
            vec![(TokenKind::TripleSingle, "end'''".to_string())]
        );
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn toml_numbers_datetimes_keywords_and_identifiers() {
        let toml = lexer("toml");
        for (line, text) in [
            ("int = 42", "42"),
            ("hex = 0xDEAD_BEEF", "0xDEAD_BEEF"),
            ("oct = 0o755", "0o755"),
            ("bin = 0b1101", "0b1101"),
            ("flt = 3.1415", "3.1415"),
            ("exp = 6.626e-34", "6.626e-34"),
            ("sep = 1_000_000", "1_000_000"),
        ] {
            let kinds = tokens_of(&toml, line);
            assert!(
                kinds.contains(&(TokenKind::Number, text.to_string())),
                "{line}: {kinds:?}"
            );
        }
        assert_eq!(
            tokens_of(&toml, "neg = -17"),
            vec![
                (TokenKind::Key, "neg".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Number, "17".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "pos = +99"),
            vec![
                (TokenKind::Key, "pos".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "99".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "sf = +inf"),
            vec![
                (TokenKind::Key, "sf".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Keyword, "inf".to_string()),
            ]
        );
        for (line, word) in [
            ("bool1 = true", "true"),
            ("bool2 = false", "false"),
            ("n = nan", "nan"),
            ("i = inf", "inf"),
        ] {
            let kinds = tokens_of(&toml, line);
            assert!(
                kinds.contains(&(TokenKind::Keyword, word.to_string())),
                "{line}: {kinds:?}"
            );
        }
        assert_eq!(
            tokens_of(&toml, "key = identifier"),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "identifier".to_string()),
            ]
        );
        for (line, text) in [
            ("odt = 1979-05-27T07:32:00Z", "1979-05-27T07:32:00Z"),
            (
                "odt = 1979-05-27 00:32:00-07:00",
                "1979-05-27 00:32:00-07:00",
            ),
            (
                "ldt = 1979-05-27T00:32:00.999999",
                "1979-05-27T00:32:00.999999",
            ),
            ("ld = 1979-05-27", "1979-05-27"),
            ("lt = 07:32:00", "07:32:00"),
            ("lt = 00:32:00.999999", "00:32:00.999999"),
        ] {
            let kinds = tokens_of(&toml, line);
            assert!(
                kinds.contains(&(TokenKind::Datetime, text.to_string())),
                "{line}: {kinds:?}"
            );
        }
        assert_eq!(
            tokens_of(&toml, "ld = 1979-05-27 # date"),
            vec![
                (TokenKind::Key, "ld".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Datetime, "1979-05-27".to_string()),
                (TokenKind::CommentLine, "# date".to_string()),
            ]
        );
    }

    #[test]
    fn toml_arrays_inline_tables_and_crlf() {
        let toml = lexer("toml");
        assert_eq!(
            tokens_of(
                &toml,
                "arr = [ 1, 2, { name = \"x\", nested = { a = true } } ]"
            ),
            vec![
                (TokenKind::Key, "arr".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Key, "name".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "\"x\"".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Key, "nested".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Key, "a".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Keyword, "true".to_string()),
                (TokenKind::Operator, "}".to_string()),
                (TokenKind::Operator, "}".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "cfg = { a.b = 1, \"c.d\" = 2, 'e' = 3 }"),
            vec![
                (TokenKind::Key, "cfg".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Key, "a".to_string()),
                (TokenKind::Operator, ".".to_string()),
                (TokenKind::Key, "b".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Key, "\"c.d\"".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Key, "'e'".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "3".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );

        let line1 = "points = [ { x = 1, y = 2 },\r";
        let (tokens, state) = toml.tokenize_line(line1, LexState::default());
        let kinds = token_texts(line1, &tokens);
        for expected in [
            (TokenKind::Key, "points".to_string()),
            (TokenKind::Key, "x".to_string()),
            (TokenKind::Key, "y".to_string()),
            (TokenKind::Number, "1".to_string()),
        ] {
            assert!(kinds.contains(&expected), "{kinds:?}");
        }
        assert!(
            !kinds.iter().any(|(_, text)| text.contains('\r')),
            "{kinds:?}"
        );
        assert_eq!(state.toml_brace_depth, 1);

        let line2 = "           { x = 7, y = 8 } ]\r";
        let (tokens, state) = toml.tokenize_line(line2, state);
        let kinds = token_texts(line2, &tokens);
        for expected in [
            (TokenKind::Key, "x".to_string()),
            (TokenKind::Key, "y".to_string()),
            (TokenKind::Number, "7".to_string()),
            (TokenKind::Number, "8".to_string()),
        ] {
            assert!(kinds.contains(&expected), "{kinds:?}");
        }
        assert!(!kinds.iter().any(|(_, text)| text.contains('\r')));
        assert_eq!(state, LexState::default());

        let (tokens, state) = toml.tokenize_line("key = \"value\"\r", LexState::default());
        assert_eq!(
            token_texts("key = \"value\"\r", &tokens),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "\"value\"".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());
        let (tokens, _) = toml.tokenize_line("[t]\r", LexState::default());
        assert_eq!(
            token_texts("[t]\r", &tokens),
            vec![(TokenKind::Table, "[t]".to_string())]
        );
        let (tokens, _) = toml.tokenize_line("# note\r", LexState::default());
        assert_eq!(
            token_texts("# note\r", &tokens),
            vec![(TokenKind::CommentLine, "# note".to_string())]
        );
    }

    #[test]
    fn toml_invalid_input_and_state_reset() {
        let toml = lexer("toml");
        assert_eq!(
            tokens_of(&toml, "~~~~ = true # invalid"),
            vec![
                (TokenKind::Error, "~~~~ = true".to_string()),
                (TokenKind::CommentLine, "# invalid".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "key = ~~~"),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Error, "~~~".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&toml, "[unclosed"),
            vec![(TokenKind::Table, "[unclosed".to_string())]
        );

        let mut state = LexState {
            in_string: Some('"'),
            in_triple: true,
            toml_brace_depth: 2,
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert_eq!(state.in_string, None);
        assert!(!state.in_triple);
        assert_eq!(state.toml_brace_depth, 0);
        assert_eq!(LexState::default().toml_brace_depth, 0);
    }

    #[test]
    fn toml_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let toml = table.lexer("toml").expect("toml styles");
        for (kind, style, color) in [
            (TokenKind::CommentLine, "COMMENT", 0x008000),
            (TokenKind::Identifier, "IDENTIFIER", 0x000000),
            (TokenKind::Keyword, "KEYWORD", 0x8000FF),
            (TokenKind::Number, "NUMBER", 0xFF0000),
            (TokenKind::Table, "TABLE", 0x804000),
            (TokenKind::Key, "KEY", 0x0000FF),
            (TokenKind::Error, "ERROR", 0xFFFF80),
            (TokenKind::Operator, "OPERATOR", 0x808000),
            (TokenKind::Char, "STRING SQ", 0x808080),
            (TokenKind::String, "STRING DQ", 0x808080),
            (TokenKind::TripleSingle, "TRIPLE STRING SQ", 0x808080),
            (TokenKind::TripleDouble, "TRIPLE STRING DQ", 0x808080),
            (TokenKind::EscapeChar, "ESCAPE CHAR", 0x8080FF),
            (TokenKind::Datetime, "DATETIME", 0xFF8040),
        ] {
            let resolved = toml
                .style_for_kind(kind)
                .expect("style for toml token kind");
            assert_eq!(resolved.name, style, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn toml_override_leaves_other_languages_alone() {
        assert_eq!(langs::explicit_kind("ini"), Some(LexerKind::Props));
        let ini = lexer("ini");
        let (tokens, _) = ini.tokenize_line("[section]", LexState::default());
        assert!(tokens.iter().all(|token| token.kind != TokenKind::Table));
        assert_eq!(tokens, vec![Token::new(0, 9, TokenKind::Section)]);
        let sh = lexer("bash");
        assert_eq!(
            tokens_of(&sh, "# note"),
            vec![(TokenKind::CommentLine, "# note".to_string())]
        );
    }

    #[test]
    fn makefile_comments_and_escapes() {
        let make = lexer("makefile");
        assert_eq!(
            tokens_of(&make, "# comment"),
            vec![(TokenKind::Comment, "# comment".to_string())]
        );
        assert_eq!(
            tokens_of(&make, "  # indented"),
            vec![(TokenKind::Comment, "# indented".to_string())]
        );
        assert_eq!(
            tokens_of(&make, "VAR = 1 # inline"),
            vec![
                (TokenKind::Identifier, "VAR".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Comment, "# inline".to_string()),
            ]
        );
        // Escaped `\#` is not a comment, matching LexMake's previous-char check.
        let escaped = tokens_of(&make, "HASH = \\#");
        assert!(
            escaped.iter().all(|(kind, _)| *kind != TokenKind::Comment),
            "{escaped:?}"
        );
        assert_eq!(
            escaped,
            vec![
                (TokenKind::Identifier, "HASH".to_string()),
                (TokenKind::Operator, "=".to_string()),
            ]
        );
        // `#` inside a variable reference is part of the identifier.
        assert_eq!(
            tokens_of(&make, "OUT = $(#SYM)"),
            vec![
                (TokenKind::Identifier, "OUT".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "$(#SYM)".to_string()),
            ]
        );
        // Recipe lines never start comments.
        assert!(tokens_of(&make, "\t# not comment").is_empty());
    }

    #[test]
    fn makefile_targets_and_dependencies() {
        let make = lexer("makefile");
        assert_eq!(
            tokens_of(&make, "all: build test"),
            vec![
                (TokenKind::Target, "all".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "  clean:"),
            vec![
                (TokenKind::Target, "clean".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, ".SUFFIXES:"),
            vec![
                (TokenKind::Target, ".SUFFIXES".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "target:: dep"),
            vec![
                (TokenKind::Target, "target".to_string()),
                (TokenKind::Operator, "::".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "$(TARGET): $(OBJ)"),
            vec![
                (TokenKind::Identifier, "$(TARGET)".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Identifier, "$(OBJ)".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "$(TARGET) extra: dep"),
            vec![
                (TokenKind::Identifier, "$(TARGET)".to_string()),
                (TokenKind::Target, "extra".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "extra $(TARGET): dep"),
            vec![
                (TokenKind::Target, "extra".to_string()),
                (TokenKind::Identifier, "$(TARGET)".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        // Inline recipe separator is an operator; recipe text stays default.
        let inline = tokens_of(&make, "target: dep ; echo hi");
        assert!(inline.contains(&(TokenKind::Target, "target".to_string())));
        assert!(inline.contains(&(TokenKind::Operator, ";".to_string())));
    }

    #[test]
    fn makefile_variable_assignments_and_references() {
        let make = lexer("makefile");
        for (line, lhs, op) in [
            ("CC = gcc", "CC", "="),
            ("CC := gcc", "CC", ":="),
            ("CFLAGS += -O2", "CFLAGS", "+="),
            ("PREFIX ?= /usr/local", "PREFIX", "?="),
            ("LD=link", "LD", "="),
            ("RULE ::= value", "RULE", "::="),
        ] {
            assert_eq!(
                tokens_of(&make, line),
                vec![
                    (TokenKind::Identifier, lhs.to_string()),
                    (TokenKind::Operator, op.to_string()),
                ],
                "{line}"
            );
        }
        assert_eq!(
            tokens_of(&make, "OUT = $(CC) ${CFLAGS}"),
            vec![
                (TokenKind::Identifier, "OUT".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "$(CC)".to_string()),
                (TokenKind::Identifier, "${CFLAGS}".to_string()),
            ]
        );
        // Nested references stay one IDENTIFIER token, as in LexMake.
        assert_eq!(
            tokens_of(&make, "X = $(info $(test))"),
            vec![
                (TokenKind::Identifier, "X".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "$(info $(test))".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "X = $(if $(A),(yes),(no))"),
            vec![
                (TokenKind::Identifier, "X".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "$(if $(A),(yes),(no))".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "X = $(shell (echo hi))"),
            vec![
                (TokenKind::Identifier, "X".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "$(shell (echo hi))".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "X = $(foo ${BAR})"),
            vec![
                (TokenKind::Identifier, "X".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "$(foo ${BAR})".to_string()),
            ]
        );
        // Unclosed references become IDEOL through end of line.
        assert_eq!(
            tokens_of(&make, "X = $("),
            vec![
                (TokenKind::Identifier, "X".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Ideol, "$(".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "X = ${FOO"),
            vec![
                (TokenKind::Identifier, "X".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Ideol, "${FOO".to_string()),
            ]
        );
    }

    #[test]
    fn makefile_recipe_lines_and_prefixes() {
        let make = lexer("makefile");
        // Tab-indented recipes highlight variable references only; `@`, `-`,
        // `+` prefixes and shell text stay default (LexMake bCommand).
        assert_eq!(
            tokens_of(&make, "\t$(CXX) -c $< -o $@"),
            vec![(TokenKind::Identifier, "$(CXX)".to_string())]
        );
        assert!(tokens_of(&make, "\t@echo hi").is_empty());
        assert!(tokens_of(&make, "\t-rm -f out").is_empty());
        assert!(tokens_of(&make, "\t+make all").is_empty());
        assert!(tokens_of(&make, "\tVAR = value").is_empty());
        assert_eq!(
            tokens_of(&make, "\t@echo $(VAR)"),
            vec![(TokenKind::Identifier, "$(VAR)".to_string())]
        );
        // An unclosed reference on a recipe line is IDEOL.
        assert_eq!(
            tokens_of(&make, "\t$(CC"),
            vec![(TokenKind::Ideol, "$(CC".to_string())]
        );
    }

    #[test]
    fn makefile_directives_and_operators() {
        let make = lexer("makefile");
        for line in [
            "include foo.mk",
            "-include gen.mk",
            "ifdef DEBUG",
            "ifndef DEBUG",
            "else",
            "endif",
            "unexport FOO",
            "vpath %.c src",
            "define FOO",
        ] {
            let tokens = tokens_of(&make, line);
            let word = line.split_whitespace().next().unwrap();
            assert!(
                tokens.contains(&(TokenKind::Preprocessor, word.to_string())),
                "{line}: {tokens:?}"
            );
        }
        assert_eq!(
            tokens_of(&make, "ifeq ($(A),x)"),
            vec![
                (TokenKind::Preprocessor, "ifeq".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Identifier, "$(A)".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
        let else_if = tokens_of(&make, "else ifeq ($(A),1)");
        assert!(else_if.contains(&(TokenKind::Preprocessor, "else".to_string())));
        assert!(else_if.contains(&(TokenKind::Preprocessor, "ifeq".to_string())));
        assert!(else_if.contains(&(TokenKind::Operator, ",".to_string())));
        assert!(else_if.contains(&(TokenKind::Operator, ")".to_string())));
        assert_eq!(
            tokens_of(&make, "override CFLAGS += -O2"),
            vec![
                (TokenKind::Preprocessor, "override".to_string()),
                (TokenKind::Identifier, "CFLAGS".to_string()),
                (TokenKind::Operator, "+=".to_string()),
            ]
        );
        // NMAKE `!` directives colour the whole line.
        assert_eq!(
            tokens_of(&make, "!IFDEF DEBUG"),
            vec![(TokenKind::Preprocessor, "!IFDEF DEBUG".to_string())]
        );
        // Directive names are contextual: assignment/target forms stay normal.
        assert_eq!(
            tokens_of(&make, "include = foo"),
            vec![
                (TokenKind::Identifier, "include".to_string()),
                (TokenKind::Operator, "=".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&make, "include: foo"),
            vec![
                (TokenKind::Target, "include".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        // Standalone `$` and other delimiters are operators.
        assert_eq!(
            tokens_of(&make, "X = $"),
            vec![
                (TokenKind::Identifier, "X".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "$".to_string()),
            ]
        );
    }

    #[test]
    fn makefile_define_block_spans_lines() {
        let make = lexer("makefile");
        let (tokens, state) = make.tokenize_line("define run", LexState::default());
        assert_eq!(tokens, vec![Token::new(0, 6, TokenKind::Preprocessor)]);
        assert!(state.in_make_define);

        let (tokens, state) = make.tokenize_line("\t$(CC) -o $@", state);
        assert_eq!(
            token_texts("\t$(CC) -o $@", &tokens),
            vec![(TokenKind::Identifier, "$(CC)".to_string())]
        );
        assert!(state.in_make_define);

        let (tokens, state) = make.tokenize_line("body # not a comment", state);
        assert!(tokens.is_empty());
        assert!(state.in_make_define);

        let (tokens, state) = make.tokenize_line("endef", state);
        assert_eq!(tokens, vec![Token::new(0, 5, TokenKind::Preprocessor)]);
        assert!(!state.in_make_define);

        let (tokens, _) = make.tokenize_line("all: dep", state);
        assert_eq!(
            token_texts("all: dep", &tokens),
            vec![
                (TokenKind::Target, "all".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );

        let (tokens, state) = make.tokenize_line("override define foo", LexState::default());
        assert_eq!(
            token_texts("override define foo", &tokens),
            vec![
                (TokenKind::Preprocessor, "override".to_string()),
                (TokenKind::Preprocessor, "define".to_string()),
            ]
        );
        assert!(state.in_make_define);
    }

    #[test]
    fn makefile_crlf_lines_trim_carriage_return() {
        let make = lexer("makefile");
        let (tokens, _) = make.tokenize_line("target: dep\r", LexState::default());
        assert_eq!(
            token_texts("target: dep\r", &tokens),
            vec![
                (TokenKind::Target, "target".to_string()),
                (TokenKind::Operator, ":".to_string()),
            ]
        );
        let (tokens, _) = make.tokenize_line("# comment\r", LexState::default());
        assert_eq!(
            token_texts("# comment\r", &tokens),
            vec![(TokenKind::Comment, "# comment".to_string())]
        );
        let (tokens, _) = make.tokenize_line("\t$(CC)\r", LexState::default());
        assert_eq!(
            token_texts("\t$(CC)\r", &tokens),
            vec![(TokenKind::Identifier, "$(CC)".to_string())]
        );
        let (_, state) = make.tokenize_line("define block\r", LexState::default());
        assert!(state.in_make_define);
        let (tokens, state) = make.tokenize_line("endef\r", state);
        assert_eq!(
            token_texts("endef\r", &tokens),
            vec![(TokenKind::Preprocessor, "endef".to_string())]
        );
        assert!(!state.in_make_define);
    }

    #[test]
    fn makefile_styles_resolve() {
        let styles = crate::style::StyleTable::embedded();
        let make = styles.lexer("makefile").expect("makefile style table");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::Preprocessor, "PREPROCESSOR", 0x000080),
            (TokenKind::Identifier, "IDENTIFIER", 0x0000FF),
            (TokenKind::Operator, "OPERATOR", 0x000000),
            (TokenKind::Target, "TARGET", 0xFF0000),
            (TokenKind::Ideol, "IDEOL", 0x000000),
        ] {
            let resolved = make
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn make_state_resets_for_embedded_markup() {
        let mut state = LexState {
            in_make_define: true,
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert!(!state.in_make_define);
    }

    #[test]
    fn makefile_lexer_does_not_regress_other_hash_languages() {
        // CMake uses its own lexer, not the Make tokenizer.
        let cmake = lexer("cmake");
        let cmake_tokens = tokens_of(&cmake, "foo: bar");
        assert!(
            cmake_tokens
                .iter()
                .all(|(kind, _)| !matches!(kind, TokenKind::Target | TokenKind::Ideol)),
            "{cmake_tokens:?}"
        );
        let cmake_comment = tokens_of(&cmake, "# cmake comment");
        assert!(
            cmake_comment
                .iter()
                .any(|(kind, _)| *kind == TokenKind::Comment),
            "{cmake_comment:?}"
        );

        // Shell comments still use the generic Hash path.
        let bash = lexer("bash");
        let bash_tokens = tokens_of(&bash, "echo hi # shell");
        assert!(
            bash_tokens
                .iter()
                .any(|(kind, text)| *kind == TokenKind::CommentLine && text == "# shell"),
            "{bash_tokens:?}"
        );

        // YAML and JSON dedicated lexers remain intact.
        let yaml = lexer("yaml");
        assert!(
            tokens_of(&yaml, "key: value # note")
                .iter()
                .any(|(kind, _)| *kind == TokenKind::Comment)
        );
        let json = lexer("json");
        assert!(
            tokens_of(&json, "{\"a\": 1}")
                .iter()
                .any(|(kind, _)| *kind == TokenKind::PropertyName)
        );
        // Perl and Ruby token kinds are untouched.
        assert!(
            tokens_of(&lexer("perl"), "$name = 1")
                .iter()
                .any(|(kind, _)| *kind == TokenKind::PerlScalar)
        );
        assert!(
            tokens_of(&lexer("ruby"), "@name = 1")
                .iter()
                .any(|(kind, _)| *kind == TokenKind::InstanceVar)
        );
    }

    #[test]
    fn props_key_assignment_and_value_lines() {
        let props = lexer("props");
        assert_eq!(
            tokens_of(&props, "key=value"),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Assignment, "=".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&props, "key: value"),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Assignment, ":".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&props, "  indented = value"),
            vec![
                (TokenKind::Key, "indented".to_string()),
                (TokenKind::Assignment, "=".to_string()),
            ]
        );
        // Only the first assignment character splits the line; later `=`/`:`
        // remain in the unhighlighted value.
        assert_eq!(
            tokens_of(&props, "url = https://example.com/?a=1"),
            vec![
                (TokenKind::Key, "url".to_string()),
                (TokenKind::Assignment, "=".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&props, "a:b=c"),
            vec![
                (TokenKind::Key, "a".to_string()),
                (TokenKind::Assignment, ":".to_string()),
            ]
        );
        // No assignment character: whole line stays default (no tokens).
        assert!(tokens_of(&props, "just a plain line").is_empty());
        assert!(tokens_of(&props, "").is_empty());
        assert!(tokens_of(&props, "   \t  ").is_empty());
        // An empty key (`=value`) only marks the assignment operator.
        assert_eq!(
            tokens_of(&props, "=value"),
            vec![(TokenKind::Assignment, "=".to_string())]
        );
    }

    #[test]
    fn batch_comments_labels_and_hide_symbol() {
        let batch = lexer("batch");
        assert_eq!(
            tokens_of(&batch, "REM comment"),
            vec![(TokenKind::Comment, "REM comment".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "  rem note"),
            vec![(TokenKind::Comment, "rem note".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, ":: comment"),
            vec![(TokenKind::Comment, ":: comment".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "  :: indented"),
            vec![(TokenKind::Comment, ":: indented".to_string())]
        );
        // `::` after an `echo` default-text remainder is not a comment.
        assert_eq!(
            tokens_of(&batch, "echo hi :: not comment"),
            vec![(TokenKind::Keyword, "echo".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, ":label"),
            vec![(TokenKind::Label, ":label".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, ":label rest of line"),
            vec![
                (TokenKind::Label, ":label".to_string()),
                (TokenKind::AfterLabel, " rest of line".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, ": label arg"),
            vec![
                (TokenKind::Label, ": label".to_string()),
                (TokenKind::AfterLabel, " arg".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, ":a:b"),
            vec![
                (TokenKind::Label, ":a".to_string()),
                (TokenKind::AfterLabel, ":b".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, ":label & echo ignored"),
            vec![
                (TokenKind::Label, ":label".to_string()),
                (TokenKind::AfterLabel, " & echo ignored".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "@echo off"),
            vec![
                (TokenKind::HideSymbol, "@".to_string()),
                (TokenKind::Keyword, "echo".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "  @ECHO OFF"),
            vec![
                (TokenKind::HideSymbol, "@".to_string()),
                (TokenKind::Keyword, "ECHO".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "C: foo"),
            vec![(TokenKind::Keyword, "C: foo".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "C:\\ foo"),
            vec![(TokenKind::Keyword, "C:\\ foo".to_string())]
        );
    }

    #[test]
    fn props_sections_comments_and_defval() {
        let props = lexer("props");
        let ini = lexer("ini");
        for lex in [&props, &ini] {
            assert_eq!(
                tokens_of(lex, "[section]"),
                vec![(TokenKind::Section, "[section]".to_string())]
            );
            assert_eq!(
                tokens_of(lex, "  [with trailing text]"),
                vec![(TokenKind::Section, "[with trailing text]".to_string())]
            );
            for marker in ['#', '!', ';'] {
                let line = format!("{marker} comment line");
                assert_eq!(
                    tokens_of(lex, &line),
                    vec![(TokenKind::Comment, line.clone())],
                    "{line:?}"
                );
                let indented = format!("  {marker} indented");
                assert_eq!(
                    tokens_of(lex, &indented),
                    vec![(TokenKind::Comment, indented.trim_start().to_string())],
                    "{indented:?}"
                );
            }
            // Comments are recognised only at the start of a line.
            assert_eq!(
                tokens_of(lex, "key = value ; not a comment"),
                vec![
                    (TokenKind::Key, "key".to_string()),
                    (TokenKind::Assignment, "=".to_string()),
                ]
            );
            // `@` is styled as DEFVAL while the rest stays default.
            assert_eq!(
                tokens_of(lex, "@deff=1"),
                vec![(TokenKind::DefVal, "@".to_string())]
            );
            assert_eq!(
                tokens_of(lex, "  @deff"),
                vec![(TokenKind::DefVal, "@".to_string())]
            );
        }
        // Both languages route through LexerKind::Props.
        assert_eq!(
            lexer_kind(Language::from_name("props")),
            Some(LexerKind::Props)
        );
        assert_eq!(
            lexer_kind(Language::from_name("ini")),
            Some(LexerKind::Props)
        );
    }

    #[test]
    fn batch_commands_and_keywords() {
        let batch = lexer("batch");
        assert_eq!(
            tokens_of(&batch, "DIR /B"),
            vec![(TokenKind::Keyword, "DIR".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "mytool.exe arg"),
            vec![(TokenKind::Command, "mytool.exe".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "my tool"),
            vec![(TokenKind::Command, "my".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "set X=1"),
            vec![
                (TokenKind::Keyword, "set".to_string()),
                (TokenKind::Operator, "=".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "call :sub"),
            vec![(TokenKind::Keyword, "call".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "if errorlevel 1 goto done"),
            vec![
                (TokenKind::Keyword, "if".to_string()),
                (TokenKind::Keyword, "errorlevel".to_string()),
                (TokenKind::Keyword, "goto".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "if \"%A%\"==\"x\" echo ok"),
            vec![
                (TokenKind::Keyword, "if".to_string()),
                (TokenKind::Variable, "%A%".to_string()),
                (TokenKind::Operator, "==".to_string()),
                (TokenKind::Keyword, "echo".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "cd. foo"),
            vec![(TokenKind::Keyword, "cd".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "dir|more"),
            vec![
                (TokenKind::Keyword, "dir".to_string()),
                (TokenKind::Operator, "|".to_string()),
                (TokenKind::Command, "more".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "echo hello"),
            vec![(TokenKind::Keyword, "echo".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "setlocal enabledelayedexpansion"),
            vec![(TokenKind::Keyword, "setlocal".to_string())]
        );
    }

    #[test]
    fn props_is_line_based_without_continuation_state() {
        let props = lexer("props");
        let (tokens, state) = props.tokenize_line("key = value\\", LexState::default());
        assert_eq!(
            token_texts("key = value\\", &tokens),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Assignment, "=".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());
        let (tokens, _) = props.tokenize_line("continued value", state);
        assert!(tokens.is_empty());

        // CRLF line endings are not part of tokens.
        let (tokens, _) = props.tokenize_line("key=value\r", LexState::default());
        assert_eq!(
            token_texts("key=value\r", &tokens),
            vec![
                (TokenKind::Key, "key".to_string()),
                (TokenKind::Assignment, "=".to_string()),
            ]
        );
        let (tokens, _) = props.tokenize_line("# comment\r", LexState::default());
        assert_eq!(
            token_texts("# comment\r", &tokens),
            vec![(TokenKind::Comment, "# comment".to_string())]
        );
    }

    #[test]
    fn batch_variables_and_operators() {
        let batch = lexer("batch");
        assert_eq!(
            tokens_of(&batch, "echo %VAR% %1 %*"),
            vec![
                (TokenKind::Keyword, "echo".to_string()),
                (TokenKind::Variable, "%VAR%".to_string()),
                (TokenKind::Variable, "%1".to_string()),
                (TokenKind::Variable, "%*".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "echo %~dp0 %%~nxF %%a"),
            vec![
                (TokenKind::Keyword, "echo".to_string()),
                (TokenKind::Variable, "%~dp0".to_string()),
                (TokenKind::Variable, "%%~nxF".to_string()),
                (TokenKind::Variable, "%%a".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "for %%i in (*.txt) do echo %%i"),
            vec![
                (TokenKind::Keyword, "for".to_string()),
                (TokenKind::Variable, "%%i".to_string()),
                (TokenKind::Keyword, "in".to_string()),
                (TokenKind::Operator, "*".to_string()),
                (TokenKind::Keyword, "do".to_string()),
                (TokenKind::Keyword, "echo".to_string()),
                (TokenKind::Variable, "%%i".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&batch, "setlocal enabledelayedexpansion & echo !var! %VAL%"),
            vec![
                (TokenKind::Keyword, "setlocal".to_string()),
                (TokenKind::Operator, "&".to_string()),
                (TokenKind::Keyword, "echo".to_string()),
                (TokenKind::Variable, "!var!".to_string()),
                (TokenKind::Variable, "%VAL%".to_string()),
            ]
        );
        // Escaped operators stay default and do not re-enable keyword
        // checking inside `echo`.
        assert_eq!(
            tokens_of(&batch, "echo foo ^& rem bar"),
            vec![(TokenKind::Keyword, "echo".to_string())]
        );
        assert_eq!(
            tokens_of(&batch, "echo foo & rem bar"),
            vec![
                (TokenKind::Keyword, "echo".to_string()),
                (TokenKind::Operator, "&".to_string()),
                (TokenKind::Comment, "rem bar".to_string()),
            ]
        );
        // Operators and quotes suppress operator/path tokenization.
        assert_eq!(
            tokens_of(&batch, "echo \"a > b\" & echo done"),
            vec![
                (TokenKind::Keyword, "echo".to_string()),
                (TokenKind::Operator, "&".to_string()),
                (TokenKind::Keyword, "echo".to_string()),
            ]
        );
    }

    #[test]
    fn props_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        for language in ["props", "ini"] {
            let styles = table.lexer(language).expect("props/ini style table");
            for (kind, name, color) in [
                (TokenKind::Comment, "COMMENT", 0x008000),
                (TokenKind::Section, "SECTION", 0x8000FF),
                (TokenKind::Assignment, "ASSIGNMENT", 0xFF0000),
                (TokenKind::DefVal, "DEFVAL", 0xFF0000),
                (TokenKind::Key, "KEY", 0x0000FF),
            ] {
                let resolved = styles
                    .first_of(kind.style_names())
                    .unwrap_or_else(|| panic!("{language}: style for {kind:?}"));
                assert_eq!(resolved.name, name, "{language}: {kind:?}");
                assert_eq!(resolved.fg_color, Some(color), "{language}: {kind:?}");
            }
        }
    }

    #[test]
    fn cmake_commands_parameters_and_control_words() {
        let cmake = lexer("cmake");
        assert_eq!(
            tokens_of(&cmake, "cmake_minimum_required(VERSION 3)"),
            vec![
                (TokenKind::Command, "cmake_minimum_required".to_string()),
                (TokenKind::UserDefined, "VERSION".to_string()),
                (TokenKind::Number, "3".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&cmake, "SET(OUTPUT 42)"),
            vec![
                (TokenKind::Command, "SET".to_string()),
                (TokenKind::UserDefined, "OUTPUT".to_string()),
                (TokenKind::Number, "42".to_string()),
            ]
        );
        for (line, word, kind) in [
            ("if(FOO)", "if", TokenKind::IfDef),
            ("elseif(BAR)", "elseif", TokenKind::IfDef),
            ("else()", "else", TokenKind::IfDef),
            ("endif()", "endif", TokenKind::IfDef),
            ("while(X)", "while", TokenKind::WhileDef),
            ("endwhile()", "endwhile", TokenKind::WhileDef),
            ("foreach(x IN L)", "foreach", TokenKind::ForeachDef),
            ("endforeach()", "endforeach", TokenKind::ForeachDef),
            ("macro(foo)", "macro", TokenKind::MacroDef),
            ("endmacro()", "endmacro", TokenKind::MacroDef),
        ] {
            let tokens = tokens_of(&cmake, line);
            assert!(
                tokens.contains(&(kind, word.to_string())),
                "{line}: {tokens:?}"
            );
        }
        // `function` is an instre1 command, not one of LexCmake's control
        // words.
        assert!(
            tokens_of(&cmake, "function(foo)")
                .contains(&(TokenKind::Command, "function".to_string()))
        );
        // Parameter words come from instre2 (empty in the stock model).
        let mut custom = lexer("cmake");
        custom.keywords2.insert("ARGS".to_string());
        assert_eq!(
            tokens_of(&custom, "ARGS"),
            vec![(TokenKind::Parameter, "ARGS".to_string())]
        );
        // `${...}`, `$ENV{...}` and generator expressions are variables.
        for (line, variable) in [
            ("set(X ${PROJECT_NAME})", "${PROJECT_NAME}"),
            ("set(X $ENV{HOME})", "$ENV{HOME}"),
            ("set(X $<TARGET_FILE:app>)", "$<TARGET_FILE:app>"),
        ] {
            let tokens = tokens_of(&cmake, line);
            assert!(
                tokens.contains(&(TokenKind::Variable, variable.to_string())),
                "{line}: {tokens:?}"
            );
        }
        // Unclosed variables and empty `${}` stay unclassified (the inner
        // words are not classified separately).
        for line in [
            "set(X ${STATUS)",
            "set(X $<TARGET",
            "set(X ${})",
            "set(X $ENV{})",
        ] {
            assert_eq!(
                tokens_of(&cmake, line),
                vec![(TokenKind::Command, "set".to_string())],
                "{line}"
            );
        }
    }

    #[test]
    fn batch_continuation_state_spans_lines() {
        let batch = lexer("batch");
        let (_, state) = batch.tokenize_line("echo one ^", LexState::default());
        assert!(state.batch_continued_line);
        let (tokens, state) = batch.tokenize_line("two rem still text", state);
        assert!(tokens.is_empty(), "{tokens:?}");
        assert!(!state.batch_continued_line);
        let (tokens, _) = batch.tokenize_line("echo hi", state);
        assert_eq!(
            token_texts("echo hi", &tokens),
            vec![(TokenKind::Keyword, "echo".to_string())]
        );

        // An escaped caret and a caret inside an open quote are not
        // continuations.
        let (_, state) = batch.tokenize_line("echo one ^^", LexState::default());
        assert!(!state.batch_continued_line);
        let (_, state) = batch.tokenize_line("echo \"x^", LexState::default());
        assert!(!state.batch_continued_line);

        // CRLF line endings are ignored when tokenizing.
        let (tokens, _) = batch.tokenize_line("echo %VAR%\r", LexState::default());
        assert_eq!(
            token_texts("echo %VAR%\r", &tokens),
            vec![
                (TokenKind::Keyword, "echo".to_string()),
                (TokenKind::Variable, "%VAR%".to_string()),
            ]
        );
    }

    #[test]
    fn batch_styles_resolve() {
        let styles = crate::style::StyleTable::embedded();
        let batch = styles.lexer("batch").expect("batch style table");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::Keyword, "KEYWORDS", 0x0000FF),
            (TokenKind::Label, "LABEL", 0xFF0000),
            (TokenKind::HideSymbol, "HIDE SYMBOL", 0xFF00FF),
            (TokenKind::Command, "COMMAND", 0x0080FF),
            (TokenKind::Variable, "VARIABLE", 0xFF8000),
            (TokenKind::Operator, "OPERATOR", 0xFF0000),
            (TokenKind::AfterLabel, "AFTER LABEL", 0x008000),
        ] {
            let resolved = batch
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn cmake_comments_and_bracket_comments() {
        let cmake = lexer("cmake");
        assert_eq!(
            tokens_of(&cmake, "set(X) # note"),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::Comment, "# note".to_string()),
            ]
        );

        // A trailing backslash continues a `#` comment onto the next line;
        // like LexCmake, the backslash itself stays DEFAULT.
        let (tokens, state) = cmake.tokenize_line("# continued \\", LexState::default());
        assert_eq!(
            token_texts("# continued \\", &tokens),
            vec![(TokenKind::Comment, "# continued ".to_string())]
        );
        assert!(state.cmake_comment_continue);
        let (tokens, state) = cmake.tokenize_line("still comment \\", state);
        assert_eq!(
            token_texts("still comment \\", &tokens),
            vec![(TokenKind::Comment, "still comment ".to_string())]
        );
        assert!(state.cmake_comment_continue);
        let (tokens, state) = cmake.tokenize_line("still comment", state);
        assert_eq!(
            token_texts("still comment", &tokens),
            vec![(TokenKind::Comment, "still comment".to_string())]
        );
        assert!(!state.cmake_comment_continue);

        // Bracket comments span lines until the matching `]...]`.
        let (tokens, state) = cmake.tokenize_line("set(X) #[[ multi", LexState::default());
        assert_eq!(
            token_texts("set(X) #[[ multi", &tokens),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::Comment, "#[[ multi".to_string()),
            ]
        );
        assert_eq!(state.cmake_bracket_comment, Some(0));
        let (tokens, state) = cmake.tokenize_line("still comment]] set(Y)", state);
        assert_eq!(
            token_texts("still comment]] set(Y)", &tokens),
            vec![
                (TokenKind::Comment, "still comment]]".to_string()),
                (TokenKind::Command, "set".to_string()),
            ]
        );
        assert_eq!(state.cmake_bracket_comment, None);
        assert_eq!(
            tokens_of(&cmake, "#[=[ note ]=]"),
            vec![(TokenKind::Comment, "#[=[ note ]=]".to_string())]
        );
    }

    #[test]
    fn cmake_strings_and_interpolation() {
        let cmake = lexer("cmake");
        assert_eq!(
            tokens_of(&cmake, r#"set(X "hello")"#),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::StringD, "\"hello\"".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&cmake, "set(X 'hello')"),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::StringR, "'hello'".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&cmake, "set(X `hello`)"),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::StringL, "`hello`".to_string()),
            ]
        );
        // A backslash escapes the closing quote.
        assert_eq!(
            tokens_of(&cmake, r#"set(X "a\"b")"#),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::StringD, r#""a\"b""#.to_string()),
            ]
        );
        // Variables inside a string are split out as STRING VARIABLE.
        assert_eq!(
            tokens_of(&cmake, r#"set(X "hi ${NAME} $ENV{HOME} $<UPPER_CASE:x>")"#),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::StringD, "\"hi ".to_string()),
                (TokenKind::StringVariable, "${NAME}".to_string()),
                (TokenKind::StringD, " ".to_string()),
                (TokenKind::StringVariable, "$ENV{HOME}".to_string()),
                (TokenKind::StringD, " ".to_string()),
                (TokenKind::StringVariable, "$<UPPER_CASE:x>".to_string()),
                (TokenKind::StringD, "\"".to_string()),
            ]
        );

        // A trailing backslash continues a quoted string onto the next line.
        let line1 = "set(X \"line1\\";
        let (tokens, state) = cmake.tokenize_line(line1, LexState::default());
        assert_eq!(
            token_texts(line1, &tokens),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::StringD, "\"line1\\".to_string()),
            ]
        );
        assert_eq!(state.in_string, Some('"'));
        let line2 = "line2\")";
        let (tokens, state) = cmake.tokenize_line(line2, state);
        assert_eq!(
            token_texts(line2, &tokens),
            vec![(TokenKind::StringD, "line2\"".to_string())]
        );
        assert_eq!(state.in_string, None);

        // An unclosed string without a continuation resets at end of line.
        let line = "set(X \"unterminated";
        let (tokens, state) = cmake.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Command, "set".to_string()),
                (TokenKind::StringD, "\"unterminated".to_string()),
            ]
        );
        assert_eq!(state.in_string, None);
    }

    #[test]
    fn cmake_styles_resolve() {
        let styles = crate::style::StyleTable::embedded();
        let cmake = styles.lexer("cmake").expect("cmake style table");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::StringD, "STRING D", 0x808080),
            (TokenKind::StringL, "STRING L", 0x808080),
            (TokenKind::StringR, "STRING R", 0x808080),
            (TokenKind::Command, "COMMAND", 0x0000FF),
            (TokenKind::Parameter, "PARAMETER", 0x8000FF),
            (TokenKind::Variable, "VARIABLE", 0xFF8040),
            (TokenKind::UserDefined, "USER DEFINED", 0x000080),
            (TokenKind::WhileDef, "WHILEDEF", 0x0080FF),
            (TokenKind::ForeachDef, "FOREACHDEF", 0x008080),
            (TokenKind::IfDef, "IFDEF", 0x8000FF),
            (TokenKind::MacroDef, "MACRODEF", 0xFF0000),
            (TokenKind::StringVariable, "STRING VARIABLE", 0x808080),
            (TokenKind::Number, "NUMBER", 0x804040),
        ] {
            let resolved = cmake
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn batch_state_resets_for_embedded_markup() {
        let mut state = LexState {
            batch_continued_line: true,
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert!(!state.batch_continued_line);
    }

    #[test]
    fn cmake_state_resets_for_embedded_markup() {
        let mut state = LexState {
            in_string: Some('"'),
            cmake_bracket_comment: Some(1),
            cmake_comment_continue: true,
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert_eq!(state.in_string, None);
        assert_eq!(state.cmake_bracket_comment, None);
        assert!(!state.cmake_comment_continue);
    }

    #[test]
    fn powershell_comments_and_doc_keywords() {
        let ps = lexer("powershell");
        assert_eq!(
            tokens_of(&ps, "# note"),
            vec![(TokenKind::Comment, "# note".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "  # indented"),
            vec![(TokenKind::Comment, "# indented".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "x = 1 # tail"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Comment, "# tail".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&ps, "<# stream #>"),
            vec![(TokenKind::CommentStream, "<# stream #>".to_string())]
        );
        // `<#>` closes on the opener's `#`, matching LexPowerShell.
        assert_eq!(
            tokens_of(&ps, "<#>"),
            vec![(TokenKind::CommentStream, "<#>".to_string())]
        );
        // Doc keywords are only recognised at the start of a continued line.
        assert_eq!(
            tokens_of(&ps, "<# .SYNOPSIS #>"),
            vec![(TokenKind::CommentStream, "<# .SYNOPSIS #>".to_string())]
        );

        let (tokens, state) = ps.tokenize_line("<#", LexState::default());
        assert_eq!(
            token_texts("<#", &tokens),
            vec![(TokenKind::CommentStream, "<#".to_string())]
        );
        assert!(state.in_block_comment);

        let (tokens, state) = ps.tokenize_line("  .SYNOPSIS", state);
        assert_eq!(
            token_texts("  .SYNOPSIS", &tokens),
            vec![
                (TokenKind::CommentStream, "  ".to_string()),
                (TokenKind::CommentDocKeyword, ".SYNOPSIS".to_string()),
            ]
        );
        assert!(state.in_block_comment);

        let (tokens, state) = ps.tokenize_line(".NOPE", state);
        assert_eq!(
            token_texts(".NOPE", &tokens),
            vec![(TokenKind::CommentStream, ".NOPE".to_string())]
        );
        assert!(state.in_block_comment);

        let (tokens, state) = ps.tokenize_line("#> Get-Item", state);
        assert_eq!(
            token_texts("#> Get-Item", &tokens),
            vec![
                (TokenKind::CommentStream, "#>".to_string()),
                (TokenKind::Keyword2, "Get-Item".to_string()),
            ]
        );
        assert!(!state.in_block_comment);

        // A known doc keyword followed by the closing delimiter.
        let (_, state) = ps.tokenize_line("<#", LexState::default());
        let (tokens, state) = ps.tokenize_line(".LINK #>", state);
        assert_eq!(
            token_texts(".LINK #>", &tokens),
            vec![
                (TokenKind::CommentDocKeyword, ".LINK".to_string()),
                (TokenKind::CommentStream, " #>".to_string()),
            ]
        );
        assert!(!state.in_block_comment);

        // CRLF input ignores the trailing carriage return.
        let (tokens, _) = ps.tokenize_line("# note\r", LexState::default());
        assert_eq!(
            token_texts("# note\r", &tokens),
            vec![(TokenKind::Comment, "# note".to_string())]
        );
    }

    #[test]
    fn powershell_strings_escapes_and_here_strings() {
        let ps = lexer("powershell");
        assert_eq!(
            tokens_of(&ps, "'single'"),
            vec![(TokenKind::Char, "'single'".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "\"double\""),
            vec![(TokenKind::String, "\"double\"".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, r#""a `"b`" c # not comment""#),
            vec![(
                TokenKind::String,
                r#""a `"b`" c # not comment""#.to_string()
            )]
        );
        // Backtick escape in the default state skips the next character.
        assert_eq!(
            tokens_of(&ps, "`# not comment"),
            vec![
                (TokenKind::Identifier, "not".to_string()),
                (TokenKind::Identifier, "comment".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&ps, "`\"not string"),
            vec![
                (TokenKind::Identifier, "not".to_string()),
                (TokenKind::Identifier, "string".to_string()),
            ]
        );

        // Both quote styles carry across lines in LexPowerShell.
        let (tokens, state) = ps.tokenize_line("\"first", LexState::default());
        assert_eq!(
            token_texts("\"first", &tokens),
            vec![(TokenKind::String, "\"first".to_string())]
        );
        assert_eq!(state.in_string, Some('"'));
        let (tokens, state) = ps.tokenize_line("second\" after", state);
        assert_eq!(
            token_texts("second\" after", &tokens),
            vec![
                (TokenKind::String, "second\"".to_string()),
                (TokenKind::Identifier, "after".to_string()),
            ]
        );
        assert_eq!(state.in_string, None);

        let (tokens, state) = ps.tokenize_line("'first", LexState::default());
        assert_eq!(
            token_texts("'first", &tokens),
            vec![(TokenKind::Char, "'first".to_string())]
        );
        assert_eq!(state.in_string, Some('\''));
        let (tokens, state) = ps.tokenize_line("second' after", state);
        assert_eq!(
            token_texts("second' after", &tokens),
            vec![
                (TokenKind::Char, "second'".to_string()),
                (TokenKind::Identifier, "after".to_string()),
            ]
        );
        assert_eq!(state.in_string, None);

        // Double-quoted here-string spans lines and closes only at column 0.
        let opener = "$x = @\"";
        let (tokens, state) = ps.tokenize_line(opener, LexState::default());
        assert_eq!(
            token_texts(opener, &tokens),
            vec![
                (TokenKind::Variable, "$x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::HereString, "@\"".to_string()),
            ]
        );
        assert_eq!(state.powershell_here_quote, Some('"'));
        let body = "Get-Item # not code";
        let (tokens, state) = ps.tokenize_line(body, state);
        assert_eq!(
            token_texts(body, &tokens),
            vec![(TokenKind::HereString, body.to_string())]
        );
        assert_eq!(state.powershell_here_quote, Some('"'));
        let (tokens, state) = ps.tokenize_line("  \"@", state);
        assert_eq!(
            token_texts("  \"@", &tokens),
            vec![(TokenKind::HereString, "  \"@".to_string())]
        );
        assert_eq!(state.powershell_here_quote, Some('"'));
        let closer = "\"@ | Out-File";
        let (tokens, state) = ps.tokenize_line(closer, state);
        assert_eq!(
            token_texts(closer, &tokens),
            vec![
                (TokenKind::HereString, "\"@".to_string()),
                (TokenKind::Operator, "|".to_string()),
                (TokenKind::Keyword2, "Out-File".to_string()),
            ]
        );
        assert_eq!(state.powershell_here_quote, None);

        // Single-quoted here-string keeps `$var` literal.
        let opener = "$t = @'";
        let (tokens, state) = ps.tokenize_line(opener, LexState::default());
        assert_eq!(
            token_texts(opener, &tokens),
            vec![
                (TokenKind::Variable, "$t".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::HereCharacter, "@'".to_string()),
            ]
        );
        assert_eq!(state.powershell_here_quote, Some('\''));
        let body = "literal $x 'quoted'";
        let (tokens, state) = ps.tokenize_line(body, state);
        assert_eq!(
            token_texts(body, &tokens),
            vec![(TokenKind::HereCharacter, body.to_string())]
        );
        let (tokens, state) = ps.tokenize_line("'@", state);
        assert_eq!(
            token_texts("'@", &tokens),
            vec![(TokenKind::HereCharacter, "'@".to_string())]
        );
        assert_eq!(state.powershell_here_quote, None);
    }

    #[test]
    fn powershell_variables_keywords_and_numbers() {
        let ps = lexer("powershell");
        assert_eq!(
            tokens_of(&ps, "$name = 1"),
            vec![
                (TokenKind::Variable, "$name".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&ps, "$env:PATH"),
            vec![(TokenKind::Variable, "$env:PATH".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "$global:count += 2"),
            vec![
                (TokenKind::Variable, "$global:count".to_string()),
                (TokenKind::Operator, "+=".to_string()),
                (TokenKind::Number, "2".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&ps, "Get-Item"),
            vec![(TokenKind::Keyword2, "Get-Item".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "GET-ITEM"),
            vec![(TokenKind::Keyword2, "GET-ITEM".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "gci"),
            vec![(TokenKind::Type, "gci".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "ADD-MPPREFERENCE"),
            vec![(TokenKind::Function, "ADD-MPPREFERENCE".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "foreach"),
            vec![(TokenKind::Keyword, "foreach".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "function Get-Thing { return 1 }"),
            vec![
                (TokenKind::Keyword, "function".to_string()),
                (TokenKind::Identifier, "Get-Thing".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Keyword, "return".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&ps, "if ($x -eq 1) { $y += 2 }"),
            vec![
                (TokenKind::Keyword, "if".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Variable, "$x".to_string()),
                (TokenKind::Operator, "-".to_string()),
                (TokenKind::Identifier, "eq".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ")".to_string()),
                (TokenKind::Operator, "{".to_string()),
                (TokenKind::Variable, "$y".to_string()),
                (TokenKind::Operator, "+=".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, "}".to_string()),
            ]
        );

        for line in ["42", "0xFF", "3.14", ".5", "1e+5", "10L", "1abc"] {
            assert_eq!(
                tokens_of(&ps, line),
                vec![(TokenKind::Number, line.to_string())],
                "{line}"
            );
        }
        // A numeric prefix followed by non-numeric word chars becomes an
        // identifier, as in LexPowerShell's NUMBER -> IDENTIFIER fallback.
        assert_eq!(
            tokens_of(&ps, "1xyz"),
            vec![(TokenKind::Identifier, "1xyz".to_string())]
        );
        assert_eq!(
            tokens_of(&ps, "1..2"),
            vec![
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "..".to_string()),
                (TokenKind::Number, "2".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&ps, "foo.5"),
            vec![
                (TokenKind::Identifier, "foo".to_string()),
                (TokenKind::Number, ".5".to_string()),
            ]
        );
    }

    #[test]
    fn powershell_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let ps = table.lexer("powershell").expect("powershell styles");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::CommentStream, "COMMENT STREAM", 0x008080),
            (
                TokenKind::CommentDocKeyword,
                "COMMENT DOC KEYWORD",
                0x008080,
            ),
            (TokenKind::String, "STRING", 0x808080),
            (TokenKind::Char, "CHARACTER", 0x808080),
            (TokenKind::HereString, "HERE STRING", 0x808080),
            (TokenKind::HereCharacter, "HERE CHARACTER", 0x808080),
            (TokenKind::Variable, "VARIABLE", 0x000000),
            (TokenKind::Number, "NUMBER", 0xFF8000),
            (TokenKind::Operator, "OPERATOR", 0x000080),
            (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
            (TokenKind::Keyword2, "CMDLET", 0x8000FF),
            (TokenKind::Type, "ALIAS", 0x0080FF),
            (TokenKind::Function, "FUNCTION", 0xC40062),
            (TokenKind::Type3, "USER KEYWORDS", 0x800000),
            (TokenKind::Identifier, "IDENTIFIER", 0x000000),
        ] {
            let resolved = ps
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn powershell_state_resets_for_embedded_markup() {
        let mut state = LexState {
            in_block_comment: true,
            in_string: Some('"'),
            powershell_here_quote: Some('"'),
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert!(!state.in_block_comment);
        assert_eq!(state.in_string, None);
        assert_eq!(state.powershell_here_quote, None);
    }

    #[test]
    fn diff_headers_positions_and_lines() {
        let diff = lexer("diff");
        let full_line = |line: &str, kind: TokenKind| {
            vec![(kind, line.trim_end_matches(['\r', '\n']).to_string())]
        };
        // Commands: `diff ` (including `diff --git` / `diff --cc`) and
        // Subversion's `Index: ` (with the required trailing space).
        for line in ["diff --git a/x b/x", "diff --cc x", "Index: a/file"] {
            assert_eq!(
                tokens_of(&diff, line),
                full_line(line, TokenKind::Command),
                "{line}"
            );
        }
        assert_eq!(
            tokens_of(&diff, "Index:a/file"),
            full_line("Index:a/file", TokenKind::Comment)
        );

        // File headers.
        for line in [
            "--- a/file",
            "+++ b/file",
            "--- /dev/null",
            "+++ /dev/null",
            "--- foo/bar 1,4 ----",
            "--- 0,0 ----",
            "*** a/file",
            "====",
            "? line",
        ] {
            assert_eq!(
                tokens_of(&diff, line),
                full_line(line, TokenKind::Header),
                "{line}"
            );
        }

        // Hunk positions (unified, context diff, and bare markers).
        for line in [
            "@@ -1,3 +1,3 @@",
            "@ custom",
            "1,3c1,3",
            "---",
            "--- 1,4 ----",
            "+++ 1,4 ----",
            "*** 1,4 ****",
            "****",
        ] {
            assert_eq!(
                tokens_of(&diff, line),
                full_line(line, TokenKind::Position),
                "{line}"
            );
        }

        // Added, deleted, changed, and patch-prefix fallbacks.
        for line in ["+added", ">added", "++ patch add", "+- patch delete"] {
            assert_eq!(
                tokens_of(&diff, line),
                full_line(line, TokenKind::Added),
                "{line}"
            );
        }
        for line in ["-deleted", "<deleted", "-- removed add", "-+ removed add"] {
            assert_eq!(
                tokens_of(&diff, line),
                full_line(line, TokenKind::Deleted),
                "{line}"
            );
        }
        // Upstream CHANGED has no WordsStyle in the bundled diff table, so it
        // maps to COMMAND.
        assert_eq!(
            tokens_of(&diff, "!changed"),
            full_line("!changed", TokenKind::Command)
        );

        // Free-form leading comments and `===` (not `====`).
        for line in ["Only in a: b", "Binary files a and b differ", "==="] {
            assert_eq!(
                tokens_of(&diff, line),
                full_line(line, TokenKind::Comment),
                "{line}"
            );
        }
        // `---x` has a fourth character `x`, so upstream treats it as a
        // deleted line (`SCE_DIFF_DELETED`).
        assert_eq!(
            tokens_of(&diff, "---x"),
            full_line("---x", TokenKind::Deleted)
        );

        // Context lines and blank lines stay default (no tokens).
        for line in [" context", "   ", "", "\r\n"] {
            assert!(tokens_of(&diff, line).is_empty(), "{line:?}");
        }
        // Trailing CR/LF is not part of the token range.
        assert_eq!(
            token_texts(
                "diff --git a/x b/x\r\n",
                &diff
                    .tokenize_line("diff --git a/x b/x\r\n", LexState::default())
                    .0
            ),
            vec![(TokenKind::Command, "diff --git a/x b/x".to_string())]
        );
        // No state is carried between lines (multiple-file diff).
        let mut state = LexState::default();
        let mut kinds = Vec::new();
        for line in [
            "diff --git a/a b/a",
            "--- a/a",
            "+++ b/a",
            "@@ -1 +1 @@",
            "-old",
            "+new",
            " context",
            "diff --git a/b b/b",
            "Binary files a/b and b/b differ",
        ] {
            let (tokens, next) = diff.tokenize_line(line, state);
            state = next;
            kinds.push(tokens.first().map(|token| token.kind));
        }
        assert_eq!(
            kinds,
            vec![
                Some(TokenKind::Command),
                Some(TokenKind::Header),
                Some(TokenKind::Header),
                Some(TokenKind::Position),
                Some(TokenKind::Deleted),
                Some(TokenKind::Added),
                None,
                Some(TokenKind::Command),
                Some(TokenKind::Comment),
            ]
        );
    }

    #[test]
    fn diff_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let diff = table.lexer("diff").expect("diff styles");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::Command, "COMMAND", 0x0000FF),
            (TokenKind::Header, "HEADER", 0x8000FF),
            (TokenKind::Position, "POSITION", 0xFF8000),
            (TokenKind::Deleted, "DELETED", 0x808040),
            (TokenKind::Added, "ADDED", 0x0080FF),
        ] {
            let resolved = diff
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
        assert_eq!(
            lexer("diff")
                .tokenize_line("+x", LexState::default())
                .0
                .len(),
            1
        );
    }

    #[test]
    fn vb_comments_rem_strings_and_dates() {
        let vb = lexer("vb");
        assert_eq!(
            tokens_of(&vb, "x = 1 ' note"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Comment, "' note".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vb, "' comment"),
            vec![(TokenKind::Comment, "' comment".to_string())]
        );
        assert_eq!(
            tokens_of(&vb, "REM comment"),
            vec![(TokenKind::Comment, "REM comment".to_string())]
        );
        assert_eq!(
            tokens_of(&vb, "  rem note"),
            vec![(TokenKind::Comment, "rem note".to_string())]
        );
        assert_eq!(
            tokens_of(&vb, "x = 1 : Rem tail"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Comment, "Rem tail".to_string()),
            ]
        );
        // `Rem` only matches as a whole identifier, not inside a word.
        assert_eq!(
            tokens_of(&vb, "remove"),
            vec![(TokenKind::Identifier, "remove".to_string())]
        );
        // Doubled quotes are escapes and a trailing `c` stays in the string.
        assert_eq!(
            tokens_of(&vb, r#"s = "a""b""#),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, r#""a""b""#.to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vb, r#"x = "hi"c"#),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, r#""hi"c"#.to_string()),
            ]
        );
        // An unterminated string becomes STRING EOL and does not carry over.
        let line = r#"x = "oops"#;
        let (tokens, state) = vb.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::StringEol, "\"oops".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        // Date literals and file numbers.
        assert_eq!(
            tokens_of(&vb, "d = #1/1/2020#"),
            vec![
                (TokenKind::Identifier, "d".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Date, "#1/1/2020#".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vb, "d = #January 1, 1993#"),
            vec![
                (TokenKind::Identifier, "d".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Date, "#January 1, 1993#".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vb, "d = #1234#"),
            vec![
                (TokenKind::Identifier, "d".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Date, "#1234#".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vb, "d = #1/1/2020"),
            vec![
                (TokenKind::Identifier, "d".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::StringEol, "#1/1/2020".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vb, "Put #1, x"),
            vec![
                (TokenKind::Identifier, "Put".to_string()),
                (TokenKind::Number, "#1".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Identifier, "x".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vb, "Close #1"),
            vec![
                (TokenKind::Identifier, "Close".to_string()),
                (TokenKind::Number, "#1".to_string()),
            ]
        );
    }

    #[test]
    fn vb_keywords_numbers_operators_and_preprocessor() {
        let vb = lexer("vb");
        assert_eq!(
            tokens_of(&vb, "Dim x As Integer"),
            vec![
                (TokenKind::Keyword, "Dim".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Keyword, "As".to_string()),
                (TokenKind::Keyword, "Integer".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vb, "dIM x aS iNTEGER"),
            vec![
                (TokenKind::Keyword, "dIM".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Keyword, "aS".to_string()),
                (TokenKind::Keyword, "iNTEGER".to_string()),
            ]
        );
        // `.` is a word character, so member access is a single identifier.
        assert_eq!(
            tokens_of(&vb, "Console.WriteLine"),
            vec![(TokenKind::Identifier, "Console.WriteLine".to_string())]
        );
        // Type-declaration suffixes stay in the identifier and are excluded
        // from the keyword lookup.
        assert_eq!(
            tokens_of(&vb, "Dim x% As String$"),
            vec![
                (TokenKind::Keyword, "Dim".to_string()),
                (TokenKind::Identifier, "x%".to_string()),
                (TokenKind::Keyword, "As".to_string()),
                (TokenKind::Keyword, "String$".to_string()),
            ]
        );
        // Bracketed identifiers are one token.
        assert_eq!(
            tokens_of(&vb, "Dim [My] As Long"),
            vec![
                (TokenKind::Keyword, "Dim".to_string()),
                (TokenKind::Identifier, "[My]".to_string()),
                (TokenKind::Keyword, "As".to_string()),
                (TokenKind::Keyword, "Long".to_string()),
            ]
        );
        for number in [
            "42", "3.14", ".5", "&HFF", "&o17", "&B1010", "1e+5", "1_000",
        ] {
            assert_eq!(
                tokens_of(&vb, number),
                vec![(TokenKind::Number, number.to_string())],
                "{number}"
            );
        }
        assert_eq!(
            tokens_of(&vb, "a = b \\ 2 + 1"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "\\".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        // A leading `#` (after optional whitespace) styles the whole line as
        // preprocessor; after code it is a file number/date.
        assert_eq!(
            tokens_of(&vb, "#If DEBUG Then"),
            vec![(TokenKind::Preprocessor, "#If DEBUG Then".to_string())]
        );
        assert_eq!(
            tokens_of(&vb, "  #Const X = 1"),
            vec![(TokenKind::Preprocessor, "#Const X = 1".to_string())]
        );
        assert_eq!(
            tokens_of(&vb, "x #1"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Number, "#1".to_string()),
            ]
        );
        // Trailing CR/LF is not part of the token range.
        assert_eq!(
            token_texts(
                "x = 1\r\n",
                &vb.tokenize_line("x = 1\r\n", LexState::default()).0
            ),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
    }

    #[test]
    fn vb_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let vb = table.lexer("vb").expect("vb styles");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::Number, "NUMBER", 0xFF0000),
            (TokenKind::Keyword, "WORD", 0x0000FF),
            (TokenKind::String, "STRING", 0x808080),
            (TokenKind::Preprocessor, "PREPROCESSOR", 0xFF0000),
            (TokenKind::Operator, "OPERATOR", 0x000000),
            (TokenKind::Date, "DATE", 0x00FF00),
            (TokenKind::Identifier, "DEFAULT", 0x000000),
        ] {
            let resolved = vb
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
        // The bundled vb table has no STRING EOL WordsStyle.
        assert!(vb.style_for_kind(TokenKind::StringEol).is_none());
        assert_eq!(lexer_kind(Language::from_name("vb")), Some(LexerKind::Vb));

        // The shared DEFAULT fallback for Identifier must not change tables
        // that define an explicit IDENTIFIER style.
        let table = crate::style::StyleTable::embedded();
        for name in ["css", "yaml", "toml", "makefile", "powershell"] {
            let lexer = table.lexer(name).unwrap_or_else(|| panic!("{name} styles"));
            assert_eq!(
                lexer
                    .style_for_kind(TokenKind::Identifier)
                    .map(|style| style.name.as_str()),
                Some("IDENTIFIER"),
                "{name}"
            );
        }
    }

    #[test]
    fn latex_comments_commands_and_tags() {
        let latex = lexer("latex");
        assert_eq!(
            lexer_kind(Language::from_name("latex")),
            Some(LexerKind::Latex)
        );
        assert_eq!(
            tokens_of(&latex, "% comment"),
            vec![(TokenKind::Comment, "% comment".to_string())]
        );
        assert_eq!(
            tokens_of(&latex, "\\section{Title} % note"),
            vec![
                (TokenKind::Command, "\\section".to_string()),
                (TokenKind::Comment, "% note".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&latex, "\\begin{document}"),
            vec![
                (TokenKind::Command, "\\begin".to_string()),
                (TokenKind::TagOpening, "{document}".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&latex, "\\end{document}"),
            vec![
                (TokenKind::Command, "\\end".to_string()),
                (TokenKind::TagClosing, "{document}".to_string()),
            ]
        );
        // Escaped percent is a special character, not a comment.
        assert_eq!(
            tokens_of(&latex, "50\\% text"),
            vec![(TokenKind::SpecialChar, "\\%".to_string())]
        );
        // A comment after math resets to the active math mode.
        let (_, state) = latex.tokenize_line("$x", LexState::default());
        assert_eq!(state.latex_math_mode, 1);
        let (tokens, state) = latex.tokenize_line("% note", state);
        assert_eq!(
            token_texts("% note", &tokens),
            vec![(TokenKind::Comment, "% note".to_string())]
        );
        assert_eq!(state.latex_math_mode, 1);
    }

    #[test]
    fn latex_optional_arguments() {
        let latex = lexer("latex");
        assert_eq!(
            tokens_of(&latex, "\\x[12pt]"),
            vec![
                (TokenKind::Command, "\\x".to_string()),
                (TokenKind::CommandOptionalArgument, "[12pt]".to_string()),
            ]
        );
        // Blanks before `[` are part of the optional argument token, matching
        // LexLaTeX's segment start right after the command.
        assert_eq!(
            tokens_of(&latex, "$ x \\in [0,1] $"),
            vec![
                (TokenKind::ShortCommand, "$".to_string()),
                (TokenKind::MathInline, " x ".to_string()),
                (TokenKind::Command, "\\in".to_string()),
                (TokenKind::CommandOptionalArgument, " [0,1]".to_string()),
                (TokenKind::MathInline, " ".to_string()),
                (TokenKind::ShortCommand, "$".to_string()),
            ]
        );
        // A special character before `]` prevents the optional argument.
        assert_eq!(
            tokens_of(&latex, "$ x \\in [0,1) $"),
            vec![
                (TokenKind::ShortCommand, "$".to_string()),
                (TokenKind::MathInline, " x ".to_string()),
                (TokenKind::Command, "\\in".to_string()),
                (TokenKind::MathInline, " [0,1) ".to_string()),
                (TokenKind::ShortCommand, "$".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&latex, "$\\sqrt[n]{abc}$"),
            vec![
                (TokenKind::ShortCommand, "$".to_string()),
                (TokenKind::Command, "\\sqrt".to_string()),
                (TokenKind::CommandOptionalArgument, "[n]".to_string()),
                (TokenKind::MathInline, "{abc}".to_string()),
                (TokenKind::ShortCommand, "$".to_string()),
            ]
        );
        // Optional argument that spans lines.
        let (tokens, state) = latex.tokenize_line("\\usepackage[", LexState::default());
        assert_eq!(
            token_texts("\\usepackage[", &tokens),
            vec![
                (TokenKind::Command, "\\usepackage".to_string()),
                (TokenKind::CommandOptionalArgument, "[".to_string()),
            ]
        );
        assert!(state.latex_cmdopt);
        let (tokens, state) = latex.tokenize_line("a,b]", state);
        assert_eq!(
            token_texts("a,b]", &tokens),
            vec![(TokenKind::CommandOptionalArgument, "a,b]".to_string())]
        );
        assert!(!state.latex_cmdopt);

        // A special character before `]` on a continuation line cancels the
        // optional argument; the current line is tokenized normally.
        let (_, state) = latex.tokenize_line("\\documentclass[a4paper,", LexState::default());
        assert!(state.latex_cmdopt);
        let (tokens, state) = latex.tokenize_line("% note", state);
        assert_eq!(
            token_texts("% note", &tokens),
            vec![(TokenKind::Comment, "% note".to_string())]
        );
        assert!(!state.latex_cmdopt);
        let (_, state) = latex.tokenize_line("\\cmd[a", LexState::default());
        assert!(state.latex_cmdopt);
        let (tokens, state) = latex.tokenize_line("$x$", state);
        assert_eq!(
            token_texts("$x$", &tokens),
            vec![
                (TokenKind::ShortCommand, "$".to_string()),
                (TokenKind::MathInline, "x".to_string()),
                (TokenKind::ShortCommand, "$".to_string()),
            ]
        );
        assert!(!state.latex_cmdopt);
    }

    #[test]
    fn latex_inline_and_block_math() {
        let latex = lexer("latex");
        assert_eq!(
            tokens_of(&latex, "$x+1$"),
            vec![
                (TokenKind::ShortCommand, "$".to_string()),
                (TokenKind::MathInline, "x+1".to_string()),
                (TokenKind::ShortCommand, "$".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&latex, "\\(x\\)"),
            vec![
                (TokenKind::ShortCommand, "\\(".to_string()),
                (TokenKind::MathInline, "x".to_string()),
                (TokenKind::ShortCommand, "\\)".to_string()),
            ]
        );
        // `$$` display math spans lines.
        let (tokens, state) = latex.tokenize_line("$$", LexState::default());
        assert_eq!(
            token_texts("$$", &tokens),
            vec![(TokenKind::ShortCommand, "$$".to_string())]
        );
        assert_eq!(state.latex_math_mode, 2);
        let (tokens, state) = latex.tokenize_line("E &= mc^2", state);
        assert_eq!(
            token_texts("E &= mc^2", &tokens),
            vec![(TokenKind::MathBlock, "E &= mc^2".to_string())]
        );
        assert_eq!(state.latex_math_mode, 2);
        let (tokens, state) = latex.tokenize_line("$$", state);
        assert_eq!(
            token_texts("$$", &tokens),
            vec![(TokenKind::ShortCommand, "$$".to_string())]
        );
        assert_eq!(state.latex_math_mode, 0);
        // `\[ ... \]` and math environments are display math.
        let (tokens, state) = latex.tokenize_line("\\[ a + b \\]", LexState::default());
        assert_eq!(
            token_texts("\\[ a + b \\]", &tokens),
            vec![
                (TokenKind::ShortCommand, "\\[".to_string()),
                (TokenKind::MathBlock, " a + b ".to_string()),
                (TokenKind::ShortCommand, "\\]".to_string()),
            ]
        );
        assert_eq!(state.latex_math_mode, 0);
        let (tokens, state) = latex.tokenize_line("\\begin{align*}", LexState::default());
        assert_eq!(
            token_texts("\\begin{align*}", &tokens),
            vec![
                (TokenKind::Command, "\\begin".to_string()),
                (TokenKind::TagOpening, "{align*}".to_string()),
            ]
        );
        assert_eq!(state.latex_math_mode, 2);
        let (tokens, state) = latex.tokenize_line("\\end{align*}", state);
        assert_eq!(
            token_texts("\\end{align*}", &tokens),
            vec![
                (TokenKind::Command, "\\end".to_string()),
                (TokenKind::TagClosing, "{align*}".to_string()),
            ]
        );
        assert_eq!(state.latex_math_mode, 0);
        // A trailing backslash in math is a syntax error, but math stays
        // active across the comment line.
        let (tokens, state) = latex.tokenize_line("$\\", LexState::default());
        assert_eq!(
            token_texts("$\\", &tokens),
            vec![
                (TokenKind::ShortCommand, "$".to_string()),
                (TokenKind::Error, "\\".to_string()),
            ]
        );
        assert_eq!(state.latex_math_mode, 1);
        let (_, state) = latex.tokenize_line("%comment", state);
        assert_eq!(state.latex_math_mode, 1);
        let (tokens, state) = latex.tokenize_line("$", state);
        assert_eq!(
            token_texts("$", &tokens),
            vec![(TokenKind::ShortCommand, "$".to_string())]
        );
        assert_eq!(state.latex_math_mode, 0);
    }

    #[test]
    fn latex_comment_and_verbatim_blocks() {
        let latex = lexer("latex");
        let (tokens, state) = latex.tokenize_line("\\begin{comment}", LexState::default());
        assert_eq!(
            token_texts("\\begin{comment}", &tokens),
            vec![
                (TokenKind::Command, "\\begin".to_string()),
                (TokenKind::TagOpening, "{comment}".to_string()),
            ]
        );
        assert!(state.latex_block_comment);
        let (tokens, state) = latex.tokenize_line("A block comment", state);
        assert_eq!(
            token_texts("A block comment", &tokens),
            vec![(TokenKind::CommentBlock, "A block comment".to_string())]
        );
        assert!(state.latex_block_comment);
        let (tokens, state) = latex.tokenize_line("x\\end{comment}y", state);
        assert_eq!(
            token_texts("x\\end{comment}y", &tokens),
            vec![
                (TokenKind::CommentBlock, "x".to_string()),
                (TokenKind::Command, "\\end".to_string()),
                (TokenKind::TagClosing, "{comment}".to_string()),
            ]
        );
        assert!(!state.latex_block_comment);

        let (tokens, state) = latex.tokenize_line("\\begin{verbatim}", LexState::default());
        assert_eq!(
            token_texts("\\begin{verbatim}", &tokens),
            vec![
                (TokenKind::Command, "\\begin".to_string()),
                (TokenKind::TagOpening, "{verbatim}".to_string()),
            ]
        );
        assert!(state.latex_verbatim_env);
        let (tokens, state) = latex.tokenize_line("puts $foo", state);
        assert_eq!(
            token_texts("puts $foo", &tokens),
            vec![(TokenKind::VerbatimSegment, "puts $foo".to_string())]
        );
        assert!(state.latex_verbatim_env);
        let (tokens, state) = latex.tokenize_line("\\end{verbatim}", state);
        assert_eq!(
            token_texts("\\end{verbatim}", &tokens),
            vec![
                (TokenKind::Command, "\\end".to_string()),
                (TokenKind::TagClosing, "{verbatim}".to_string()),
            ]
        );
        assert!(!state.latex_verbatim_env);

        // `lstlisting` enters verbatim too and its remainder on the opening
        // line stays verbatim.
        let (tokens, state) =
            latex.tokenize_line("\\begin{lstlisting}[language=make]", LexState::default());
        assert_eq!(
            token_texts("\\begin{lstlisting}[language=make]", &tokens),
            vec![
                (TokenKind::Command, "\\begin".to_string()),
                (TokenKind::TagOpening, "{lstlisting}".to_string()),
                (TokenKind::VerbatimSegment, "[language=make]".to_string()),
            ]
        );
        assert!(state.latex_verbatim_env);

        // Inline `\verb|...|` and its unterminated error case.
        assert_eq!(
            tokens_of(&latex, "\\verb|c|"),
            vec![
                (TokenKind::Command, "\\verb".to_string()),
                (TokenKind::VerbatimSegment, "|c|".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&latex, "\\verb| a"),
            vec![
                (TokenKind::Command, "\\verb".to_string()),
                (TokenKind::Error, "| a".to_string()),
            ]
        );
    }

    #[test]
    fn latex_special_chars_and_syntax_errors() {
        let latex = lexer("latex");
        assert_eq!(
            tokens_of(&latex, "\\# \\$ \\% \\& \\_ \\{ \\} \\ "),
            vec![
                (TokenKind::SpecialChar, "\\#".to_string()),
                (TokenKind::SpecialChar, "\\$".to_string()),
                (TokenKind::SpecialChar, "\\%".to_string()),
                (TokenKind::SpecialChar, "\\&".to_string()),
                (TokenKind::SpecialChar, "\\_".to_string()),
                (TokenKind::SpecialChar, "\\{".to_string()),
                (TokenKind::SpecialChar, "\\}".to_string()),
                (TokenKind::SpecialChar, "\\ ".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&latex, "\\\\"),
            vec![(TokenKind::ShortCommand, "\\\\".to_string())]
        );
        assert_eq!(
            tokens_of(&latex, "\\"),
            vec![(TokenKind::Error, "\\".to_string())]
        );
        assert_eq!(
            tokens_of(&latex, "\\begin a"),
            vec![
                (TokenKind::Command, "\\begin".to_string()),
                (TokenKind::Error, " a".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&latex, "\\begin{env"),
            vec![
                (TokenKind::Command, "\\begin".to_string()),
                (TokenKind::Error, "{env".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&latex, "\\end{env"),
            vec![
                (TokenKind::Command, "\\end".to_string()),
                (TokenKind::Error, "{env".to_string()),
            ]
        );
        // Invalid tags stop at the invalid character and normal lexing
        // continues, so a following comment is still highlighted.
        assert_eq!(
            tokens_of(&latex, "\\begin{bad env} % note"),
            vec![
                (TokenKind::Command, "\\begin".to_string()),
                (TokenKind::Error, "{bad ".to_string()),
                (TokenKind::Comment, "% note".to_string()),
            ]
        );
        // A `\verb` at line end or followed by `*` / space is not a verbatim
        // command (upstream behavior); only the command token is emitted.
        for source in ["\\verb", "\\verb*", "\\verb "] {
            assert_eq!(
                tokens_of(&latex, source),
                vec![(TokenKind::Command, "\\verb".to_string())],
                "{source}"
            );
        }
    }

    #[test]
    fn latex_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let latex = table.lexer("latex").expect("latex styles");
        for (kind, name, color) in [
            (TokenKind::Command, "COMMAND", 0xAA0000),
            (TokenKind::TagOpening, "TAG OPENING", 0x880088),
            (TokenKind::MathInline, "MATH INLINE", 0x0000FF),
            (TokenKind::Comment, "COMMENT", 0x00AA00),
            (TokenKind::TagClosing, "TAG CLOSING", 0x880088),
            (TokenKind::MathBlock, "MATH BLOCK", 0x0000AA),
            (TokenKind::CommentBlock, "COMMENT BLOCK", 0x00AA00),
            (TokenKind::VerbatimSegment, "VERBATIM SEGMENT", 0x666666),
            (TokenKind::ShortCommand, "SHORT COMMAND", 0xAA6600),
            (TokenKind::SpecialChar, "SPECIAL CHAR", 0xAAAA00),
            (
                TokenKind::CommandOptionalArgument,
                "COMMAND OPTIONAL ARGUMENT",
                0xFF9900,
            ),
            (TokenKind::Error, "SYNTAX ERROR", 0x000000),
        ] {
            let resolved = latex
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn latex_state_resets_for_embedded_markup() {
        let mut state = LexState {
            latex_math_mode: 2,
            latex_block_comment: true,
            latex_verbatim_env: true,
            latex_cmdopt: true,
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert_eq!(state.latex_math_mode, 0);
        assert!(!state.latex_block_comment);
        assert!(!state.latex_verbatim_env);
        assert!(!state.latex_cmdopt);
        assert_eq!(LexState::default().latex_math_mode, 0);
    }

    #[test]
    fn matlab_comments_strings_and_commands() {
        let matlab = lexer("matlab");
        assert_eq!(
            lexer_kind(Language::from_name("matlab")),
            Some(LexerKind::Matlab)
        );
        assert_eq!(
            tokens_of(&matlab, "% comment"),
            vec![(TokenKind::Comment, "% comment".to_string())]
        );
        assert_eq!(
            tokens_of(&matlab, "x = 1 % note"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Comment, "% note".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "!ls -la % still command"),
            vec![(TokenKind::Command, "!ls -la % still command".to_string())]
        );

        // Single-quoted strings use '' escapes; an unterminated string is
        // styled to the end of the line and does not carry over.
        assert_eq!(
            tokens_of(&matlab, "s = 'hello'"),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "'hello'".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "s = 'it''s'"),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "'it''s'".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "s = '%{';"),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "'%{'".to_string()),
                (TokenKind::Operator, ";".to_string()),
            ]
        );
        let (tokens, state) = matlab.tokenize_line("x = 'oops", LexState::default());
        assert_eq!(
            token_texts("x = 'oops", &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "'oops".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        // Double-quoted strings use their own style and do not join across
        // adjacent quote pairs, matching LexMatlab.
        assert_eq!(
            tokens_of(&matlab, "s = \"hello\""),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::DoubleQuoteString, "\"hello\"".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "s = \"a\"\"b\""),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::DoubleQuoteString, "\"a\"".to_string()),
                (TokenKind::DoubleQuoteString, "\"b\"".to_string()),
            ]
        );
        let (tokens, state) = matlab.tokenize_line("x = \"oops", LexState::default());
        assert_eq!(
            token_texts("x = \"oops", &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::DoubleQuoteString, "\"oops".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn matlab_transpose_numbers_and_operators() {
        let matlab = lexer("matlab");
        // `'` is transpose after identifiers, numbers and closing brackets.
        assert_eq!(
            tokens_of(&matlab, "a'"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "'".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "a.'"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, ".'".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "y = [1 2]';"),
            vec![
                (TokenKind::Identifier, "y".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, "'".to_string()),
                (TokenKind::Operator, ";".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "a = (b + c)'"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Identifier, "c".to_string()),
                (TokenKind::Operator, ")".to_string()),
                (TokenKind::Operator, "'".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "x = 2'"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, "'".to_string()),
            ]
        );
        // Keywords reset transpose, so `'` after `if` starts a string.
        assert_eq!(
            tokens_of(&matlab, "if 'x'"),
            vec![
                (TokenKind::Keyword, "if".to_string()),
                (TokenKind::String, "'x'".to_string()),
            ]
        );

        for number in [
            "42", "3.14", ".5", "1e+5", "1E-2", "0xFF", "0x1F", "1i", "2j", "1_000", "3s", "4u",
        ] {
            assert_eq!(
                tokens_of(&matlab, number),
                vec![(TokenKind::Number, number.to_string())],
                "{number}"
            );
        }
        assert_eq!(
            tokens_of(&matlab, "for i = 1:10"),
            vec![
                (TokenKind::Keyword, "for".to_string()),
                (TokenKind::Identifier, "i".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Number, "10".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "a != b"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "!".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "b".to_string()),
            ]
        );
        for line in ["x .* y", "x ./ y", "x .\\ y", "x .^ y"] {
            assert_eq!(
                tokens_of(&matlab, line),
                vec![
                    (TokenKind::Identifier, "x".to_string()),
                    (TokenKind::Operator, line[2..4].to_string()),
                    (TokenKind::Identifier, "y".to_string()),
                ],
                "{line}"
            );
        }
        assert_eq!(
            tokens_of(&matlab, "@(x) x + 1"),
            vec![
                (TokenKind::Operator, "@".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, ")".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "a = b \\ 2"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "\\".to_string()),
                (TokenKind::Number, "2".to_string()),
            ]
        );
        // `...` continuation: LexMatlab styles the first dot as OPERATOR
        // and the remainder of the line as COMMENT.
        let (tokens, state) = matlab.tokenize_line("x = 1 + ... comment", LexState::default());
        assert_eq!(
            token_texts("x = 1 + ... comment", &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Operator, ".".to_string()),
                (TokenKind::Comment, ".. comment".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());
        assert_eq!(
            tokens_of(&matlab, "2"),
            vec![(TokenKind::Number, "2".to_string())]
        );
    }

    #[test]
    fn matlab_block_comments_and_scope_keywords() {
        let matlab = lexer("matlab");
        // Block comments require the marker to be the first non-space text
        // with only trailing whitespace, and nest.
        let (tokens, state) = matlab.tokenize_line("%{", LexState::default());
        assert_eq!(
            token_texts("%{", &tokens),
            vec![(TokenKind::Comment, "%{".to_string())]
        );
        assert_eq!(state.matlab_comment_depth, 1);
        let (tokens, state) = matlab.tokenize_line("inside % not marker", state);
        assert_eq!(
            token_texts("inside % not marker", &tokens),
            vec![(TokenKind::Comment, "inside % not marker".to_string())]
        );
        assert_eq!(state.matlab_comment_depth, 1);
        let (tokens, state) = matlab.tokenize_line("%{", state);
        assert_eq!(
            token_texts("%{", &tokens),
            vec![(TokenKind::Comment, "%{".to_string())]
        );
        assert_eq!(state.matlab_comment_depth, 2);
        let (tokens, state) = matlab.tokenize_line("%}", state);
        assert_eq!(
            token_texts("%}", &tokens),
            vec![(TokenKind::Comment, "%}".to_string())]
        );
        assert_eq!(state.matlab_comment_depth, 1);
        let (tokens, state) = matlab.tokenize_line("  %}   ", state);
        assert_eq!(
            token_texts("  %}   ", &tokens),
            vec![(TokenKind::Comment, "  %}".to_string())]
        );
        assert_eq!(state.matlab_comment_depth, 0);
        assert_eq!(
            tokens_of(&matlab, "x = 1"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );

        // A `%{` with trailing text is an ordinary line comment.
        let (tokens, state) = matlab.tokenize_line("%{ not a block", LexState::default());
        assert_eq!(
            token_texts("%{ not a block", &tokens),
            vec![(TokenKind::Comment, "%{ not a block".to_string())]
        );
        assert_eq!(state.matlab_comment_depth, 0);
        let (tokens, state) = matlab.tokenize_line("%}", LexState::default());
        assert_eq!(
            token_texts("%}", &tokens),
            vec![(TokenKind::Comment, "%}".to_string())]
        );
        assert_eq!(state.matlab_comment_depth, 0);

        // Indented block marker: leading spaces stay DEFAULT (not emitted).
        let (tokens, state) = matlab.tokenize_line("  %{  ", LexState::default());
        assert_eq!(
            token_texts("  %{  ", &tokens),
            vec![(TokenKind::Comment, "%{  ".to_string())]
        );
        assert_eq!(state.matlab_comment_depth, 1);

        // `end` inside brackets is NUMBER; bracket depth carries across lines.
        let (tokens, state) = matlab.tokenize_line("a = [", LexState::default());
        assert_eq!(
            token_texts("a = [", &tokens),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Operator, "[".to_string()),
            ]
        );
        assert_eq!(state.matlab_allow_end_op, 1);
        let (tokens, state) = matlab.tokenize_line("1 2 end", state);
        assert_eq!(
            token_texts("1 2 end", &tokens),
            vec![
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Number, "end".to_string()),
            ]
        );
        let (tokens, state) = matlab.tokenize_line("]", state);
        assert_eq!(
            token_texts("]", &tokens),
            vec![(TokenKind::Operator, "]".to_string())]
        );
        assert_eq!(state, LexState::default());
        assert_eq!(
            tokens_of(&matlab, "a(end)"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Number, "end".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&matlab, "end"),
            vec![(TokenKind::Keyword, "end".to_string())]
        );

        // classdef member keywords and the `arguments` block are recognised
        // through keyword fold/scope state.
        let (tokens, state) = matlab.tokenize_line("classdef MyClass", LexState::default());
        assert_eq!(
            token_texts("classdef MyClass", &tokens),
            vec![
                (TokenKind::Keyword, "classdef".to_string()),
                (TokenKind::Identifier, "MyClass".to_string()),
            ]
        );
        assert!(state.matlab_in_class_scope);
        assert_eq!(state.matlab_fold_level, 1);
        let (tokens, state) = matlab.tokenize_line("    properties", state);
        assert_eq!(
            token_texts("    properties", &tokens),
            vec![(TokenKind::Keyword, "properties".to_string())]
        );
        assert_eq!(state.matlab_fold_level, 2);
        let (tokens, state) = matlab.tokenize_line("        x", state);
        assert_eq!(
            token_texts("        x", &tokens),
            vec![(TokenKind::Identifier, "x".to_string())]
        );
        let (tokens, state) = matlab.tokenize_line("    end", state);
        assert_eq!(
            token_texts("    end", &tokens),
            vec![(TokenKind::Keyword, "end".to_string())]
        );
        assert_eq!(state.matlab_fold_level, 1);
        let (tokens, state) = matlab.tokenize_line("    methods", state);
        assert_eq!(
            token_texts("    methods", &tokens),
            vec![(TokenKind::Keyword, "methods".to_string())]
        );
        assert_eq!(state.matlab_fold_level, 2);
        let (tokens, state) = matlab.tokenize_line("        function f", state);
        assert_eq!(
            token_texts("        function f", &tokens),
            vec![
                (TokenKind::Keyword, "function".to_string()),
                (TokenKind::Identifier, "f".to_string()),
            ]
        );
        assert_eq!(state.matlab_fold_level, 3);
        // Nested inside a method at fold level > 2, `properties` is an
        // ordinary identifier.
        let (tokens, _) = matlab.tokenize_line("        properties", state);
        assert_eq!(
            token_texts("        properties", &tokens),
            vec![(TokenKind::Identifier, "properties".to_string())]
        );
        assert_eq!(
            tokens_of(&matlab, "properties"),
            vec![(TokenKind::Identifier, "properties".to_string())]
        );
        assert_eq!(
            tokens_of(&matlab, "arguments = 1"),
            vec![
                (TokenKind::Identifier, "arguments".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );

        let (tokens, state) = matlab.tokenize_line("function f(x)", LexState::default());
        assert_eq!(
            token_texts("function f(x)", &tokens),
            vec![
                (TokenKind::Keyword, "function".to_string()),
                (TokenKind::Identifier, "f".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
        assert!(state.matlab_expecting_arguments_block);
        assert_eq!(state.matlab_fold_level, 1);
        let (tokens, state) = matlab.tokenize_line("    arguments", state);
        assert_eq!(
            token_texts("    arguments", &tokens),
            vec![(TokenKind::Keyword, "arguments".to_string())]
        );
        assert!(state.matlab_in_arguments_scope);
        assert_eq!(state.matlab_fold_level, 2);
        let (tokens, state) = matlab.tokenize_line("        x double", state);
        assert_eq!(
            token_texts("        x double", &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Identifier, "double".to_string()),
            ]
        );
        let (tokens, state) = matlab.tokenize_line("    end", state);
        assert_eq!(
            token_texts("    end", &tokens),
            vec![(TokenKind::Keyword, "end".to_string())]
        );
        assert!(!state.matlab_in_arguments_scope);
        assert_eq!(state.matlab_fold_level, 1);
        let (tokens, state) = matlab.tokenize_line("end", state);
        assert_eq!(
            token_texts("end", &tokens),
            vec![(TokenKind::Keyword, "end".to_string())]
        );
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn matlab_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let matlab = table.lexer("matlab").expect("matlab styles");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::Command, "COMMAND", 0x8000FF),
            (TokenKind::Number, "NUMBER", 0xFF8000),
            (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
            (TokenKind::String, "STRING", 0x808080),
            (TokenKind::Operator, "OPERATOR", 0x000080),
            (TokenKind::Identifier, "IDENTIFIER", 0x000000),
            (
                TokenKind::DoubleQuoteString,
                "DOUBLE QUOTE STRING",
                0x808080,
            ),
        ] {
            let resolved = matlab
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
        assert_eq!(
            lexer_kind(Language::from_name("matlab")),
            Some(LexerKind::Matlab)
        );
    }

    #[test]
    fn matlab_state_resets_for_embedded_markup() {
        let mut state = LexState {
            matlab_comment_depth: 3,
            matlab_allow_end_op: 2,
            matlab_fold_level: 4,
            matlab_expecting_arguments_block: true,
            matlab_in_arguments_scope: true,
            matlab_in_class_scope: true,
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn fortran_comments_strings_and_preprocessor() {
        let fortran = lexer("fortran");
        assert_eq!(
            lexer_kind(Language::from_name("fortran")),
            Some(LexerKind::Fortran)
        );
        assert_eq!(
            tokens_of(&fortran, "! note"),
            vec![(TokenKind::Comment, "! note".to_string())]
        );
        assert_eq!(
            tokens_of(&fortran, "x = 1 ! trailing"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Comment, "! trailing".to_string()),
            ]
        );
        // Doubled quotes escape a quote inside either string style.
        assert_eq!(
            tokens_of(&fortran, "x = 'it''s' ! c"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "'it''s'".to_string()),
                (TokenKind::Comment, "! c".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&fortran, r#"x = "a""b""#),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String2, r#""a""b""#.to_string()),
            ]
        );
        // A leading `#` and compiler directives (`!dir$`, `!$omp`) are
        // preprocessor lines.
        assert_eq!(
            tokens_of(&fortran, "  #include <x>"),
            vec![(TokenKind::Preprocessor, "#include <x>".to_string())]
        );
        assert_eq!(
            tokens_of(&fortran, "!dir$ vector"),
            vec![(TokenKind::Preprocessor, "!dir$ vector".to_string())]
        );
        assert_eq!(
            tokens_of(&fortran, "!$omp parallel"),
            vec![(TokenKind::Preprocessor, "!$omp parallel".to_string())]
        );
        let line = "x = 'oops";
        let (tokens, state) = fortran.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::StringEol, "'oops".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn fortran_keywords_numbers_operators_and_labels() {
        let fortran = lexer("fortran");
        assert_eq!(
            tokens_of(&fortran, "program hello"),
            vec![
                (TokenKind::Keyword, "program".to_string()),
                (TokenKind::Identifier, "hello".to_string()),
            ]
        );
        // Keywords match case-insensitively against instre1/instre2/type1.
        assert_eq!(
            tokens_of(&fortran, "PROGRAM Hello"),
            vec![
                (TokenKind::Keyword, "PROGRAM".to_string()),
                (TokenKind::Identifier, "Hello".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&fortran, "x = sin(y) + doublecomplex(z)"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Keyword2, "sin".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Identifier, "y".to_string()),
                (TokenKind::Operator, ")".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Type, "doublecomplex".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Identifier, "z".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
        for number in ["42", "3.14", ".5", "b'1010'", "1.0d0"] {
            let line = format!("x = {number}");
            let kinds = tokens_of(&fortran, &line);
            assert!(
                kinds.contains(&(TokenKind::Number, number.to_string())),
                "{number}: {kinds:?}"
            );
        }
        // Dot operators are OPERATOR2, and labels are only recognised at the
        // start of a free-form line.
        let kinds = tokens_of(&fortran, "if (a .and. b .eq. c) then");
        assert!(kinds.contains(&(TokenKind::Keyword, "if".to_string())));
        assert!(kinds.contains(&(TokenKind::Operator2, ".and.".to_string())));
        assert!(kinds.contains(&(TokenKind::Operator2, ".eq.".to_string())));
        assert!(kinds.contains(&(TokenKind::Keyword, "then".to_string())));
        assert_eq!(
            tokens_of(&fortran, "100 continue"),
            vec![
                (TokenKind::Label, "100".to_string()),
                (TokenKind::Keyword, "continue".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&fortran, "  10x = 5"),
            vec![
                (TokenKind::Label, "10".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "5".to_string()),
            ]
        );
        // `%` terminates an identifier and becomes an operator.
        assert_eq!(
            tokens_of(&fortran, "a%b"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "%".to_string()),
                (TokenKind::Identifier, "b".to_string()),
            ]
        );
    }

    #[test]
    fn fortran_continuation_and_string_continuation() {
        let fortran = lexer("fortran");
        let line = "x = 1 + &";
        let (tokens, state) = fortran.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Continuation, "&".to_string()),
            ]
        );
        assert!(state.fortran_continued_line);
        assert_eq!(state.fortran_string, None);

        let line = "& 2";
        let (tokens, state) = fortran.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Continuation, "&".to_string()),
                (TokenKind::Number, "2".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        // `&` followed by a comment is a continuation marker plus comment.
        assert_eq!(
            tokens_of(&fortran, "x = 1 & ! note"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Continuation, "&".to_string()),
                (TokenKind::Comment, "! note".to_string()),
            ]
        );

        // A string can be continued across lines with trailing/leading `&`.
        let line = "s = 'abc&";
        let (tokens, state) = fortran.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "'abc".to_string()),
                (TokenKind::Continuation, "&".to_string()),
            ]
        );
        assert_eq!(state.fortran_string, Some('\''));
        assert!(state.fortran_continued_line);

        let line = "&def'";
        let (tokens, state) = fortran.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Continuation, "&".to_string()),
                (TokenKind::String, "def'".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        // `&` followed by a comment is still a continuation: the next line
        // starts with an expression, not a statement label.
        let line = "x = 1 + & ! comment";
        let (tokens, state) = fortran.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Continuation, "&".to_string()),
                (TokenKind::Comment, "! comment".to_string()),
            ]
        );
        assert!(state.fortran_continued_line);
        let line = "2 + 3";
        let (tokens, state) = fortran.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Number, "2".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "3".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        // Blank and comment lines may sit between continuation lines.
        let (_, state) = fortran.tokenize_line("x = 1 + &", LexState::default());
        assert!(state.fortran_continued_line);
        let (tokens, state) = fortran.tokenize_line("", state);
        assert!(tokens.is_empty());
        assert!(state.fortran_continued_line);
        let line = "! note";
        let (tokens, state) = fortran.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Comment, "! note".to_string())]
        );
        assert!(state.fortran_continued_line);
        let line = "& 2";
        let (tokens, state) = fortran.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Continuation, "&".to_string()),
                (TokenKind::Number, "2".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        // A `!` inside a string literal is literal text, not a comment, so
        // `& !` inside a closed string does not continue onto the next line.
        assert_eq!(
            tokens_of(&fortran, "s = 'rock & ! roll'"),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, "'rock & ! roll'".to_string()),
            ]
        );
        let line = "s = 'abc& ! note";
        let (tokens, state) = fortran.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::StringEol, "'abc& ! note".to_string()),
            ]
        );
        assert_eq!(state.fortran_string, None);
        assert!(!state.fortran_continued_line);
    }

    #[test]
    fn fortran_fixed_form_comments_labels_continuation_and_columns() {
        let fixed = lexer("fortran77");
        assert_eq!(
            lexer_kind(Language::from_name("fortran77")),
            Some(LexerKind::Fortran)
        );
        assert_eq!(Language::from_name("fortran77").lexer(), "fortran77");
        assert_eq!(
            tokens_of(&fixed, "C comment"),
            vec![(TokenKind::Comment, "C comment".to_string())]
        );
        assert_eq!(
            tokens_of(&fixed, "*star comment"),
            vec![(TokenKind::Comment, "*star comment".to_string())]
        );
        assert_eq!(
            tokens_of(&fixed, "      ! note"),
            vec![(TokenKind::Comment, "! note".to_string())]
        );
        assert_eq!(
            tokens_of(&fixed, "cdec$ vector"),
            vec![(TokenKind::Preprocessor, "cdec$ vector".to_string())]
        );
        // Digits in columns 1-5 are a label; columns 7+ are code.
        assert_eq!(
            tokens_of(&fixed, "  100 CONTINUE"),
            vec![
                (TokenKind::Label, "100".to_string()),
                (TokenKind::Keyword, "CONTINUE".to_string()),
            ]
        );
        // Any non-blank/non-zero column 6 character is a continuation marker.
        assert_eq!(
            tokens_of(&fixed, "     1x = 1"),
            vec![
                (TokenKind::Continuation, "1".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        // Columns 73+ are comments, except compiler directives.
        let line = format!("      x{}!tail", " ".repeat(65));
        assert_eq!(
            token_texts(&line, &fixed.tokenize_line(&line, LexState::default()).0),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Comment, "!tail".to_string()),
            ]
        );
        let line = format!("      x{}!dir$ vector", " ".repeat(65));
        assert_eq!(
            token_texts(&line, &fixed.tokenize_line(&line, LexState::default()).0),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Preprocessor, "!dir$ vector".to_string()),
            ]
        );
        // A fixed-form string carries over a column 6 continuation marker.
        let line = "      x = 'abc";
        let (tokens, state) = fixed.tokenize_line(line, LexState::default());
        assert_eq!(state.fortran_string, Some('\''));
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::StringEol && t.start == 10),
            "{tokens:?}"
        );
        let line = "     1def'";
        let (tokens, state) = fixed.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Continuation, "1".to_string()),
                (TokenKind::String, "def'".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn fortran_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let fortran = table.lexer("fortran").expect("fortran styles");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::Number, "NUMBER", 0xFF8000),
            (TokenKind::String, "STRING", 0x808080),
            (TokenKind::String2, "STRING2", 0x808080),
            (TokenKind::Operator, "OPERATOR", 0x000080),
            (TokenKind::Operator2, "OPERATOR2", 0x808080),
            (TokenKind::Identifier, "IDENTIFIER", 0x000000),
            (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
            (TokenKind::Keyword2, "FUNCTION1", 0x8000FF),
            (TokenKind::Type, "FUNCTION2", 0x0080C0),
            (TokenKind::Preprocessor, "PREPROCESSOR", 0x800000),
            (TokenKind::Label, "LABEL", 0x000000),
            (TokenKind::Continuation, "CONTINUATION", 0x008000),
        ] {
            let resolved = fortran
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
        // The bundled fortran table has no STRING EOL WordsStyle.
        assert!(fortran.style_for_kind(TokenKind::StringEol).is_none());
        let fixed = table.lexer("fortran77").expect("fortran77 styles");
        assert_eq!(
            fixed
                .style_for_kind(TokenKind::Keyword2)
                .map(|style| style.name.as_str()),
            Some("FUNCTION1")
        );
    }

    #[test]
    fn fortran_state_resets_for_embedded_markup() {
        let mut state = LexState {
            fortran_continued_line: true,
            fortran_string: Some('"'),
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert!(!state.fortran_continued_line);
        assert_eq!(state.fortran_string, None);
        assert_eq!(LexState::default().fortran_string, None);
    }

    #[test]
    fn lua_comments_and_long_brackets() {
        let lua = lexer("lua");
        assert_eq!(lexer_kind(Language::from_name("lua")), Some(LexerKind::Lua));
        assert_eq!(
            tokens_of(&lua, "-- note"),
            vec![(TokenKind::CommentLine, "-- note".to_string())]
        );
        assert_eq!(
            tokens_of(&lua, "#!/usr/bin/env lua"),
            vec![(TokenKind::CommentLine, "#!/usr/bin/env lua".to_string())]
        );
        // `---` starts a doc comment run that continues across blank lines
        // until code is seen.
        let (tokens, state) = lua.tokenize_line("--- doc", LexState::default());
        assert_eq!(
            token_texts("--- doc", &tokens),
            vec![(TokenKind::CommentDoc, "--- doc".to_string())]
        );
        assert!(state.lua_doc_comment);
        let (tokens, state) = lua.tokenize_line("-- still doc", state);
        assert_eq!(
            token_texts("-- still doc", &tokens),
            vec![(TokenKind::CommentDoc, "-- still doc".to_string())]
        );
        assert!(state.lua_doc_comment);
        let (tokens, state) = lua.tokenize_line("", state);
        assert!(tokens.is_empty());
        assert!(state.lua_doc_comment);
        let (tokens, state) = lua.tokenize_line("2 -- code breaks doc", state);
        assert_eq!(
            token_texts("2 -- code breaks doc", &tokens),
            vec![
                (TokenKind::Number, "2".to_string()),
                (TokenKind::CommentLine, "-- code breaks doc".to_string()),
            ]
        );
        assert!(!state.lua_doc_comment);

        // Block comments with level-1 and level-2 long brackets.
        let (tokens, state) = lua.tokenize_line("--[[ block", LexState::default());
        assert_eq!(
            token_texts("--[[ block", &tokens),
            vec![(TokenKind::Comment, "--[[ block".to_string())]
        );
        assert_eq!(state.in_long_bracket, 1);
        assert!(state.in_block_comment);
        let (tokens, state) = lua.tokenize_line("body", state);
        assert_eq!(
            token_texts("body", &tokens),
            vec![(TokenKind::Comment, "body".to_string())]
        );
        assert!(state.in_block_comment);
        let (tokens, state) = lua.tokenize_line("]] tail", state);
        assert_eq!(
            token_texts("]] tail", &tokens),
            vec![
                (TokenKind::Comment, "]]".to_string()),
                (TokenKind::Identifier, "tail".to_string()),
            ]
        );
        assert_eq!(state.in_long_bracket, 0);
        assert!(!state.in_block_comment);

        let (tokens, state) = lua.tokenize_line("--[=[ a ]] b ]=] tail", LexState::default());
        assert_eq!(
            token_texts("--[=[ a ]] b ]=] tail", &tokens),
            vec![
                (TokenKind::Comment, "--[=[ a ]] b ]=]".to_string()),
                (TokenKind::Identifier, "tail".to_string()),
            ]
        );
        assert_eq!(state.in_long_bracket, 0);
        let (tokens, state) = lua.tokenize_line("--[==[ a ]=] b ]==] tail", LexState::default());
        assert_eq!(
            token_texts("--[==[ a ]=] b ]==] tail", &tokens),
            vec![
                (TokenKind::Comment, "--[==[ a ]=] b ]==]".to_string()),
                (TokenKind::Identifier, "tail".to_string()),
            ]
        );
        assert_eq!(state.in_long_bracket, 0);
        assert_eq!(
            tokens_of(&lua, "--[ not block"),
            vec![(TokenKind::CommentLine, "--[ not block".to_string())]
        );

        // `$` at column 0 is the obsolete preprocessor style.
        assert_eq!(
            tokens_of(&lua, "$if"),
            vec![(TokenKind::Preprocessor, "$if".to_string())]
        );
        assert_eq!(
            tokens_of(&lua, "  $if"),
            vec![(TokenKind::Keyword, "if".to_string())]
        );
    }

    #[test]
    fn lua_strings_and_escapes() {
        let lua = lexer("lua");
        assert_eq!(
            tokens_of(&lua, r#"x = "a\"b""#),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::String, r#""a\"b""#.to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&lua, r"x = 'it\'s'"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Char, r"'it\'s'".to_string()),
            ]
        );
        let (tokens, state) = lua.tokenize_line(r#""oops"#, LexState::default());
        assert_eq!(
            token_texts(r#""oops"#, &tokens),
            vec![(TokenKind::StringEol, r#""oops"#.to_string())]
        );
        assert_eq!(state.in_string, None);
        assert!(!state.lua_string_ws);

        // Backslash-newline continues a quoted string on the next line.
        let line = "\"open\\";
        let (tokens, state) = lua.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::String, line.to_string())]
        );
        assert_eq!(state.in_string, Some('"'));
        assert!(!state.lua_string_ws);
        let line = r#"close" tail"#;
        let (tokens, state) = lua.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::String, r#"close""#.to_string()),
                (TokenKind::Identifier, "tail".to_string()),
            ]
        );
        assert_eq!(state.in_string, None);

        let line = "'a\\";
        let (tokens, state) = lua.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Char, line.to_string())]
        );
        assert_eq!(state.in_string, Some('\''));
        let line = "b'";
        let (tokens, state) = lua.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::Char, "b'".to_string())]
        );
        assert_eq!(state.in_string, None);

        // `\z` skips whitespace including newlines until a non-space char.
        let line = r#""a\z  "#;
        let (tokens, state) = lua.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::String, line.to_string())]
        );
        assert_eq!(state.in_string, Some('"'));
        assert!(state.lua_string_ws);
        let line = r#"  b""#;
        let (tokens, state) = lua.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::String, line.to_string())]
        );
        assert_eq!(state.in_string, None);
        assert!(!state.lua_string_ws);
        let line = r#""a\z b"#;
        let (tokens, state) = lua.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![(TokenKind::StringEol, line.to_string())]
        );
        assert_eq!(state.in_string, None);
    }

    #[test]
    fn lua_long_strings_levels_and_multiline() {
        let lua = lexer("lua");
        assert_eq!(
            tokens_of(&lua, "local s = [[a ]]"),
            vec![
                (TokenKind::Keyword, "local".to_string()),
                (TokenKind::Identifier, "s".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::LiteralString, "[[a ]]".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&lua, "x = [=[a ]=]"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::LiteralString, "[=[a ]=]".to_string()),
            ]
        );
        // A mismatched close delimiter does not end the long string.
        assert_eq!(
            tokens_of(&lua, "[[a ]=] b]]"),
            vec![(TokenKind::LiteralString, "[[a ]=] b]]".to_string())]
        );
        // `[==[` carries level 3 across lines; the closing level must match.
        let line = "local t = [==[open";
        let (tokens, state) = lua.tokenize_line(line, LexState::default());
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::Keyword, "local".to_string()),
                (TokenKind::Identifier, "t".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::LiteralString, "[==[open".to_string()),
            ]
        );
        assert_eq!(state.in_long_bracket, 3);
        assert!(!state.in_block_comment);
        let line = "body ]==] done";
        let (tokens, state) = lua.tokenize_line(line, state);
        assert_eq!(
            token_texts(line, &tokens),
            vec![
                (TokenKind::LiteralString, "body ]==]".to_string()),
                (TokenKind::Identifier, "done".to_string()),
            ]
        );
        assert_eq!(state.in_long_bracket, 0);
        assert_eq!(
            tokens_of(&lua, "[x]"),
            vec![
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "]".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&lua, "[=x"),
            vec![
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "x".to_string()),
            ]
        );
    }

    #[test]
    fn lua_keywords_numbers_operators_and_labels() {
        let lua = lexer("lua");
        for number in ["42", "3.14", ".5", "0xFF", "1e-3", "1.5E+2", "0x1.8p-1"] {
            assert_eq!(
                tokens_of(&lua, number),
                vec![(TokenKind::Number, number.to_string())],
                "{number}"
            );
        }
        assert_eq!(
            tokens_of(&lua, "and"),
            vec![(TokenKind::Keyword, "and".to_string())]
        );
        assert_eq!(
            tokens_of(&lua, "print"),
            vec![(TokenKind::Keyword2, "print".to_string())]
        );
        // Dotted library names match the longest keyword-list entry.
        assert_eq!(
            tokens_of(&lua, "string.byte"),
            vec![(TokenKind::Type, "string.byte".to_string())]
        );
        assert_eq!(
            tokens_of(&lua, "coroutine.create"),
            vec![(TokenKind::Type2, "coroutine.create".to_string())]
        );
        assert_eq!(
            tokens_of(&lua, "math.ab"),
            vec![
                (TokenKind::Keyword2, "math".to_string()),
                (TokenKind::Identifier, ".ab".to_string()),
            ]
        );
        // Colon chains that do not match any keyword list are one identifier.
        assert_eq!(
            tokens_of(&lua, "foo.bar"),
            vec![(TokenKind::Identifier, "foo.bar".to_string())]
        );
        // A later keyword segment cannot be mixed into an identifier.
        assert_eq!(
            tokens_of(&lua, "foo.if"),
            vec![
                (TokenKind::Identifier, "foo".to_string()),
                (TokenKind::Operator, ".".to_string()),
                (TokenKind::Keyword, "if".to_string()),
            ]
        );

        let mut custom = lexer("lua");
        custom.types3.insert("u3".to_string());
        custom.types4.insert("u4".to_string());
        for (index, word) in ["s1", "s2", "s3", "s4"].into_iter().enumerate() {
            custom.substyles[index].insert(word.to_string());
        }
        assert_eq!(
            tokens_of(&custom, "u3"),
            vec![(TokenKind::Type3, "u3".to_string())]
        );
        assert_eq!(
            tokens_of(&custom, "u4"),
            vec![(TokenKind::Type4, "u4".to_string())]
        );
        for (index, word) in ["s1", "s2", "s3", "s4"].into_iter().enumerate() {
            assert_eq!(
                tokens_of(&custom, word),
                vec![(TokenKind::Substyle(index as u8 + 1), word.to_string())],
                "{word}"
            );
        }

        assert_eq!(
            tokens_of(&lua, "x = a + b * c"),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, "*".to_string()),
                (TokenKind::Identifier, "c".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&lua, "#t"),
            vec![
                (TokenKind::Operator, "#".to_string()),
                (TokenKind::Identifier, "t".to_string()),
            ]
        );

        assert_eq!(
            tokens_of(&lua, "::label::"),
            vec![(TokenKind::Label, "::label::".to_string())]
        );
        assert_eq!(
            tokens_of(&lua, ":: label ::"),
            vec![
                (TokenKind::Label, "::".to_string()),
                (TokenKind::Label, "label".to_string()),
                (TokenKind::Label, "::".to_string()),
            ]
        );
        let keyword_label = tokens_of(&lua, "::if::");
        assert!(
            !keyword_label
                .iter()
                .any(|(kind, _)| *kind == TokenKind::Label),
            "{keyword_label:?}"
        );
        assert!(
            keyword_label.contains(&(TokenKind::Keyword, "if".to_string())),
            "{keyword_label:?}"
        );
        assert_eq!(
            tokens_of(&lua, "goto label"),
            vec![
                (TokenKind::Keyword, "goto".to_string()),
                (TokenKind::Label, "label".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&lua, "goto end"),
            vec![
                (TokenKind::Keyword, "goto".to_string()),
                (TokenKind::Keyword, "end".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&lua, "goto"),
            vec![(TokenKind::Keyword, "goto".to_string())]
        );
        assert_eq!(
            tokens_of(&lua, "::label"),
            vec![
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Operator, ":".to_string()),
                (TokenKind::Identifier, "label".to_string()),
            ]
        );
    }

    #[test]
    fn lua_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let lua = table.lexer("lua").expect("lua styles");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::CommentLine, "COMMENT LINE", 0x008000),
            (TokenKind::CommentDoc, "COMMENT DOC", 0x008080),
            (TokenKind::LiteralString, "LITERAL STRING", 0x95004A),
            (TokenKind::Preprocessor, "PREPROCESSOR", 0x804000),
            (TokenKind::Keyword, "INSTRUCTION WORD", 0x0000FF),
            (TokenKind::Number, "NUMBER", 0xFF8000),
            (TokenKind::String, "STRING", 0x808080),
            (TokenKind::Char, "CHARACTER", 0x808080),
            (TokenKind::Operator, "OPERATOR", 0x000080),
            (TokenKind::Keyword2, "FUNC1", 0x0080C0),
            (TokenKind::Type, "FUNC2", 0x8000FF),
            (TokenKind::Type2, "FUNC3", 0x0000A0),
            (TokenKind::Type3, "USER KEYWORDS 1", 0x0000A0),
            (TokenKind::Type4, "USER KEYWORDS 2", 0x0000A0),
            (TokenKind::Type5, "USER KEYWORDS 3", 0x0000A0),
            (TokenKind::Type6, "USER KEYWORDS 4", 0x0000A0),
            (TokenKind::Substyle(1), "USER KEYWORDS 5", 0x000000),
            (TokenKind::Substyle(2), "USER KEYWORDS 6", 0x000000),
            (TokenKind::Substyle(3), "USER KEYWORDS 7", 0x000000),
            (TokenKind::Substyle(4), "USER KEYWORDS 8", 0x000000),
            (TokenKind::Identifier, "IDENTIFIER", 0x000000),
            (TokenKind::Label, "LABEL", 0x808000),
        ] {
            let resolved = lua
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
        // The bundled lua table has no STRING EOL WordsStyle.
        assert!(lua.style_for_kind(TokenKind::StringEol).is_none());
    }

    #[test]
    fn lua_state_resets_for_embedded_markup() {
        let lua = lexer("lua");
        let (_, mut state) = lua.tokenize_line("--[[ open", LexState::default());
        assert!(state.in_block_comment);
        assert_eq!(state.in_long_bracket, 1);
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());

        let (_, mut state) = lua.tokenize_line("--- doc", LexState::default());
        assert!(state.lua_doc_comment);
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());

        let line = "\"open\\";
        let (_, mut state) = lua.tokenize_line(line, LexState::default());
        assert_eq!(state.in_string, Some('"'));
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());

        let line = r#""a\z "#;
        let (_, mut state) = lua.tokenize_line(line, LexState::default());
        assert!(state.lua_string_ws);
        state.reset_embedded_code_state();
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn erlang_comments_and_documentation() {
        let erlang = lexer("erlang");
        assert_eq!(
            lexer_kind(Language::from_name("erlang")),
            Some(LexerKind::Erlang)
        );
        assert_eq!(
            tokens_of(&erlang, "% note"),
            vec![(TokenKind::Comment, "% note".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "%% function"),
            vec![(TokenKind::CommentFunction, "%% function".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "%%% module"),
            vec![(TokenKind::CommentModule, "%%% module".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "%%%% module"),
            vec![(TokenKind::CommentModule, "%%%% module".to_string())]
        );
        // `type3` documentation helpers appear in `%%` / `%%%` comments.
        assert_eq!(
            tokens_of(&erlang, "%% @author name"),
            vec![
                (TokenKind::CommentFunction, "%% ".to_string()),
                (TokenKind::Type3, "@author".to_string()),
                (TokenKind::CommentFunction, " name".to_string()),
            ]
        );
        // `{@macro ...}` spans the argument up to `}`, using `type4`.
        assert_eq!(
            tokens_of(&erlang, "%%% {@link foo}"),
            vec![
                (TokenKind::CommentModule, "%%% {".to_string()),
                (TokenKind::Type4, "@link foo".to_string()),
                (TokenKind::CommentModule, "}".to_string()),
            ]
        );
        // Single-% comments and unknown words stay in the plain comment style.
        assert_eq!(
            tokens_of(&erlang, "% @author"),
            vec![(TokenKind::Comment, "% @author".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "%% @bogus"),
            vec![(TokenKind::CommentFunction, "%% @bogus".to_string())]
        );
    }

    #[test]
    fn erlang_strings_characters_and_quoted_names() {
        let erlang = lexer("erlang");
        assert_eq!(
            tokens_of(&erlang, r#""hello""#),
            vec![(TokenKind::String, r#""hello""#.to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, r#""a\"b""#),
            vec![(TokenKind::String, r#""a\"b""#.to_string())]
        );
        // A doubled backslash before the closing quote is an escaped
        // backslash, not an escaped quote.
        let closed = r#""C:\\""#;
        let (tokens, state) = erlang.tokenize_line(closed, LexState::default());
        assert_eq!(
            token_texts(closed, &tokens),
            vec![(TokenKind::String, closed.to_string())]
        );
        assert_eq!(state.erlang_quote, None);
        assert_eq!(
            tokens_of(&erlang, r#"'C:\\'"#),
            vec![(TokenKind::AtomQuoted, r#"'C:\\'"#.to_string())]
        );
        // `$c`, `$\n` and `$\\` include the escaped character.
        assert_eq!(
            tokens_of(&erlang, "$a"),
            vec![(TokenKind::Char, "$a".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, r"$\n"),
            vec![(TokenKind::Char, r"$\n".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, r"$\\"),
            vec![(TokenKind::Char, r"$\\".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "$"),
            vec![(TokenKind::Char, "$".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "'quoted atom'"),
            vec![(TokenKind::AtomQuoted, "'quoted atom'".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, r"'it\'s'"),
            vec![(TokenKind::AtomQuoted, r"'it\'s'".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "node@host"),
            vec![(TokenKind::NodeName, "node@host".to_string())]
        );
        // A quoted atom containing `@` switches to NODE NAME QUOTED upstream.
        assert_eq!(
            tokens_of(&erlang, "'node@host'"),
            vec![(TokenKind::NodeNameQuoted, "'node@host'".to_string())]
        );
    }

    #[test]
    fn erlang_numbers_with_radix_float_and_exponent() {
        let erlang = lexer("erlang");
        for (line, text) in [
            ("42", "42"),
            ("3.14", "3.14"),
            ("16#FF", "16#FF"),
            ("16#ff", "16#ff"),
            ("2#1010", "2#1010"),
            ("36#Z", "36#Z"),
            ("-42", "-42"),
            ("+7", "+7"),
            ("-16#FF", "-16#FF"),
            ("1.0e-3", "1.0e-3"),
            ("1E3", "1E3"),
        ] {
            assert_eq!(
                tokens_of(&erlang, line),
                vec![(TokenKind::Number, text.to_string())],
                "{line}"
            );
        }
        // An invalid digit ends the number and restarts normal lexing.
        assert_eq!(
            tokens_of(&erlang, "16#FG"),
            vec![
                (TokenKind::Error, "16#F".to_string()),
                (TokenKind::Variable, "G".to_string()),
            ]
        );
        // Invalid bases and incomplete exponents produce error spans.
        assert_eq!(
            tokens_of(&erlang, "1#"),
            vec![
                (TokenKind::Error, "1".to_string()),
                (TokenKind::Error, "#".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "2#"),
            vec![(TokenKind::Error, "2#".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "16#"),
            vec![(TokenKind::Error, "16#".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "1e"),
            vec![(TokenKind::Error, "1e".to_string())]
        );
        // A numeric prefix stops before an atom.
        assert_eq!(
            tokens_of(&erlang, "123abc"),
            vec![
                (TokenKind::Number, "123".to_string()),
                (TokenKind::Atom, "abc".to_string()),
            ]
        );
    }

    #[test]
    fn erlang_atoms_variables_keywords_and_function_names() {
        let erlang = lexer("erlang");
        assert_eq!(
            tokens_of(&erlang, "foo"),
            vec![(TokenKind::Atom, "foo".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "fooBar"),
            vec![(TokenKind::Atom, "fooBar".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "Foo"),
            vec![(TokenKind::Variable, "Foo".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "_"),
            vec![(TokenKind::Variable, "_".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "_foo"),
            vec![(TokenKind::Variable, "_foo".to_string())]
        );
        // Reserved words are lowercase; uppercase starts a variable.
        assert_eq!(
            tokens_of(&erlang, "case"),
            vec![(TokenKind::Keyword, "case".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "fun end"),
            vec![
                (TokenKind::Keyword, "fun".to_string()),
                (TokenKind::Keyword, "end".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "CASE"),
            vec![(TokenKind::Variable, "CASE".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "length(X)"),
            vec![
                (TokenKind::Keyword2, "length".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Variable, "X".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "lists:map(X, Y)"),
            vec![
                (TokenKind::ModuleName, "lists:".to_string()),
                (TokenKind::FunctionName, "map".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Variable, "X".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Variable, "Y".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "erlang:abs(X)"),
            vec![
                (TokenKind::ModuleName, "erlang:".to_string()),
                (TokenKind::Keyword2, "abs".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Variable, "X".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "foo/1"),
            vec![
                (TokenKind::FunctionName, "foo".to_string()),
                (TokenKind::Operator, "/".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "foo()"),
            vec![
                (TokenKind::FunctionName, "foo".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
    }

    #[test]
    fn erlang_macros_records_and_errors() {
        let erlang = lexer("erlang");
        assert_eq!(
            tokens_of(&erlang, "?MACRO"),
            vec![(TokenKind::Macro, "?MACRO".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "?macro_1"),
            vec![(TokenKind::Macro, "?macro_1".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "?'quoted macro'"),
            vec![(TokenKind::MacroQuoted, "?'quoted macro'".to_string())]
        );
        // The first `?` is UNKNOWN/ERROR, the second starts the macro.
        assert_eq!(
            tokens_of(&erlang, "??ARG"),
            vec![
                (TokenKind::Error, "?".to_string()),
                (TokenKind::Macro, "?ARG".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "?1"),
            vec![
                (TokenKind::Error, "?".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "#rec"),
            vec![(TokenKind::Record, "#rec".to_string())]
        );
        assert_eq!(
            tokens_of(&erlang, "#'rec name'"),
            vec![(TokenKind::RecordQuoted, "#'rec name'".to_string())]
        );
        // `#` only starts a record before a lowercase letter or quote.
        assert_eq!(
            tokens_of(&erlang, "#1"),
            vec![
                (TokenKind::Error, "#".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "#Name"),
            vec![
                (TokenKind::Error, "#".to_string()),
                (TokenKind::Variable, "Name".to_string()),
            ]
        );
    }

    #[test]
    fn erlang_directives_and_operators() {
        let erlang = lexer("erlang");
        assert_eq!(
            tokens_of(&erlang, "-module(foo)."),
            vec![
                (TokenKind::Type2, "-module".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Atom, "foo".to_string()),
                (TokenKind::Operator, ")".to_string()),
                (TokenKind::Operator, ".".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "-define(X, 1)."),
            vec![
                (TokenKind::Type, "-define".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Variable, "X".to_string()),
                (TokenKind::Operator, ",".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ")".to_string()),
                (TokenKind::Operator, ".".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "-export([foo/1])."),
            vec![
                (TokenKind::Type2, "-export".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Operator, "[".to_string()),
                (TokenKind::FunctionName, "foo".to_string()),
                (TokenKind::Operator, "/".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "]".to_string()),
                (TokenKind::Operator, ")".to_string()),
                (TokenKind::Operator, ".".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "-ifdef(DEBUG)."),
            vec![
                (TokenKind::Type, "-ifdef".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::Variable, "DEBUG".to_string()),
                (TokenKind::Operator, ")".to_string()),
                (TokenKind::Operator, ".".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&erlang, "X = Y + 1."),
            vec![
                (TokenKind::Variable, "X".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Variable, "Y".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, ".".to_string()),
            ]
        );
        // A leading `.` joins `*`, `/`, `\`, `^` and `'` into one operator.
        assert_eq!(
            tokens_of(&erlang, "a .* b"),
            vec![
                (TokenKind::Atom, "a".to_string()),
                (TokenKind::Operator, ".*".to_string()),
                (TokenKind::Atom, "b".to_string()),
            ]
        );
    }

    #[test]
    fn erlang_multiline_state_and_unterminated_literals() {
        let erlang = lexer("erlang");
        let (tokens, state) = erlang.tokenize_line("\"line1", LexState::default());
        assert_eq!(
            token_texts("\"line1", &tokens),
            vec![(TokenKind::String, "\"line1".to_string())]
        );
        assert_eq!(state.erlang_quote, Some(ErlangQuoteState::String));

        // Blank lines keep the open string state.
        let (tokens, state) = erlang.tokenize_line("", state);
        assert!(tokens.is_empty());
        assert_eq!(state.erlang_quote, Some(ErlangQuoteState::String));

        let (tokens, state) = erlang.tokenize_line("line2\" x", state);
        assert_eq!(
            token_texts("line2\" x", &tokens),
            vec![
                (TokenKind::String, "line2\"".to_string()),
                (TokenKind::Atom, "x".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        // Quoted atoms, macros and records carry across lines too.
        let (tokens, state) = erlang.tokenize_line("'open", LexState::default());
        assert_eq!(
            token_texts("'open", &tokens),
            vec![(TokenKind::AtomQuoted, "'open".to_string())]
        );
        assert_eq!(state.erlang_quote, Some(ErlangQuoteState::Atom));
        let (tokens, state) = erlang.tokenize_line("close' ok", state);
        assert_eq!(
            token_texts("close' ok", &tokens),
            vec![
                (TokenKind::AtomQuoted, "close'".to_string()),
                (TokenKind::Atom, "ok".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        let (tokens, state) = erlang.tokenize_line("?'open", LexState::default());
        assert_eq!(
            token_texts("?'open", &tokens),
            vec![(TokenKind::MacroQuoted, "?'open".to_string())]
        );
        assert_eq!(state.erlang_quote, Some(ErlangQuoteState::Macro));

        let (tokens, state) = erlang.tokenize_line("#'open", LexState::default());
        assert_eq!(
            token_texts("#'open", &tokens),
            vec![(TokenKind::RecordQuoted, "#'open".to_string())]
        );
        assert_eq!(state.erlang_quote, Some(ErlangQuoteState::Record));
    }

    #[test]
    fn erlang_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let erlang = table.lexer("erlang").expect("erlang styles");
        for (kind, name, color) in [
            (TokenKind::Comment, "DEFAULT COMMENT", 0xD00000),
            (TokenKind::CommentFunction, "FUNCTION COMMENT", 0x3F5FBF),
            (TokenKind::CommentModule, "MODULE COMMENT", 0x3F5FBF),
            (
                TokenKind::Type3,
                "DOCUMENTATION HELPER IN COMMENT",
                0x3F5FBF,
            ),
            (TokenKind::Type4, "DOCUMENTATION MACRO IN COMMENT", 0x3F5FBF),
            (TokenKind::Variable, "VARIABLE", 0x7F0000),
            (TokenKind::Number, "NUMBER", 0x007F00),
            (TokenKind::String, "STRING", 0xFF901E),
            (TokenKind::Char, "CHARACTER", 0x007F00),
            (TokenKind::Macro, "MACRO", 0x7F007F),
            (TokenKind::MacroQuoted, "MACRO QUOTED", 0x7F007F),
            (TokenKind::Record, "RECORD", 0x7F7F00),
            (TokenKind::RecordQuoted, "RECORD QUOTED", 0x7F7F00),
            (TokenKind::Atom, "ATOM", 0x7F7F00),
            (TokenKind::AtomQuoted, "ATOM QUOTED", 0x7F7F00),
            (TokenKind::NodeName, "NODE NAME", 0x007F7F),
            (TokenKind::NodeNameQuoted, "NODE NAME QUOTED", 0x007F7F),
            (TokenKind::Keyword, "RESERVED WORDS", 0x00007F),
            (TokenKind::Keyword2, "BUILT-IN FUNCTIONS", 0x0000FF),
            (TokenKind::FunctionName, "FUNCTION NAME", 0x00007F),
            (TokenKind::ModuleName, "MODULE NAME", 0x00CCCC),
            (TokenKind::Type, "PREPROCESSOR", 0x007F7F),
            (TokenKind::Type2, "MODULE ATTRIBUTES", 0x007F7F),
            (TokenKind::Operator, "OPERATORS", 0x000000),
            (TokenKind::Error, "UNKNOWN: ERROR", 0x000000),
        ] {
            let resolved = erlang
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn erlang_state_resets_for_embedded_markup() {
        let mut state = LexState {
            erlang_quote: Some(ErlangQuoteState::Record),
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert_eq!(state.erlang_quote, None);
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn vhdl_comments() {
        let vhdl = lexer("vhdl");
        assert_eq!(
            lexer_kind(Language::from_name("vhdl")),
            Some(LexerKind::Vhdl)
        );
        assert_eq!(
            tokens_of(&vhdl, "-- note"),
            vec![(TokenKind::Comment, "-- note".to_string())]
        );
        assert_eq!(
            tokens_of(&vhdl, "  --! bang"),
            vec![(TokenKind::CommentLineBang, "--! bang".to_string())]
        );
        assert_eq!(
            tokens_of(&vhdl, "signal -- trailing"),
            vec![
                (TokenKind::Keyword, "signal".to_string()),
                (TokenKind::Comment, "-- trailing".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vhdl, "a /* block */ b"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::CommentBlock, "/* block */".to_string()),
                (TokenKind::Identifier, "b".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vhdl, "/**/x"),
            vec![
                (TokenKind::CommentBlock, "/**/".to_string()),
                (TokenKind::Identifier, "x".to_string()),
            ]
        );
    }

    #[test]
    fn vhdl_strings_characters_and_identifiers() {
        let vhdl = lexer("vhdl");
        for line in [r#""hello""#, r#""a""b""#, r#""""#] {
            assert_eq!(
                tokens_of(&vhdl, line),
                vec![(TokenKind::String, line.to_string())],
                "{line}"
            );
        }
        assert_eq!(
            tokens_of(&vhdl, r#""a" "b""#),
            vec![
                (TokenKind::String, r#""a""#.to_string()),
                (TokenKind::String, r#""b""#.to_string()),
            ]
        );
        for line in ["'x'", "'0'", "'('"] {
            assert_eq!(
                tokens_of(&vhdl, line),
                vec![(TokenKind::String, line.to_string())],
                "{line}"
            );
        }
        assert_eq!(
            tokens_of(&vhdl, "\"unterminated"),
            vec![(TokenKind::StringEol, "\"unterminated".to_string())]
        );
        // An attribute tick is left unstyled and the attribute word comes
        // from `type1`.
        assert_eq!(
            tokens_of(&vhdl, "sig'event"),
            vec![
                (TokenKind::Identifier, "sig".to_string()),
                (TokenKind::Type, "event".to_string()),
            ]
        );
        // Ambiguous `'('x')`: the first tick stays a tick and `'x'` is a
        // character literal.
        assert_eq!(
            tokens_of(&vhdl, "foo'('x')"),
            vec![
                (TokenKind::Identifier, "foo".to_string()),
                (TokenKind::Operator, "(".to_string()),
                (TokenKind::String, "'x'".to_string()),
                (TokenKind::Operator, ")".to_string()),
            ]
        );
        // Extended identifiers keep everything up to `\` or line end.
        assert_eq!(
            tokens_of(&vhdl, r"\my id\"),
            vec![(TokenKind::Identifier, r"\my id\".to_string())]
        );
        assert_eq!(
            tokens_of(&vhdl, r"\open"),
            vec![(TokenKind::Identifier, r"\open".to_string())]
        );
        assert_eq!(
            tokens_of(&vhdl, "my_sig_1"),
            vec![(TokenKind::Identifier, "my_sig_1".to_string())]
        );
    }

    #[test]
    fn vhdl_numbers() {
        let vhdl = lexer("vhdl");
        for line in [
            "42", "3.14", ".5", "16#FF#", "16#ff#", "2#1010#", "1.0e-3", "1E+5",
        ] {
            assert_eq!(
                tokens_of(&vhdl, line),
                vec![(TokenKind::Number, line.to_string())],
                "{line}"
            );
        }
        // A based literal does not absorb a following signed exponent-like
        // `+1`.
        assert_eq!(
            tokens_of(&vhdl, "16#FE+1"),
            vec![
                (TokenKind::Number, "16#FE".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "1".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vhdl, "1+2"),
            vec![
                (TokenKind::Number, "1".to_string()),
                (TokenKind::Operator, "+".to_string()),
                (TokenKind::Number, "2".to_string()),
            ]
        );
    }

    #[test]
    fn vhdl_keywords_operators_and_external_names() {
        let vhdl = lexer("vhdl");
        assert_eq!(
            tokens_of(&vhdl, "signal SIGNAL and AND"),
            vec![
                (TokenKind::Keyword, "signal".to_string()),
                (TokenKind::Keyword, "SIGNAL".to_string()),
                (TokenKind::Keyword2, "and".to_string()),
                (TokenKind::Keyword2, "AND".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vhdl, "event rising_edge ieee std_logic boolean"),
            vec![
                (TokenKind::Type, "event".to_string()),
                (TokenKind::Type2, "rising_edge".to_string()),
                (TokenKind::Type3, "ieee".to_string()),
                (TokenKind::Type4, "std_logic".to_string()),
                (TokenKind::Type4, "boolean".to_string()),
            ]
        );
        assert_eq!(
            tokens_of(&vhdl, "a <= b;"),
            vec![
                (TokenKind::Identifier, "a".to_string()),
                (TokenKind::Operator, "<".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Identifier, "b".to_string()),
                (TokenKind::Operator, ";".to_string()),
            ]
        );
        // Upstream styles `?` and `<<...>>` as operator characters.
        assert_eq!(
            tokens_of(&vhdl, "? <<signal .x>>"),
            vec![
                (TokenKind::Operator, "?".to_string()),
                (TokenKind::Operator, "<".to_string()),
                (TokenKind::Operator, "<".to_string()),
                (TokenKind::Keyword, "signal".to_string()),
                (TokenKind::Operator, ".".to_string()),
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::Operator, ">".to_string()),
                (TokenKind::Operator, ">".to_string()),
            ]
        );
        assert_eq!(tokens_of(&vhdl, "$ @ # `"), Vec::new());
    }

    #[test]
    fn vhdl_multiline_block_comments_and_unterminated_input() {
        let vhdl = lexer("vhdl");
        let (tokens, state) = vhdl.tokenize_line("x /* open", LexState::default());
        assert_eq!(
            token_texts("x /* open", &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::CommentBlock, "/* open".to_string()),
            ]
        );
        assert!(state.vhdl_block_comment);

        let (tokens, state) = vhdl.tokenize_line("", state);
        assert!(tokens.is_empty());
        assert!(state.vhdl_block_comment);

        let (tokens, state) = vhdl.tokenize_line("still comment", state);
        assert_eq!(
            token_texts("still comment", &tokens),
            vec![(TokenKind::CommentBlock, "still comment".to_string())]
        );
        assert!(state.vhdl_block_comment);

        let (tokens, state) = vhdl.tokenize_line("close */ signal", state);
        assert_eq!(
            token_texts("close */ signal", &tokens),
            vec![
                (TokenKind::CommentBlock, "close */".to_string()),
                (TokenKind::Keyword, "signal".to_string()),
            ]
        );
        assert!(!state.vhdl_block_comment);

        // Strings do not carry across lines; an unterminated string ends as
        // `STRING EOL` and resets the state.
        let (tokens, state) = vhdl.tokenize_line("x \"open", LexState::default());
        assert_eq!(
            token_texts("x \"open", &tokens),
            vec![
                (TokenKind::Identifier, "x".to_string()),
                (TokenKind::StringEol, "\"open".to_string()),
            ]
        );
        assert_eq!(state, LexState::default());

        let (tokens, state) = vhdl.tokenize_line("/* open", LexState::default());
        assert_eq!(
            token_texts("/* open", &tokens),
            vec![(TokenKind::CommentBlock, "/* open".to_string())]
        );
        assert!(state.vhdl_block_comment);
    }

    #[test]
    fn vhdl_styles_resolve() {
        let table = crate::style::StyleTable::embedded();
        let vhdl = table.lexer("vhdl").expect("vhdl styles");
        for (kind, name, color) in [
            (TokenKind::Comment, "COMMENT", 0x008000),
            (TokenKind::CommentLineBang, "COMMENT LINE BANG", 0x008080),
            (TokenKind::CommentBlock, "COMMENT BLOCK", 0x008000),
            (TokenKind::Number, "NUMBER", 0xFF8000),
            (TokenKind::String, "STRING", 0x808080),
            (TokenKind::StringEol, "STRING EOL", 0x808080),
            (TokenKind::Operator, "OPERATOR", 0x000080),
            (TokenKind::Identifier, "IDENTIFIER", 0x000000),
            (TokenKind::Keyword, "INSTRUCTION", 0x0000FF),
            (TokenKind::Keyword2, "STD OPERATOR", 0x0080C0),
            (TokenKind::Type, "ATTRIBUTE", 0x8080FF),
            (TokenKind::Type2, "STD FUNCTION", 0x0080FF),
            (TokenKind::Type3, "STD PACKAGE", 0x800000),
            (TokenKind::Type4, "STD TYPE", 0x8000FF),
            (TokenKind::Type5, "USER DEFINE", 0xB5E71F),
        ] {
            let resolved = vhdl
                .style_for_kind(kind)
                .unwrap_or_else(|| panic!("style for {kind:?}"));
            assert_eq!(resolved.name, name, "{kind:?}");
            assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
        }
    }

    #[test]
    fn vhdl_state_resets_for_embedded_markup() {
        let mut state = LexState {
            vhdl_block_comment: true,
            ..LexState::default()
        };
        state.reset_embedded_code_state();
        assert!(!state.vhdl_block_comment);
        assert_eq!(state, LexState::default());
    }

    #[test]
    fn comment_syntax_drives_lexer_family() {
        // Languages whose tokenizer is picked from their comment syntax.
        for name in [
            "cpp",
            "c",
            "java",
            "javascript",
            "json",
            "rust",
            "go",
            "css",
            "typescript",
            "swift",
            "python",
            "bash",
            "yaml",
            "toml",
            "ini",
            "makefile",
            "batch",
            "cmake",
            "diff",
            "ruby",
            "perl",
            "r",
            "tex",
            "erlang",
            "matlab",
            "fortran",
            "lisp",
            "powershell",
            "sql",
            "haskell",
            "pascal",
            "xml",
            "html",
            "php",
            "objc",
            "actionscript",
            "vb",
            "ada",
            "asm",
            "coffeescript",
            "scheme",
            "d",
            "vhdl",
        ] {
            let language = Language::from_name(name);
            assert!(
                Lexer::for_language(language).is_some(),
                "{name} (model={}) should have a lexer",
                language.name()
            );
        }
    }

    #[test]
    fn sql_comments_and_pascal_block() {
        let sql = Lexer::for_language(Language::from_name("sql")).unwrap();
        let (tokens, _) = sql.tokenize_line("SELECT 1 -- note", LexState::default());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::CommentLine));
        let (tokens, _) = sql.tokenize_line("a /* b */ c", LexState::default());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment));

        let pascal = Lexer::for_language(Language::from_name("pascal")).unwrap();
        let (tokens, _) = pascal.tokenize_line("x := 1 { note } y", LexState::default());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment));

        let tex = Lexer::for_language(Language::from_name("tex")).unwrap();
        let (tokens, _) = tex.tokenize_line("\\section{a} % note", LexState::default());
        assert!(tokens.iter().any(|t| t.kind == TokenKind::CommentLine));
    }

    #[test]
    fn tokens_resolve_to_style_colors() {
        // End-to-end: a token kind picks a WordsStyle and its colour.
        let lexer = lexer("cpp");
        let styles = crate::style::StyleTable::embedded();
        let cpp = styles.lexer("cpp").unwrap();
        let color = |line: &str| {
            let (tokens, _) = lexer.tokenize_line(line, LexState::default());
            let kind = tokens[0].kind;
            cpp.first_of(kind.style_names())
                .and_then(|s| s.fg_color)
                .unwrap()
        };
        assert_eq!(color("// c"), 0x008000); // COMMENT LINE (green)
        assert_eq!(color("42"), 0xFF8000); // NUMBER (orange)
        assert_eq!(color("\"s\""), 0x808080); // STRING (grey)
    }
}
