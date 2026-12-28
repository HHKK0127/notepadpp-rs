//! Function signature information for parameter hints.
//!
//! Upstream Notepad++ gets parameter calltips from the per-language API XML
//! files installed under `autoCompletion/` (parsed by
//! `PowerEditor/src/ScintillaComponent/FunctionCallTip.cpp`). This module
//! parses that XML format and also provides a lightweight fallback that
//! extracts signatures from the current document for languages/UDLs without
//! an API file.

use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use regex::Regex;

use crate::language::Language;

/// Function-call parsing environment from an API XML `<Environment>` tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiEnvironment {
    pub ignore_case: bool,
    pub start: char,
    pub stop: char,
    pub param: char,
    pub terminal: char,
    pub additional_word_chars: String,
}

impl Default for ApiEnvironment {
    fn default() -> Self {
        Self {
            ignore_case: true,
            start: '(',
            stop: ')',
            param: ',',
            terminal: ';',
            additional_word_chars: String::new(),
        }
    }
}

/// One overload of a function (an `<Overload>` element in API XML).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionOverload {
    pub ret_val: String,
    pub params: Vec<String>,
    pub description: String,
}

/// One function with its overloads (`<KeyWord func="yes">`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionSignature {
    pub name: String,
    pub overloads: Vec<FunctionOverload>,
}

/// Parsed language auto-completion API file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiFile {
    pub environment: ApiEnvironment,
    pub functions: Vec<FunctionSignature>,
}

impl ApiFile {
    /// Find a function's overloads, respecting `ignoreCase`.
    pub fn overloads_for(&self, name: &str) -> Option<&[FunctionOverload]> {
        find_signature(&self.functions, name, self.environment.ignore_case)
            .map(|signature| signature.overloads.as_slice())
    }
}

/// Find a function signature by name.
pub fn find_signature<'a>(
    functions: &'a [FunctionSignature],
    name: &str,
    ignore_case: bool,
) -> Option<&'a FunctionSignature> {
    functions.iter().find(|signature| {
        if ignore_case {
            signature.name.eq_ignore_ascii_case(name)
        } else {
            signature.name == name
        }
    })
}

fn attr_value(element: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    element.attributes().flatten().find_map(|attr| {
        if attr.key.as_ref() != key {
            return None;
        }
        let raw = String::from_utf8_lossy(&attr.value);
        let value = quick_xml::escape::unescape(&raw)
            .map(|value| value.into_owned())
            .unwrap_or_else(|_| raw.into_owned());
        Some(value)
    })
}

fn parse_environment(element: &BytesStart<'_>, environment: &mut ApiEnvironment) {
    if let Some(value) = attr_value(element, b"ignoreCase") {
        environment.ignore_case = value != "no";
    }
    if let Some(value) = attr_value(element, b"startFunc")
        && let Some(ch) = value.chars().next()
    {
        environment.start = ch;
    }
    if let Some(value) = attr_value(element, b"stopFunc")
        && let Some(ch) = value.chars().next()
    {
        environment.stop = ch;
    }
    if let Some(value) = attr_value(element, b"paramSeparator")
        && let Some(ch) = value.chars().next()
    {
        environment.param = ch;
    }
    if let Some(value) = attr_value(element, b"terminal")
        && let Some(ch) = value.chars().next()
    {
        environment.terminal = ch;
    }
    if let Some(value) = attr_value(element, b"additionalWordChar") {
        environment.additional_word_chars = value;
    }
}

/// Parse the Notepad++ `autoCompletion/<lang>.xml` API format.
///
/// Requires the `<NotepadPlus><AutoComplete>` structure used by upstream so a
/// valid XML file of another kind is not mistaken for an API file.
pub fn parse_api_xml(xml: &str) -> Option<ApiFile> {
    let mut reader = Reader::from_str(xml);
    let mut file = ApiFile::default();
    let mut current_keyword: Option<(String, bool, Vec<FunctionOverload>)> = None;
    let mut current_overload: Option<FunctionOverload> = None;
    let mut depth = 0usize;
    let mut root_seen = false;
    let mut autocomplete_depth: Option<usize> = None;
    let mut saw_autocomplete = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                depth += 1;
                let name = element.local_name();
                let name = name.as_ref();
                if depth == 1 && name == b"NotepadPlus" {
                    root_seen = true;
                    continue;
                }
                if root_seen && autocomplete_depth.is_none() && name == b"AutoComplete" {
                    autocomplete_depth = Some(depth);
                    saw_autocomplete = true;
                    continue;
                }
                if autocomplete_depth.is_none() {
                    continue;
                }
                match name {
                    b"Environment" => parse_environment(&element, &mut file.environment),
                    b"KeyWord" => {
                        current_overload = None;
                        current_keyword = attr_value(&element, b"name").map(|name| {
                            let is_func = attr_value(&element, b"func").as_deref() == Some("yes");
                            (name, is_func, Vec::new())
                        });
                    }
                    b"Overload" => {
                        current_overload = None;
                        if let Some((_, true, _)) = &current_keyword
                            && let Some(ret_val) = attr_value(&element, b"retVal")
                        {
                            current_overload = Some(FunctionOverload {
                                ret_val,
                                params: Vec::new(),
                                description: attr_value(&element, b"descr").unwrap_or_default(),
                            });
                        }
                    }
                    b"Param" => {
                        if let Some(overload) = current_overload.as_mut()
                            && let Some(name) = attr_value(&element, b"name")
                        {
                            overload.params.push(name);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(element)) => {
                if !root_seen || autocomplete_depth.is_none() {
                    continue;
                }
                match element.local_name().as_ref() {
                    b"Environment" => parse_environment(&element, &mut file.environment),
                    b"Overload" => {
                        if let Some((_, true, overloads)) = current_keyword.as_mut()
                            && let Some(ret_val) = attr_value(&element, b"retVal")
                        {
                            overloads.push(FunctionOverload {
                                ret_val,
                                params: Vec::new(),
                                description: attr_value(&element, b"descr").unwrap_or_default(),
                            });
                        }
                    }
                    b"Param" => {
                        if let Some(overload) = current_overload.as_mut()
                            && let Some(name) = attr_value(&element, b"name")
                        {
                            overload.params.push(name);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(element)) => {
                let name = element.local_name();
                let name = name.as_ref();
                if autocomplete_depth.is_some() {
                    match name {
                        b"Overload" => {
                            if let Some(overload) = current_overload.take()
                                && let Some((_, true, overloads)) = current_keyword.as_mut()
                            {
                                overloads.push(overload);
                            }
                        }
                        b"KeyWord" => {
                            if let Some((name, is_func, overloads)) = current_keyword.take()
                                && is_func
                                && !overloads.is_empty()
                            {
                                file.functions.push(FunctionSignature { name, overloads });
                            }
                            current_overload = None;
                        }
                        _ => {}
                    }
                }
                if autocomplete_depth == Some(depth) && name == b"AutoComplete" {
                    autocomplete_depth = None;
                    current_keyword = None;
                    current_overload = None;
                }
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
    }
    if !root_seen || !saw_autocomplete {
        return None;
    }
    Some(file)
}

fn safe_api_stem(stem: &str) -> Option<&str> {
    let stem = stem.trim();
    if stem.is_empty()
        || stem.contains('/')
        || stem.contains('\\')
        || stem.contains("..")
        || stem == "."
    {
        return None;
    }
    Some(stem)
}

/// Load `<config_dir>/{autoCompletion,APIs}/<language>.xml`.
///
/// Candidate names follow the language model name (and its part before the
/// first dot for extension-named entries such as `javascript.js`), plus the
/// active UDL name. Explicit aliases cover upstream API filenames whose case
/// or spelling differs from the `langs.model.xml` name.
pub fn load_api_file(
    config_dir: &Path,
    language: Language,
    udl_name: Option<&str>,
) -> Option<ApiFile> {
    let mut candidates: Vec<String> = Vec::new();
    let push_candidate = |candidates: &mut Vec<String>, candidate: &str| {
        if let Some(stem) = safe_api_stem(candidate)
            && !candidates.iter().any(|existing| existing == stem)
        {
            candidates.push(stem.to_string());
        }
    };
    if let Some(name) = udl_name {
        push_candidate(&mut candidates, name);
    }
    let model = language.name();
    push_candidate(&mut candidates, model);
    if let Some((prefix, _)) = model.split_once('.') {
        push_candidate(&mut candidates, prefix);
    }
    match model {
        "baanc" => push_candidate(&mut candidates, "BaanC"),
        "coffeescript" => push_candidate(&mut candidates, "coffee"),
        _ => {}
    }
    if let Some(name) = udl_name {
        push_candidate(&mut candidates, &name.to_ascii_lowercase());
    }
    for directory in ["autoCompletion", "APIs"] {
        for name in &candidates {
            let path = config_dir.join(directory).join(format!("{name}.xml"));
            // API files are user-supplied; avoid loading an unbounded file.
            if fs::metadata(&path).is_ok_and(|meta| meta.len() > 8 * 1024 * 1024) {
                continue;
            }
            let Ok(text) = fs::read_to_string(path) else {
                continue;
            };
            if let Some(api) = parse_api_xml(&text)
                && !api.functions.is_empty()
            {
                return Some(api);
            }
        }
    }
    None
}

/// Default call syntax for a language when no API XML file is available.
///
/// Mirrors upstream `AutoCompletion::setLanguage` defaults and the
/// `<Environment>` declarations in the shipped API files that provide function
/// signatures (autoit, c, cobol, cpp, cs, gdscript, go, lua, perl, php,
/// python, rust, sql). Pascal uses `;` as the parameter separator for the
/// document extraction fallback.
pub fn default_environment_for(language: Language) -> ApiEnvironment {
    let mut env = ApiEnvironment::default();
    match language.name() {
        "python" | "python.py" => {
            env.ignore_case = false;
            env.additional_word_chars = ".".to_string();
        }
        "lua" => {
            env.ignore_case = false;
            env.additional_word_chars = ".:".to_string();
        }
        "cs" | "gdscript" => {
            env.ignore_case = false;
            env.additional_word_chars = ".".to_string();
        }
        "autoit" => env.additional_word_chars = "@".to_string(),
        "cobol" => env.additional_word_chars = "-".to_string(),
        "pascal" => {
            env.ignore_case = false;
            env.param = ';';
            env.terminal = '.';
        }
        "go" => {}
        "php" | "vb" | "vbscript" | "visualbasic" | "sql" | "powershell" | "sas" => {
            env.ignore_case = true;
        }
        _ => match family_for(language) {
            Family::Python | Family::Lua => env.ignore_case = false,
            Family::Rust | Family::Ruby | Family::Kotlin | Family::Swift | Family::CLike => {
                env.ignore_case = false;
            }
            Family::JavaScript | Family::Go => env.ignore_case = false,
            Family::Vb | Family::Php => env.ignore_case = true,
            Family::Shell | Family::Pascal | Family::Generic => env.ignore_case = false,
        },
    }
    env
}

/// One rendered call-tip entry: signature text, highlighted parameter range
/// (byte offsets in `signature`), and optional description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallTipText {
    pub signature: String,
    pub highlight: Option<std::ops::Range<usize>>,
    pub description: String,
}

/// Format `retVal name(params)` with the active parameter highlighted.
pub fn format_call_tip(
    function_name: &str,
    overload: &FunctionOverload,
    env: &ApiEnvironment,
    param_index: usize,
) -> CallTipText {
    let mut signature = String::new();
    if !overload.ret_val.trim().is_empty() {
        signature.push_str(overload.ret_val.trim());
        signature.push(' ');
    }
    signature.push_str(function_name);
    signature.push(env.start);
    let mut highlight = None;
    for (index, param) in overload.params.iter().enumerate() {
        if index > 0 {
            signature.push(env.param);
            signature.push(' ');
        }
        let start = signature.len();
        signature.push_str(param);
        if index == param_index {
            highlight = Some(start..signature.len());
        }
    }
    signature.push(env.stop);
    CallTipText {
        signature,
        highlight,
        description: overload.description.trim().to_string(),
    }
}

/// One token used while locating the active function call.
#[derive(Debug)]
enum Token {
    Ident(String),
    Punct(char),
}

fn is_word_char(ch: char, env: &ApiEnvironment) -> bool {
    ch.is_alphanumeric() || ch == '_' || env.additional_word_chars.contains(ch)
}

fn tokenize_call_line(line_prefix: &str, env: &ApiEnvironment) -> Vec<Token> {
    let chars: Vec<char> = line_prefix.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '"' || ch == '\'' {
            // Skip string literal contents; an unterminated quote ends at the
            // caret like FunctionCallTip::skipStringLiteral.
            let quote = ch;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else if is_word_char(ch, env) {
            let start = i;
            i += 1;
            while i < chars.len() && is_word_char(chars[i], env) {
                i += 1;
            }
            tokens.push(Token::Ident(chars[start..i].iter().collect()));
        } else {
            tokens.push(Token::Punct(ch));
            i += 1;
        }
    }
    tokens
}

/// Locate the function call surrounding the caret on the current line and the
/// 0-based index of the parameter being edited.
pub fn call_context_at(line_prefix: &str, env: &ApiEnvironment) -> Option<(String, usize)> {
    if line_prefix.chars().count() < 2 {
        return None;
    }
    let tokens = tokenize_call_line(line_prefix, env);
    #[derive(Clone, Default)]
    struct Frame {
        last_ident: Option<String>,
        last_func: Option<String>,
        param: usize,
    }
    let mut current = Frame::default();
    let mut stack: Vec<Frame> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Ident(ident) => current.last_ident = Some(ident.clone()),
            Token::Punct(ch) if *ch == env.start => {
                stack.push(current.clone());
                let prev_is_ident = index > 0 && matches!(tokens[index - 1], Token::Ident(_));
                if prev_is_ident {
                    current.last_func = current.last_ident.clone();
                    current.param = 0;
                } else {
                    current.last_func = None;
                }
            }
            Token::Punct(ch) if *ch == env.param && current.last_func.is_some() => {
                current.param += 1;
            }
            Token::Punct(ch) if *ch == env.stop => {
                if let Some(previous) = stack.pop() {
                    current = previous;
                } else {
                    current = Frame::default();
                }
            }
            Token::Punct(ch) if *ch == env.terminal => {
                stack.clear();
                current = Frame::default();
            }
            Token::Punct(_) => {}
        }
    }
    if current.last_func.is_none() {
        while let Some(previous) = stack.pop() {
            if previous.last_func.is_some() {
                current = previous;
                break;
            }
        }
    }
    current.last_func.map(|function| (function, current.param))
}

/// Choose an overload that can hold `param_index`, preferring `current`.
pub fn choose_overload_index(
    overloads: &[FunctionOverload],
    param_index: usize,
    current: usize,
) -> usize {
    if overloads.is_empty() {
        return 0;
    }
    let fits = |index: usize| {
        overloads
            .get(index)
            .is_some_and(|overload| param_index < overload.params.len() + 1)
    };
    if fits(current) {
        current
    } else if let Some(index) = (0..overloads.len()).find(|index| fits(*index)) {
        index
    } else {
        current.min(overloads.len() - 1)
    }
}

/// Split a parameter list on top-level commas, respecting nested delimiters
/// and string literals.
pub fn split_params(text: &str) -> Vec<String> {
    split_params_with_separator(text, ',')
}

fn split_params_with_separator(text: &str, separator: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in text.chars() {
        if let Some(active) = quote {
            current.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => {
                quote = Some(ch);
                current.push(ch);
            }
            '(' | '[' | '{' | '<' => {
                depth += 1;
                current.push(ch);
            }
            ')' | ']' | '}' | '>' => {
                depth -= 1;
                current.push(ch);
            }
            _ if ch == separator && depth <= 0 => {
                let param = current.trim();
                if !param.is_empty() {
                    out.push(param.to_string());
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    let param = current.trim();
    if !param.is_empty() {
        out.push(param.to_string());
    }
    out
}

#[derive(Clone, Copy)]
enum Family {
    Python,
    Rust,
    Go,
    JavaScript,
    Php,
    Ruby,
    Lua,
    Shell,
    Pascal,
    Vb,
    Kotlin,
    Swift,
    CLike,
    Generic,
}

fn family_for(language: Language) -> Family {
    let name = language.name();
    match name {
        "python" | "python.py" => Family::Python,
        "rust" | "rust.rs" => Family::Rust,
        "go" | "go.go" => Family::Go,
        "javascript" | "javascript.js" | "typescript" | "typescript.ts" | "jscript" => {
            Family::JavaScript
        }
        "php" => Family::Php,
        "ruby" | "ruby.rb" => Family::Ruby,
        "lua" => Family::Lua,
        "bash" | "makefile" | "cmake" | "shell" | "sh" => Family::Shell,
        "pascal" => Family::Pascal,
        "vb" | "vbscript" | "visualbasic" => Family::Vb,
        "kotlin" => Family::Kotlin,
        "swift" => Family::Swift,
        "c" | "cpp" | "cs" | "java" | "d" | "objective-c" | "objc" | "scala" | "groovy" => {
            Family::CLike
        }
        _ => match language.lexer() {
            "python" => Family::Python,
            "rust" => Family::Rust,
            "go" => Family::Go,
            "javascript" | "typescript" => Family::JavaScript,
            "php" => Family::Php,
            "ruby" => Family::Ruby,
            "lua" => Family::Lua,
            "bash" | "makefile" => Family::Shell,
            "pascal" => Family::Pascal,
            "vb" => Family::Vb,
            "cpp" => Family::CLike,
            _ => Family::Generic,
        },
    }
}

fn is_control_keyword(token: &str) -> bool {
    matches!(
        token,
        "return"
            | "throw"
            | "new"
            | "delete"
            | "else"
            | "case"
            | "goto"
            | "if"
            | "for"
            | "while"
            | "switch"
            | "catch"
            | "do"
            | "sizeof"
            | "using"
            | "typedef"
            | "namespace"
            | "class"
            | "struct"
            | "enum"
            | "interface"
            | "function"
            | "await"
            | "yield"
            | "match"
            | "when"
    )
}

fn collapse_space(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn supports_block_comments(family: Family) -> bool {
    matches!(
        family,
        Family::CLike
            | Family::Rust
            | Family::Go
            | Family::JavaScript
            | Family::Php
            | Family::Kotlin
            | Family::Swift
            | Family::Pascal
    )
}

/// Strip line comments and block comments from one line, carrying the
/// multi-line block-comment state across calls.
fn strip_comments(line: &str, family: Family, in_block_comment: &mut bool) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if *in_block_comment {
            if ch == '*' && chars.get(i + 1) == Some(&'/') {
                *in_block_comment = false;
                if !out.is_empty() && !out.chars().last().is_some_and(char::is_whitespace) {
                    out.push(' ');
                }
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(active) = quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            i += 1;
            continue;
        }
        if matches!(family, Family::Python | Family::Ruby | Family::Shell) && ch == '#' {
            break;
        }
        if matches!(family, Family::Php) && ch == '#' && chars.get(i + 1) != Some(&'[') {
            break;
        }
        if matches!(family, Family::Lua) && ch == '-' && chars.get(i + 1) == Some(&'-') {
            break;
        }
        if matches!(family, Family::Vb) && ch == '\'' {
            break;
        }
        if supports_block_comments(family) && ch == '/' {
            if chars.get(i + 1) == Some(&'/') {
                break;
            }
            if chars.get(i + 1) == Some(&'*') {
                *in_block_comment = true;
                if !out.is_empty() && !out.chars().last().is_some_and(char::is_whitespace) {
                    out.push(' ');
                }
                i += 2;
                continue;
            }
        }
        if matches!(ch, '"' | '\'' | '`') {
            quote = Some(ch);
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Find the matching closing parenthesis for the `(` at `open_byte`.
///
/// Returns the inner parameter text and the byte offset just after the
/// closing `)`. String literals (including escaped quotes) are skipped so
/// commas/parentheses inside defaults do not end the parameter list.
fn balanced_params(line: &str, open_byte: usize) -> Option<(String, usize)> {
    if line.as_bytes().get(open_byte) != Some(&b'(') {
        return None;
    }
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (offset, ch) in line[open_byte..].char_indices() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' | '`' => quote = Some(ch),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let close = open_byte + offset;
                    return Some((line[open_byte + 1..close].to_string(), close + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// Match a family prefix regex ending in `(` and extract its name plus the
/// balanced parameter text (using `name_group`).
fn capture_signature_params(
    re: &Regex,
    line: &str,
    name_group: usize,
) -> Option<(String, String, usize)> {
    let caps = re.captures(line)?;
    let name = caps.get(name_group)?.as_str().trim().to_string();
    let open = caps.get(0)?.end().checked_sub(1)?;
    let (params, end) = balanced_params(line, open)?;
    Some((name, params, end))
}

fn c_like_tail(tail: &str) -> Option<String> {
    let mut rest = tail.trim_start();
    loop {
        let mut stripped = false;
        for keyword in ["const", "noexcept", "override", "final"] {
            if let Some(after) = rest.strip_prefix(keyword)
                && (after.is_empty()
                    || after.starts_with(|ch: char| {
                        ch.is_whitespace() || ch == '{' || ch == ';' || ch == '='
                    }))
            {
                rest = after.trim_start();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    if let Some(after) = rest.strip_prefix("->") {
        let cut = after
            .char_indices()
            .find(|(_, ch)| matches!(ch, '{' | ';'))
            .map(|(index, _)| index)
            .unwrap_or(after.len());
        return Some(collapse_space(after[..cut].trim()));
    }
    if rest.is_empty()
        || rest.starts_with('{')
        || rest.starts_with(';')
        || rest.starts_with('=')
        || rest.starts_with("//")
        || rest.starts_with("/*")
        || rest.starts_with("=>")
        || rest.starts_with("throws")
    {
        Some(String::new())
    } else {
        None
    }
}

fn js_return_type(tail: &str) -> String {
    let Some(rest) = tail.trim_start().strip_prefix(':') else {
        return String::new();
    };
    let cut = rest
        .char_indices()
        .find(|(_, ch)| matches!(ch, '{' | ';'))
        .map(|(index, _)| index)
        .or_else(|| rest.find("=>"))
        .unwrap_or(rest.len());
    collapse_space(rest[..cut].trim())
}

fn swallow_tail_ret(tail: &str, marker: &str, stops: &[char]) -> String {
    let Some(rest) = tail.trim_start().strip_prefix(marker) else {
        return String::new();
    };
    let cut = rest
        .char_indices()
        .find(|(_, ch)| stops.contains(ch))
        .map(|(index, _)| index)
        .unwrap_or(rest.len());
    collapse_space(rest[..cut].trim())
}

#[allow(clippy::type_complexity)]
fn extract_signature(line: &str, family: Family) -> Option<(String, String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    match family {
        Family::Python => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE
                .get_or_init(|| Regex::new(r"^\s*(?:async\s+)?def\s+([A-Za-z_]\w*)\s*\(").unwrap());
            let (name, params, end) = capture_signature_params(re, line, 1)?;
            let tail = &line[end..];
            let ret = swallow_tail_ret(tail, "->", &['{', ';', '\n', ':']);
            Some((name, ret, params))
        }
        Family::Rust => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r#"^\s*(?:(?:pub(?:\s*\([^)]*\))?|const|async|unsafe|extern(?:\s+"[^"]*")?)\s+)*fn\s+([A-Za-z_]\w*)\s*(?:<[^>\n]*>)?\s*\("#)
                    .unwrap()
            });
            let (name, params, end) = capture_signature_params(re, line, 1)?;
            let tail = &line[end..];
            let mut ret = swallow_tail_ret(tail, "->", &['{', ';', '\n']);
            if let Some(index) = ret.find(" where ") {
                ret.truncate(index);
            }
            Some((name, ret, params))
        }
        Family::Go => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"^\s*func\s+(?:\([^)]*\)\s*)?([A-Za-z_]\w*)\s*(?:\[[^\]\n]*\])?\s*\(")
                    .unwrap()
            });
            let (name, params, end) = capture_signature_params(re, line, 1)?;
            let ret = line[end..]
                .split('{')
                .next()
                .map(collapse_space)
                .unwrap_or_default();
            Some((name, ret, params))
        }
        Family::JavaScript => {
            static FN: OnceLock<Regex> = OnceLock::new();
            let fn_re = FN.get_or_init(|| {
                Regex::new(r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s*\*?\s*([A-Za-z_$][\w$]*)\s*(?:<[^>\n]*>)?\s*\(").unwrap()
            });
            if let Some((name, params, end)) = capture_signature_params(fn_re, line, 1) {
                let ret = js_return_type(&line[end..]);
                return Some((name, ret, params));
            }
            static ARROW: OnceLock<Regex> = OnceLock::new();
            let arrow = ARROW.get_or_init(|| {
                Regex::new(r"^\s*(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*(?::[^=\n]+)?=\s*(?:async\s+)?\(").unwrap()
            });
            if let Some((name, params, end)) = capture_signature_params(arrow, line, 1) {
                let tail = line[end..].trim_start();
                let (ret, after_ret) = if let Some(rest) = tail.strip_prefix(':') {
                    if let Some(index) = rest.find("=>") {
                        (collapse_space(rest[..index].trim()), &rest[index..])
                    } else {
                        (String::new(), "")
                    }
                } else {
                    (String::new(), tail)
                };
                if after_ret.starts_with("=>") {
                    return Some((name, ret, params));
                }
            }
            static SINGLE_ARROW: OnceLock<Regex> = OnceLock::new();
            let single_arrow = SINGLE_ARROW.get_or_init(|| {
                Regex::new(r"^\s*(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*(?::[^=\n]+)?=\s*(?:async\s+)?([A-Za-z_$][\w$]*)\s*(?::\s*([^=\n]+))?=>").unwrap()
            });
            if let Some(caps) = single_arrow.captures(line) {
                let name = caps.get(1)?.as_str().trim().to_string();
                let params = caps.get(2)?.as_str().trim().to_string();
                let ret = caps
                    .get(3)
                    .map(|m| collapse_space(m.as_str()))
                    .unwrap_or_default();
                return Some((name, ret, params));
            }
            static METHOD: OnceLock<Regex> = OnceLock::new();
            let method = METHOD.get_or_init(|| {
                Regex::new(r"^\s*(?:(?:public|private|protected|static|async|get|set|readonly|override|abstract)\s+)*([A-Za-z_$][\w$]*)\s*(?:<[^>\n]*>)?\s*\(").unwrap()
            });
            let (name, params, end) = capture_signature_params(method, line, 1)?;
            if is_control_keyword(&name) {
                return None;
            }
            let tail = &line[end..];
            if !tail.contains('{') {
                return None;
            }
            Some((name, js_return_type(tail), params))
        }
        Family::Php => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"^\s*(?:(?:public|private|protected|static|final|abstract)\s+)*function\s+&?\s*([A-Za-z_]\w*)\s*\(").unwrap()
            });
            let (name, params, end) = capture_signature_params(re, line, 1)?;
            let ret = swallow_tail_ret(&line[end..], ":", &['{', ';', '\n']);
            Some((name, ret, params))
        }
        Family::Ruby => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"^\s*def\s+(?:[A-Za-z_]\w*\.)?([A-Za-z_]\w*[!?=]?)\s*").unwrap()
            });
            let caps = re.captures(line)?;
            let name = caps.get(1)?.as_str().trim().to_string();
            let after_name = caps.get(0)?.end();
            let rest = &line[after_name..];
            if rest.starts_with('(') {
                let (params, _) = balanced_params(line, after_name)?;
                return Some((name, String::new(), params));
            }
            let tail = rest.trim();
            let params = if tail.starts_with('=') || tail.starts_with(';') {
                String::new()
            } else {
                tail.split('#').next().unwrap_or(tail).trim().to_string()
            };
            Some((name, String::new(), params))
        }
        Family::Lua => {
            static FUNC: OnceLock<Regex> = OnceLock::new();
            let func = FUNC.get_or_init(|| {
                Regex::new(r"^\s*(?:local\s+)?function\s+([A-Za-z_][\w.:]*)\s*\(").unwrap()
            });
            if let Some((name, params, _)) = capture_signature_params(func, line, 1) {
                return Some((name, String::new(), params));
            }
            static ASSIGN: OnceLock<Regex> = OnceLock::new();
            let assign = ASSIGN.get_or_init(|| {
                Regex::new(r"^\s*(?:local\s+)?([A-Za-z_][\w.:]*)\s*=\s*function\s*\(").unwrap()
            });
            let (name, params, _) = capture_signature_params(assign, line, 1)?;
            Some((name, String::new(), params))
        }
        Family::Shell => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"^\s*(?:function\s+([A-Za-z_][\w-]*)(?:\s*\(\s*\))?|([A-Za-z_][\w-]*)\s*\(\s*\))\s*(?:\{|$)").unwrap()
            });
            let caps = re.captures(line)?;
            let name = caps
                .get(1)
                .or_else(|| caps.get(2))?
                .as_str()
                .trim()
                .to_string();
            Some((name, String::new(), String::new()))
        }
        Family::Pascal => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"^\s*(?:class\s+)?(?:function|procedure)\s+([A-Za-z_]\w*)\s*").unwrap()
            });
            let caps = re.captures(line)?;
            let name = caps.get(1)?.as_str().trim().to_string();
            let after_name = caps.get(0)?.end();
            let rest = &line[after_name..];
            let (params, tail) = if rest.starts_with('(') {
                let (params, close_end) = balanced_params(line, after_name)?;
                (params, &line[close_end..])
            } else {
                (String::new(), rest)
            };
            let ret = swallow_tail_ret(tail, ":", &[';', '\n']);
            Some((name, ret, params))
        }
        Family::Vb => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"(?i)^\s*(?:(?:public|private|friend|protected|shared|static|overrides|overloads|async)\s+)*(?:sub|function)\s+([A-Za-z_]\w*)\s*").unwrap()
            });
            let caps = re.captures(line)?;
            let name = caps.get(1)?.as_str().trim().to_string();
            let after_name = caps.get(0)?.end();
            let rest = &line[after_name..];
            let (params, tail) = if rest.starts_with('(') {
                let (params, close_end) = balanced_params(line, after_name)?;
                (params, &line[close_end..])
            } else {
                (String::new(), rest)
            };
            static RET: OnceLock<Regex> = OnceLock::new();
            let ret_re = RET.get_or_init(|| Regex::new(r"(?i)^\s+as\s+([^\n]+)").unwrap());
            let ret = ret_re
                .captures(tail)
                .and_then(|caps| caps.get(1))
                .map(|m| collapse_space(m.as_str().split('\'').next().unwrap_or("")))
                .unwrap_or_default();
            Some((name, ret, params))
        }
        Family::Kotlin => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"^\s*(?:(?:public|private|protected|internal|override|open|suspend|inline|operator|infix|tailrec|external)\s+)*fun\s+(?:<[^>\n]*>\s*)?(?:[A-Za-z_]\w*\.)?([A-Za-z_]\w*)\s*\(").unwrap()
            });
            let (name, params, end) = capture_signature_params(re, line, 1)?;
            let ret = swallow_tail_ret(&line[end..], ":", &['{', ';', '\n', '=']);
            Some((name, ret, params))
        }
        Family::Swift => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"^\s*(?:(?:public|private|fileprivate|internal|open|static|class|override|mutating|nonmutating|final|convenience|required)\s+)*func\s+([A-Za-z_]\w*)\s*(?:<[^>\n]*>)?\s*\(").unwrap()
            });
            let (name, params, end) = capture_signature_params(re, line, 1)?;
            let ret = swallow_tail_ret(&line[end..], "->", &['{', ';', '\n']);
            Some((name, ret, params))
        }
        Family::CLike => {
            let first = trimmed
                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .next()
                .unwrap_or("");
            if is_control_keyword(first) {
                return None;
            }
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| {
                Regex::new(r"^\s*((?:[\w:<>,*&~\[\]?]+\s+)+)(?:[A-Za-z_~]\w*::)*([A-Za-z_~]\w*)\s*(?:<[^>\n]*>)?\s*\(").unwrap()
            });
            if let Some(caps) = re.captures(line) {
                let name = caps.get(2)?.as_str().trim().to_string();
                if is_control_keyword(&name) {
                    return None;
                }
                let ret_val = collapse_space(caps.get(1)?.as_str());
                let open = caps.get(0)?.end().checked_sub(1)?;
                let (params, end) = balanced_params(line, open)?;
                let ret = c_like_tail(&line[end..])?;
                let ret = if ret.is_empty() { ret_val } else { ret };
                return Some((name, ret, params));
            }
            // Constructors (`Foo(int a) {`, `explicit Foo(int a) : x(a) {`).
            static CTOR: OnceLock<Regex> = OnceLock::new();
            let ctor = CTOR.get_or_init(|| {
                Regex::new(r"^\s*(?:(?:explicit|inline|constexpr|public|private|protected|internal|static)\s+)*(?:[A-Z]\w*::)*([A-Z][A-Za-z0-9_]*)\s*\(").unwrap()
            });
            let (name, params, end) = capture_signature_params(ctor, line, 1)?;
            let tail = line[end..].trim_start();
            if tail.starts_with(':') && tail.contains('{') || tail.starts_with('{') {
                return Some((name, String::new(), params));
            }
            None
        }
        Family::Generic => {
            static RE: OnceLock<Regex> = OnceLock::new();
            let re = RE.get_or_init(|| Regex::new(r"^\s*([A-Za-z_]\w*)\s*\(").unwrap());
            let (name, params, end) = capture_signature_params(re, line, 1)?;
            if is_control_keyword(&name) {
                return None;
            }
            let tail = line[end..].trim_start();
            if tail.starts_with('{') || tail.starts_with(':') {
                Some((name, String::new(), params))
            } else {
                None
            }
        }
    }
}

/// Net count of unescaped parentheses outside string literals. Input lines
/// have already had comments removed by [`strip_comments`].
fn paren_balance(line: &str) -> i32 {
    let mut balance = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in line.chars() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' | '`' => quote = Some(ch),
            '(' => balance += 1,
            ')' => balance -= 1,
            _ => {}
        }
    }
    balance
}

fn starts_new_definition(trimmed: &str, family: Family) -> bool {
    if extract_signature(trimmed, family).is_some() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let starts_keyword = |candidate: &str, keywords: &[&str]| {
        keywords
            .iter()
            .any(|keyword| candidate.starts_with(keyword))
    };
    match family {
        Family::Python => starts_keyword(trimmed, &["def ", "async def ", "class ", "@"]),
        Family::Rust => starts_keyword(
            trimmed,
            &[
                "fn ",
                "pub ",
                "const fn ",
                "async fn ",
                "unsafe fn ",
                "extern ",
                "#[",
            ],
        ),
        Family::Go => starts_keyword(trimmed, &["func "]),
        Family::JavaScript => starts_keyword(
            trimmed,
            &[
                "function ",
                "export ",
                "class ",
                "async function ",
                "const ",
                "let ",
                "var ",
            ],
        ),
        Family::Php => {
            let mut rest = trimmed;
            loop {
                let mut stripped = false;
                for modifier in [
                    "public",
                    "private",
                    "protected",
                    "static",
                    "abstract",
                    "final",
                    "readonly",
                ] {
                    if let Some(after) = rest.strip_prefix(modifier)
                        && after.chars().next().is_some_and(char::is_whitespace)
                    {
                        rest = after.trim_start();
                        stripped = true;
                        break;
                    }
                }
                if !stripped {
                    break;
                }
            }
            starts_keyword(
                rest,
                &[
                    "function ",
                    "class ",
                    "interface ",
                    "trait ",
                    "enum ",
                    "namespace ",
                ],
            ) || starts_keyword(
                trimmed,
                &["class ", "interface ", "trait ", "enum ", "namespace "],
            )
        }
        Family::Ruby => starts_keyword(trimmed, &["def ", "class ", "module "]),
        Family::Lua => starts_keyword(trimmed, &["function ", "local function "]),
        Family::Shell => starts_keyword(trimmed, &["function "]),
        Family::Pascal => starts_keyword(lower.as_str(), &["function ", "procedure ", "class "]),
        Family::Vb => starts_keyword(
            lower.as_str(),
            &["sub ", "function ", "public ", "private ", "friend "],
        ),
        Family::Kotlin => starts_keyword(trimmed, &["fun ", "class ", "object "]),
        Family::Swift => starts_keyword(
            trimmed,
            &["func ", "class ", "struct ", "enum ", "extension "],
        ),
        Family::CLike => {
            if starts_keyword(
                lower.as_str(),
                &[
                    "class ",
                    "namespace ",
                    "public:",
                    "private:",
                    "protected:",
                    "#",
                ],
            ) {
                return true;
            }
            // `struct point p,` inside a parameter list is not a definition;
            // require a body/declaration terminator for aggregate headers.
            starts_keyword(lower.as_str(), &["struct ", "enum ", "union "])
                && (trimmed.contains('{') || (trimmed.contains(';') && !trimmed.ends_with(',')))
        }
        Family::Generic => false,
    }
}

const MAX_SIGNATURE_LINES: usize = 16;
const MAX_SIGNATURE_BYTES: usize = 2048;

/// Extract function signatures from document definitions as a fallback when no
/// API XML file is available (including User Defined Languages).
///
/// Multi-line parameter lists are joined up to [`MAX_SIGNATURE_LINES`] lines
/// or [`MAX_SIGNATURE_BYTES`] bytes. Definition-like or comment-only lines
/// are not consumed as continuations.
pub fn extract_signatures(text: &str, language: Language) -> Vec<FunctionSignature> {
    let family = family_for(language);
    let mut in_block_comment = false;
    let cleaned: Vec<String> = text
        .lines()
        .map(|line| strip_comments(line, family, &mut in_block_comment))
        .collect();
    let mut out: Vec<FunctionSignature> = Vec::new();
    let mut index = 0usize;
    while index < cleaned.len() {
        let first = cleaned[index].trim();
        if first.is_empty() {
            index += 1;
            continue;
        }
        // Join continuation lines for multi-line parameter lists.
        let start = index;
        let mut candidate = first.to_string();
        let mut balance = paren_balance(&candidate);
        while balance > 0
            && index + 1 < cleaned.len()
            && index - start + 1 < MAX_SIGNATURE_LINES
            && candidate.len() < MAX_SIGNATURE_BYTES
        {
            let next = cleaned[index + 1].trim();
            if next.is_empty() {
                // Blank lines inside a parameter list are allowed.
                index += 1;
                continue;
            }
            if starts_new_definition(next, family) {
                break;
            }
            index += 1;
            candidate.push(' ');
            candidate.push_str(next);
            balance += paren_balance(next);
        }
        index += 1;
        let Some((name, ret_val, params_text)) = extract_signature(&candidate, family) else {
            continue;
        };
        let params = if matches!(family, Family::Pascal) {
            split_params_with_separator(&params_text, ';')
        } else {
            split_params(&params_text)
        };
        let overload = FunctionOverload {
            ret_val,
            params,
            description: String::new(),
        };
        if let Some(existing) = out.iter_mut().find(|signature| signature.name == name) {
            if !existing.overloads.contains(&overload) {
                existing.overloads.push(overload);
            }
        } else {
            out.push(FunctionSignature {
                name,
                overloads: vec![overload],
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_api_xml_environment_and_overloads() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus>
  <AutoComplete language="C++">
    <Environment ignoreCase="no" startFunc="(" stopFunc=")" paramSeparator="," terminal=";" additionalWordChar=".:"/>
    <KeyWord name="foo" func="yes">
      <Overload retVal="int" descr="first overload">
        <Param name="int a" />
        <Param name="const char *b" />
      </Overload>
      <Overload retVal="double">
        <Param name="double x" />
      </Overload>
    </KeyWord>
    <KeyWord name="plain" />
    <KeyWord name="empty" func="yes">
      <Overload retVal="void" />
    </KeyWord>
    <KeyWord func="yes"><Overload retVal="bad" /></KeyWord>
    <KeyWord name="noRet" func="yes"><Overload><Param name="x" /></Overload></KeyWord>
  </AutoComplete>
</NotepadPlus>"#;
        let api = parse_api_xml(xml).unwrap();
        assert!(!api.environment.ignore_case);
        assert_eq!(api.environment.additional_word_chars, ".:");
        let overloads = api.overloads_for("foo").unwrap();
        assert_eq!(overloads.len(), 2);
        assert_eq!(overloads[0].ret_val, "int");
        assert_eq!(overloads[0].description, "first overload");
        assert_eq!(overloads[0].params, vec!["int a", "const char *b"]);
        assert_eq!(overloads[1].ret_val, "double");
        assert!(api.overloads_for("plain").is_none());
        let empty = api.overloads_for("empty").unwrap();
        assert_eq!(empty.len(), 1);
        assert!(empty[0].params.is_empty());
        assert!(api.overloads_for("noRet").is_none());
        assert!(api.overloads_for("FOO").is_none());
    }

    #[test]
    fn rejects_non_api_xml_documents() {
        assert!(parse_api_xml("<root/>").is_none());
        assert!(parse_api_xml("<NotepadPlus><Other/></NotepadPlus>").is_none());
        assert!(
            parse_api_xml(
                "<NotepadPlus><AutoComplete><KeyWord name=\"f\" func=\"yes\"><Overload retVal=\"void\"/></KeyWord></AutoComplete></NotepadPlus>"
            )
            .is_some()
        );
    }

    #[test]
    fn loads_api_file_from_config_directories() {
        let dir = std::env::temp_dir().join(format!("npp-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("autoCompletion")).unwrap();
        std::fs::write(
            dir.join("autoCompletion/cpp.xml"),
            r#"<NotepadPlus><AutoComplete><Environment ignoreCase="no"/><KeyWord name="g" func="yes"><Overload retVal="void"><Param name="int x"/></Overload></KeyWord></AutoComplete></NotepadPlus>"#,
        )
        .unwrap();
        let api = load_api_file(&dir, Language::from_name("cpp"), None).unwrap();
        assert!(api.overloads_for("g").is_some());
        // A wrong document kind, or an API file with no function entries, is
        // rejected so the remaining candidates can be tried.
        std::fs::write(dir.join("autoCompletion/go.xml"), "<root/>").unwrap();
        assert!(load_api_file(&dir, Language::from_name("go"), None).is_none());
        std::fs::create_dir_all(dir.join("APIs")).unwrap();
        std::fs::write(
            dir.join("APIs/go.xml"),
            r#"<NotepadPlus><AutoComplete><KeyWord name="later" func="yes"><Overload retVal="void"/></KeyWord></AutoComplete></NotepadPlus>"#,
        )
        .unwrap();
        assert!(load_api_file(&dir, Language::from_name("go"), None).is_some());
        // A file with no function entries is skipped in favor of APIs/go.xml.
        std::fs::write(
            dir.join("autoCompletion/go.xml"),
            r#"<NotepadPlus><AutoComplete><KeyWord name="keyword"/></AutoComplete></NotepadPlus>"#,
        )
        .unwrap();
        assert!(load_api_file(&dir, Language::from_name("go"), None).is_some());
        // Other languages must not fall back to cpp.xml through a shared lexer.
        assert!(load_api_file(&dir, Language::from_name("swift"), None).is_none());
        // Model-name aliases cover upstream filenames with different spelling/case.
        std::fs::create_dir_all(dir.join("autoCompletion")).unwrap();
        std::fs::write(
            dir.join("autoCompletion/BaanC.xml"),
            r#"<NotepadPlus><AutoComplete><KeyWord name="baan" func="yes"><Overload retVal="void"/></KeyWord></AutoComplete></NotepadPlus>"#,
        )
        .unwrap();
        assert!(load_api_file(&dir, Language::from_name("baanc"), None).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn call_context_handles_parameters_nesting_and_strings() {
        let env = ApiEnvironment::default();
        assert_eq!(call_context_at("foo(", &env), Some(("foo".to_string(), 0)));
        assert_eq!(
            call_context_at("x = foo(a, b", &env),
            Some(("foo".to_string(), 1))
        );
        assert_eq!(
            call_context_at("foo(bar(1, 2), c", &env),
            Some(("foo".to_string(), 1))
        );
        assert_eq!(
            call_context_at("foo(bar(1, 2", &env),
            Some(("bar".to_string(), 1))
        );
        assert_eq!(
            call_context_at("foo(a, b) + bar(", &env),
            Some(("bar".to_string(), 0))
        );
        assert_eq!(
            call_context_at("foo(\"a,b\"", &env),
            Some(("foo".to_string(), 0))
        );
        assert_eq!(call_context_at("foo(a); bar", &env), None);
        // A non-call parenthesized expression after a closed call has no
        // enclosing function (FunctionCallTip restores the pre-call frame).
        assert_eq!(call_context_at("foo(a) + (b", &env), None);
        assert_eq!(
            call_context_at("if (a, b", &env),
            Some(("if".to_string(), 1))
        );
        assert_eq!(call_context_at("(", &env), None);
        let dotted = ApiEnvironment {
            additional_word_chars: ".".to_string(),
            ignore_case: false,
            ..ApiEnvironment::default()
        };
        assert_eq!(
            call_context_at("os.path.join(a,", &dotted),
            Some(("os.path.join".to_string(), 1))
        );
    }

    #[test]
    fn chooses_overload_for_parameter_count() {
        let overloads = vec![
            FunctionOverload {
                ret_val: "int".to_string(),
                params: vec!["a".to_string(), "b".to_string()],
                description: String::new(),
            },
            FunctionOverload {
                ret_val: "int".to_string(),
                params: vec!["a".to_string(), "b".to_string(), "c".to_string()],
                description: String::new(),
            },
        ];
        // Upstream FunctionCallTip::showCalltip treats `param <= params.len()`
        // as fitting and only switches once the parameter index exceeds it.
        assert_eq!(choose_overload_index(&overloads, 1, 0), 0);
        assert_eq!(choose_overload_index(&overloads, 2, 0), 0);
        assert_eq!(choose_overload_index(&overloads, 3, 0), 1);
        assert_eq!(choose_overload_index(&overloads, 3, 1), 1);
        assert_eq!(choose_overload_index(&overloads, 5, 0), 0);
        assert_eq!(choose_overload_index(&[], 0, 0), 0);
    }

    #[test]
    fn splits_nested_and_quoted_params() {
        assert_eq!(
            split_params("int a, std::map<int, int> m, const char *s = \"a,b\""),
            vec!["int a", "std::map<int, int> m", "const char *s = \"a,b\""]
        );
        assert!(split_params("  ").is_empty());
    }

    #[test]
    fn formats_call_tip_with_highlighted_param() {
        let env = ApiEnvironment::default();
        let overload = FunctionOverload {
            ret_val: "int".to_string(),
            params: vec!["int a".to_string(), "const char *b".to_string()],
            description: "desc".to_string(),
        };
        let text = format_call_tip("foo", &overload, &env, 1);
        assert_eq!(text.signature, "int foo(int a, const char *b)");
        let range = text.highlight.unwrap();
        assert_eq!(&text.signature[range], "const char *b");
        assert_eq!(text.description, "desc");
        let beyond = format_call_tip("foo", &overload, &env, 2);
        assert!(beyond.highlight.is_none());
        let no_ret = FunctionOverload {
            ret_val: String::new(),
            params: Vec::new(),
            description: String::new(),
        };
        assert_eq!(format_call_tip("foo", &no_ret, &env, 0).signature, "foo()");

        let py_env = default_environment_for(Language::from_name("python"));
        assert!(!py_env.ignore_case);
        assert_eq!(py_env.additional_word_chars, ".");
        let cpp_env = default_environment_for(Language::from_name("cpp"));
        assert!(!cpp_env.ignore_case);
        assert!(cpp_env.additional_word_chars.is_empty());
        assert!(default_environment_for(Language::from_name("go")).ignore_case);
        let cs_env = default_environment_for(Language::from_name("cs"));
        assert!(!cs_env.ignore_case);
        assert_eq!(cs_env.additional_word_chars, ".");
        let pascal_env = default_environment_for(Language::from_name("pascal"));
        assert_eq!(pascal_env.param, ';');
        assert_eq!(pascal_env.terminal, '.');
        assert_eq!(
            call_context_at("Add(a; b", &pascal_env),
            Some(("Add".to_string(), 1))
        );
    }

    #[test]
    fn extracts_signatures_from_document_definitions() {
        let cpp = "class Box {\npublic:\n    int add(int a, int b) {\n        return a + b;\n    }\n    Box(int v) : value(v) {}\n};\nstatic bool check(const char *s);\n";
        let sigs = extract_signatures(cpp, Language::from_name("cpp"));
        let add = find_signature(&sigs, "add", true).unwrap();
        assert_eq!(add.overloads[0].ret_val, "int");
        assert_eq!(add.overloads[0].params, vec!["int a", "int b"]);
        let ctor = find_signature(&sigs, "Box", true).unwrap();
        assert_eq!(ctor.overloads[0].params, vec!["int v"]);
        assert!(find_signature(&sigs, "return", true).is_none());

        let python = "def greet(name: str, loud=False) -> str:\n    return name\n";
        let sigs = extract_signatures(python, Language::from_name("python"));
        let greet = find_signature(&sigs, "greet", false).unwrap();
        assert_eq!(greet.overloads[0].ret_val, "str");
        assert_eq!(greet.overloads[0].params, vec!["name: str", "loud=False"]);

        let rust = "pub fn compute(x: i32, y: i32) -> i32 {\n";
        let sigs = extract_signatures(rust, Language::from_name("rust"));
        let compute = find_signature(&sigs, "compute", false).unwrap();
        assert_eq!(compute.overloads[0].ret_val, "i32");
        assert_eq!(compute.overloads[0].params, vec!["x: i32", "y: i32"]);

        let js = "export async function fetch(url, opts = {}) {\n}\nconst add = (a, b) => a + b;\n";
        let sigs = extract_signatures(js, Language::from_name("javascript"));
        assert_eq!(
            find_signature(&sigs, "fetch", true).unwrap().overloads[0].params,
            vec!["url", "opts = {}"]
        );
        assert_eq!(
            find_signature(&sigs, "add", true).unwrap().overloads[0].params,
            vec!["a", "b"]
        );
        assert_eq!(
            find_signature(&sigs, "add", true).unwrap().overloads[0].params,
            vec!["a", "b"]
        );

        let ruby =
            "def greet(name, loud = false)\n  puts name\nend\ndef plain a, b\nend\ndef empty = 1\n";
        let sigs = extract_signatures(ruby, Language::from_name("ruby"));
        assert_eq!(
            find_signature(&sigs, "greet", false).unwrap().overloads[0].params,
            vec!["name", "loud = false"]
        );
        assert_eq!(
            find_signature(&sigs, "plain", false).unwrap().overloads[0].params,
            vec!["a", "b"]
        );
        assert!(
            find_signature(&sigs, "empty", false).unwrap().overloads[0]
                .params
                .is_empty()
        );

        let nested = concat!(
            "pub fn tuple(x: (i32, i32), y: i32) -> i32 { x.0 + y }\n",
            "pub const fn limit() -> usize { 1 }\n",
            "def py_nested(a=(1, 2), b=3):\n    pass\n",
            "function php_nested($a = array(1, 2), $b = 3) {\n}\n",
            "int Foo::bar(int x, int y) {\n}\n"
        );
        let rust_sigs = extract_signatures(nested, Language::from_name("rust"));
        let tuple = find_signature(&rust_sigs, "tuple", false).unwrap();
        assert_eq!(tuple.overloads[0].params, vec!["x: (i32, i32)", "y: i32"]);
        assert_eq!(tuple.overloads[0].ret_val, "i32");
        let limit = find_signature(&rust_sigs, "limit", false).unwrap();
        assert!(limit.overloads[0].params.is_empty());
        assert_eq!(limit.overloads[0].ret_val, "usize");

        let py_sigs = extract_signatures(nested, Language::from_name("python"));
        assert_eq!(
            find_signature(&py_sigs, "py_nested", false)
                .unwrap()
                .overloads[0]
                .params,
            vec!["a=(1, 2)", "b=3"]
        );
        let php_sigs = extract_signatures(nested, Language::from_name("php"));
        assert_eq!(
            find_signature(&php_sigs, "php_nested", false)
                .unwrap()
                .overloads[0]
                .params,
            vec!["$a = array(1, 2)", "$b = 3"]
        );
        let cpp_sigs = extract_signatures(nested, Language::from_name("cpp"));
        let bar = find_signature(&cpp_sigs, "bar", false).unwrap();
        assert_eq!(bar.overloads[0].ret_val, "int");
        assert_eq!(bar.overloads[0].params, vec!["int x", "int y"]);

        let misc = concat!(
            "local assigned = function(a, b)\nend\n",
            "function M.dotted(a)\nend\n",
            "function add(a: Integer; b: String): Integer;\n",
            "Public Function VbAdd(ByVal a As Integer, ByVal b As Integer) As Integer\n",
            "function shell_fn {\n}\n",
            "shell_two() {\n}\n"
        );
        let lua_sigs = extract_signatures(misc, Language::from_name("lua"));
        assert_eq!(
            find_signature(&lua_sigs, "assigned", false)
                .unwrap()
                .overloads[0]
                .params,
            vec!["a", "b"]
        );
        assert_eq!(
            find_signature(&lua_sigs, "M.dotted", false)
                .unwrap()
                .overloads[0]
                .params,
            vec!["a"]
        );
        let pascal_sigs = extract_signatures(misc, Language::from_name("pascal"));
        let add = find_signature(&pascal_sigs, "add", false).unwrap();
        assert_eq!(add.overloads[0].params, vec!["a: Integer", "b: String"]);
        assert_eq!(add.overloads[0].ret_val, "Integer");
        let vb_sigs = extract_signatures(misc, Language::from_name("vb"));
        let vb_add = find_signature(&vb_sigs, "VbAdd", false).unwrap();
        assert_eq!(vb_add.overloads[0].params.len(), 2);
        assert_eq!(vb_add.overloads[0].ret_val, "Integer");
        let shell_sigs = extract_signatures(misc, Language::from_name("bash"));
        assert!(find_signature(&shell_sigs, "shell_fn", false).is_some());
        assert!(find_signature(&shell_sigs, "shell_two", false).is_some());

        // Comment-only lines and inline comments must not swallow the next
        // definition or leak into the parameter list.
        let comments = "foo(\n# def skipped(x):\ndef real(a, b):\n    pass\ndef multiline(\n    a, # opening (\n    b,\n):\n    pass\n";
        let py_comments = extract_signatures(comments, Language::from_name("python"));
        assert!(find_signature(&py_comments, "skipped", false).is_none());
        assert!(find_signature(&py_comments, "real", false).is_some());
        let multiline = find_signature(&py_comments, "multiline", false).unwrap();
        assert_eq!(multiline.overloads[0].params, vec!["a", "b"]);

        let multiline_kinds = concat!(
            "def py_args(\n    a: int,\n    *args: int,\n    **kwargs: str,\n) -> None:\n    pass\n",
            "def py_blank(\n    a: int,\n\n    b: int,\n):\n    pass\n",
            "int c_func(\n    struct point p,\n    int n\n) {\n}\n",
            "function __construct(\n    public int $x,\n    private string $y,\n) {}\n"
        );
        let py_args = extract_signatures(multiline_kinds, Language::from_name("python"));
        let args_fn = find_signature(&py_args, "py_args", false).unwrap();
        assert_eq!(
            args_fn.overloads[0].params,
            vec!["a: int", "*args: int", "**kwargs: str"]
        );
        assert_eq!(args_fn.overloads[0].ret_val, "None");
        let blank_fn = find_signature(&py_args, "py_blank", false).unwrap();
        assert_eq!(blank_fn.overloads[0].params, vec!["a: int", "b: int"]);
        let c_funcs = extract_signatures(multiline_kinds, Language::from_name("c"));
        let c_fn = find_signature(&c_funcs, "c_func", false).unwrap();
        assert_eq!(c_fn.overloads[0].params, vec!["struct point p", "int n"]);
        let php_funcs = extract_signatures(multiline_kinds, Language::from_name("php"));
        let ctor = find_signature(&php_funcs, "__construct", false).unwrap();
        assert_eq!(
            ctor.overloads[0].params,
            vec!["public int $x", "private string $y"]
        );

        let comments_block = "/*\nint hidden(int a) {\n}\n*/\nint real(int b) {\n}\n";
        let cpp_comments = extract_signatures(comments_block, Language::from_name("cpp"));
        assert!(find_signature(&cpp_comments, "hidden", true).is_none());
        assert!(find_signature(&cpp_comments, "real", true).is_some());
        let php_comments = "# foo(\nstatic function hidden($x) {\n}\nfunction real($y) {\n}\n";
        let php_comments = extract_signatures(php_comments, Language::from_name("php"));
        // `hidden` is a real definition after the `# foo(` comment line.
        assert!(find_signature(&php_comments, "hidden", false).is_some());
        assert!(find_signature(&php_comments, "real", false).is_some());

        let ts = "export function map<T>(items: T[], fn: (x: T) => T): T[] {\n}\n";
        let ts_sigs = extract_signatures(ts, Language::from_name("typescript"));
        let map = find_signature(&ts_sigs, "map", false).unwrap();
        assert_eq!(map.overloads[0].ret_val, "T[]");
        assert_eq!(
            map.overloads[0].params,
            vec!["items: T[]", "fn: (x: T) => T"]
        );

        let python_multi =
            "def combine(\n    left: int,\n    right: int,\n) -> int:\n    return left + right\n";
        let sigs = extract_signatures(python_multi, Language::from_name("python"));
        let combine = find_signature(&sigs, "combine", false).unwrap();
        assert_eq!(combine.overloads[0].params, vec!["left: int", "right: int"]);
        assert_eq!(combine.overloads[0].ret_val, "int");

        let rust_multi = "pub fn split(\n    input: &str,\n    sep: char,\n) -> Vec<&str> {\n    Vec::new()\n}\n";
        let sigs = extract_signatures(rust_multi, Language::from_name("rust"));
        let split = find_signature(&sigs, "split", false).unwrap();
        assert_eq!(split.overloads[0].params, vec!["input: &str", "sep: char"]);
        assert_eq!(split.overloads[0].ret_val, "Vec<&str>");
    }
}
