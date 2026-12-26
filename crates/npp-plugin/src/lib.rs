//! Rust-native plugin API for the Notepad++ Rust port.
//!
//! Notepad++'s plugin ABI is Win32/C++ specific, so this port defines a new,
//! type-safe Rust API. Plugins are ordinary Rust values implementing [`Plugin`]
//! and are registered in a [`PluginRegistry`]. A plugin exposes named commands
//! that receive a [`PluginContext`] with the current document text and may
//! transform it.
//!
//! Dynamic (`.so` / `.dylib` / `.dll`) plugins are supported through a small C
//! ABI (see [`dynamic`] and [`NppPluginVtable`]); they are loaded from the
//! `plugins` directory next to the config file.

pub mod dynamic;

/// ABI version for dynamic plugins; the host rejects mismatches.
pub const NPP_PLUGIN_ABI_VERSION: u32 = 1;

/// Symbol a dynamic plugin exports: `extern "C" fn() -> *const NppPluginVtable`.
pub const NPP_PLUGIN_ENTRY: &[u8] = b"npp_plugin_vtable\0";

/// C ABI vtable exported by a dynamic plugin.
///
/// `run` receives the command id and the input text; when `out_ptr` is null (or
/// `out_cap` is 0) it must return the required output length, otherwise it
/// writes up to `out_cap` bytes and returns the number written (`< 0` on error).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NppPluginVtable {
    pub abi_version: u32,
    /// Plugin name (NUL-terminated UTF-8).
    pub name: *const std::os::raw::c_char,
    pub command_count: u32,
    /// Command id at `index` (NUL-terminated UTF-8).
    pub command_id: Option<unsafe extern "C" fn(u32) -> *const std::os::raw::c_char>,
    /// Command label at `index` (NUL-terminated UTF-8).
    pub command_label: Option<unsafe extern "C" fn(u32) -> *const std::os::raw::c_char>,
    /// Transform the input text.
    pub run: Option<
        unsafe extern "C" fn(
            *const std::os::raw::c_char,
            *const u8,
            usize,
            *mut u8,
            usize,
        ) -> isize,
    >,
}

// The vtable is immutable data (function pointers and static strings); sharing
// it across threads is sound.
unsafe impl Sync for NppPluginVtable {}

/// A plugin command shown in the Plugins menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginCommand {
    /// Command id, unique within the plugin.
    pub id: String,
    /// Human-readable label.
    pub label: String,
}

impl PluginCommand {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// What a plugin command may produce.
pub enum PluginOutput {
    /// Replace the entire document text.
    OverwriteDocument(String),
    /// Replace only the selected portion.
    ReplaceSelection(String),
    /// Show a result in a dialog or status bar (document is unchanged).
    ShowInDialog(String),
}

/// What a plugin command may read.
pub struct PluginContext<'a> {
    /// The current document text (LF-normalized).
    pub text: &'a str,
    /// The document's file name, if any.
    pub file_name: Option<String>,
    /// The detected language model name (e.g. `"cpp"`).
    pub language: String,
    /// Optional selected text (character range) if the host provides it.
    pub selection: Option<String>,
    /// Character range of the selection in the document.
    pub selection_range: Option<(usize, usize)>,
}

/// A Notepad++-style plugin.
pub trait Plugin: Send + Sync {
    /// Unique plugin name (shown in the menu).
    fn name(&self) -> &str;

    /// One-line description.
    fn description(&self) -> &str {
        ""
    }

    /// Commands this plugin exposes.
    fn commands(&self) -> Vec<PluginCommand>;

    /// Run `command_id`. Returning `Err` surfaces a status message.
    fn run(&self, command_id: &str, ctx: &PluginContext) -> Result<PluginOutput, String>;
}

/// Holds the registered plugins.
#[derive(Default)]
pub struct PluginRegistry {
    plugins: Vec<Box<dyn Plugin>>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, plugin: Box<dyn Plugin>) {
        self.plugins.push(plugin);
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    pub fn plugins(&self) -> &[Box<dyn Plugin>] {
        &self.plugins
    }

    /// `(plugin_name, command_id, label)` for every registered command.
    pub fn commands(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            for command in plugin.commands() {
                out.push((plugin.name().to_string(), command.id, command.label));
            }
        }
        out
    }

    /// Whether a built-in plugin with this name is registered.
    pub fn has_plugin(&self, plugin_name: &str) -> bool {
        self.plugins.iter().any(|p| p.name() == plugin_name)
    }

    /// Run a command by plugin name and command id.
    pub fn run(
        &self,
        plugin_name: &str,
        command_id: &str,
        ctx: &PluginContext,
    ) -> Result<PluginOutput, String> {
        let plugin = self
            .plugins
            .iter()
            .find(|p| p.name() == plugin_name)
            .ok_or_else(|| format!("plugin not found: {plugin_name}"))?;
        plugin.run(command_id, ctx)
    }
}

/// The plugins shipped with the application.
pub fn builtin_plugins() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(WhitespacePlugin),
        Box::new(SortLinesPlugin),
        Box::new(CasePlugin),
        Box::new(LineToolsPlugin),
        Box::new(StatisticsPlugin),
        Box::new(EncodePlugin),
        Box::new(JoinSplitPlugin),
    ]
}

/// A registry preloaded with [`builtin_plugins`].
pub fn registry_with_builtins() -> PluginRegistry {
    let mut registry = PluginRegistry::new();
    for plugin in builtin_plugins() {
        registry.register(plugin);
    }
    registry
}

// ---- built-in plugins ----------------------------------------------------

/// Whitespace cleanup.
pub struct WhitespacePlugin;

impl Plugin for WhitespacePlugin {
    fn name(&self) -> &str {
        "Whitespace"
    }

    fn description(&self) -> &str {
        "Trim whitespace and convert tabs/spaces"
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("trim_trailing", "Trim Trailing Whitespace"),
            PluginCommand::new("trim_leading", "Trim Leading Whitespace"),
            PluginCommand::new("trim_both", "Trim Both"),
            PluginCommand::new("tabs_to_spaces", "Tabs to Spaces"),
            PluginCommand::new("spaces_to_tabs", "Spaces to Tabs (4)"),
        ]
    }

    fn run(&self, command_id: &str, ctx: &PluginContext) -> Result<PluginOutput, String> {
        match command_id {
            "trim_trailing" => Ok(PluginOutput::OverwriteDocument(map_lines(ctx.text, |l| {
                l.trim_end().to_string()
            }))),
            "trim_leading" => Ok(PluginOutput::OverwriteDocument(map_lines(ctx.text, |l| {
                l.trim_start().to_string()
            }))),
            "trim_both" => Ok(PluginOutput::OverwriteDocument(map_lines(ctx.text, |l| {
                l.trim().to_string()
            }))),
            "tabs_to_spaces" => Ok(PluginOutput::OverwriteDocument(
                ctx.text.replace('\t', "    "),
            )),
            "spaces_to_tabs" => Ok(PluginOutput::OverwriteDocument(
                ctx.text.replace("    ", "\t"),
            )),
            other => Err(format!("unknown command: {other}")),
        }
    }
}

/// Line sorting and de-duplication.
pub struct SortLinesPlugin;

impl Plugin for SortLinesPlugin {
    fn name(&self) -> &str {
        "Sort"
    }

    fn description(&self) -> &str {
        "Sort and de-duplicate lines"
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("sort_asc", "Sort Lines Ascending"),
            PluginCommand::new("sort_desc", "Sort Lines Descending"),
            PluginCommand::new("sort_natural", "Sort Lines Ascending (Natural)"),
            PluginCommand::new("dedupe", "Remove Duplicate Lines"),
        ]
    }

    fn run(&self, command_id: &str, ctx: &PluginContext) -> Result<PluginOutput, String> {
        let had_trailing = ctx.text.ends_with('\n');
        let mut lines: Vec<&str> = ctx.text.lines().collect();
        match command_id {
            "sort_asc" => lines.sort_unstable(),
            "sort_desc" => lines.sort_unstable_by(|a, b| b.cmp(a)),
            "sort_natural" => lines.sort_by(|a, b| natural_cmp(a, b)),
            "dedupe" => {
                let mut seen = std::collections::HashSet::new();
                lines.retain(|l| seen.insert(l.to_string()));
            }
            other => return Err(format!("unknown command: {other}")),
        }
        let mut out = lines.join("\n");
        if had_trailing {
            out.push('\n');
        }
        Ok(PluginOutput::OverwriteDocument(out))
    }
}

/// Compare two lines naturally: a leading run of digits sorts numerically, and
/// the rest case-insensitively (`1-abc, 2, 10, 11-def, 21-abc`).
///
/// Ported from Zed's `NumericPrefixWithSuffix`
/// (`crates/util/src/util.rs`, Apache-2.0 License, Copyright 2022-2025 Zed
/// Industries, Inc.). <https://github.com/zed-industries/zed>
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (na, ra) = split_numeric_prefix(a);
    let (nb, rb) = split_numeric_prefix(b);
    match (na, nb) {
        (Some(x), Some(y)) => x.cmp(&y).then_with(|| case_insensitive_cmp(ra, rb)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => case_insensitive_cmp(ra, rb),
    }
}

/// Split a leading decimal number from the rest of `s`.
fn split_numeric_prefix(s: &str) -> (Option<u64>, &str) {
    let i = s.chars().take_while(|c| c.is_ascii_digit()).count();
    let (prefix, rest) = s.split_at(i);
    (prefix.parse().ok(), rest)
}

/// Case-insensitive comparison with a case-sensitive tie-break (reversed, so
/// lowercase sorts before uppercase).
fn case_insensitive_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b).reverse())
}

/// Case conversion of the whole document.
pub struct CasePlugin;

impl Plugin for CasePlugin {
    fn name(&self) -> &str {
        "Case"
    }

    fn description(&self) -> &str {
        "Convert document case"
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("upper", "To UPPER CASE"),
            PluginCommand::new("lower", "To lower case"),
            PluginCommand::new("title", "To Title Case"),
        ]
    }

    fn run(&self, command_id: &str, ctx: &PluginContext) -> Result<PluginOutput, String> {
        match command_id {
            "upper" => Ok(PluginOutput::OverwriteDocument(ctx.text.to_uppercase())),
            "lower" => Ok(PluginOutput::OverwriteDocument(ctx.text.to_lowercase())),
            "title" => Ok(PluginOutput::OverwriteDocument(map_lines(
                ctx.text, title_case,
            ))),
            other => Err(format!("unknown command: {other}")),
        }
    }
}

/// Miscellaneous line tools.
pub struct LineToolsPlugin;

impl Plugin for LineToolsPlugin {
    fn name(&self) -> &str {
        "Line Tools"
    }

    fn description(&self) -> &str {
        "Number, wrap and reverse lines"
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("number", "Number Lines"),
            PluginCommand::new("reverse", "Reverse Line Order"),
            PluginCommand::new("remove_empty", "Remove Empty Lines"),
        ]
    }

    fn run(&self, command_id: &str, ctx: &PluginContext) -> Result<PluginOutput, String> {
        let had_trailing = ctx.text.ends_with('\n');
        match command_id {
            "number" => {
                let mut out = String::new();
                for (i, line) in ctx.text.lines().enumerate() {
                    out.push_str(&format!("{:>4}  {}\n", i + 1, line));
                }
                Ok(PluginOutput::OverwriteDocument(out))
            }
            "reverse" => {
                let mut lines: Vec<&str> = ctx.text.lines().collect();
                lines.reverse();
                let mut out = lines.join("\n");
                if had_trailing {
                    out.push('\n');
                }
                Ok(PluginOutput::OverwriteDocument(out))
            }
            "remove_empty" => {
                let lines: Vec<&str> = ctx.text.lines().filter(|l| !l.trim().is_empty()).collect();
                let mut out = lines.join("\n");
                if had_trailing {
                    out.push('\n');
                }
                Ok(PluginOutput::OverwriteDocument(out))
            }
            other => Err(format!("unknown command: {other}")),
        }
    }
}

/// Document statistics (word/char count, line stats).
pub struct StatisticsPlugin;

impl Plugin for StatisticsPlugin {
    fn name(&self) -> &str {
        "Statistics"
    }

    fn description(&self) -> &str {
        "Character, word and line statistics"
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("word_count", "Word Count"),
            PluginCommand::new("char_count", "Character Count"),
            PluginCommand::new("line_stats", "Line Statistics"),
        ]
    }

    fn run(&self, command_id: &str, ctx: &PluginContext) -> Result<PluginOutput, String> {
        match command_id {
            "word_count" => {
                let words = ctx.text.split_whitespace().count();
                let chars = ctx.text.chars().count();
                let lines = ctx.text.lines().count();
                Ok(PluginOutput::ShowInDialog(format!(
                    "Words: {words}\nCharacters: {chars}\nLines: {lines}\nSelection: {}",
                    ctx.selection.as_ref().map_or(0, |s| s.chars().count())
                )))
            }
            "char_count" => {
                let total = ctx.text.chars().count();
                let non_space = ctx.text.chars().filter(|c| !c.is_whitespace()).count();
                let sel_chars = ctx.selection.as_ref().map_or(0, |s| s.chars().count());
                Ok(PluginOutput::ShowInDialog(format!(
                    "Total characters: {total}\nNon-whitespace: {non_space}\nSelection: {sel_chars} chars"
                )))
            }
            "line_stats" => {
                let lines: Vec<&str> = ctx.text.lines().collect();
                let total = lines.len();
                let empty = lines.iter().filter(|l| l.trim().is_empty()).count();
                let non_empty = total - empty;
                let max_len = lines.iter().map(|l| l.len()).max().unwrap_or(0);
                Ok(PluginOutput::ShowInDialog(format!(
                    "Total lines: {total}\nNon-empty: {non_empty}\nEmpty: {empty}\nMax line width: {max_len}"
                )))
            }
            other => Err(format!("unknown command: {other}")),
        }
    }
}

/// Encode/Decode utilities (Base64 and URL).
pub struct EncodePlugin;

impl Plugin for EncodePlugin {
    fn name(&self) -> &str {
        "Encode/Decode"
    }

    fn description(&self) -> &str {
        "Base64 and URL encoding/decoding"
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("base64_encode", "Base64 Encode"),
            PluginCommand::new("base64_decode", "Base64 Decode"),
            PluginCommand::new("url_encode", "URL Encode"),
            PluginCommand::new("url_decode", "URL Decode"),
        ]
    }

    fn run(&self, command_id: &str, ctx: &PluginContext) -> Result<PluginOutput, String> {
        let input = ctx.selection.as_ref().map_or(ctx.text, |v| v.as_str());
        match command_id {
            "base64_encode" => Ok(PluginOutput::ReplaceSelection(base64_encode(input))),
            "base64_decode" => {
                let decoded =
                    base64_decode(input).map_err(|e| format!("Base64 decode error: {e}"))?;
                Ok(PluginOutput::ReplaceSelection(decoded))
            }
            "url_encode" => Ok(PluginOutput::ReplaceSelection(url_encode(input))),
            "url_decode" => {
                let decoded = url_decode(input).map_err(|e| format!("URL decode error: {e}"))?;
                Ok(PluginOutput::ReplaceSelection(decoded))
            }
            other => Err(format!("unknown command: {other}")),
        }
    }
}

fn base64_encode(input: &str) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = input.as_bytes();
    let mut out = String::new();
    for i in (0..bytes.len()).step_by(3) {
        let b0 = bytes[i] as u32;
        let b1 = bytes.get(i + 1).copied().unwrap_or(0) as u32;
        let b2 = bytes.get(i + 2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(CHARS[((triple >> 18) & 0x3F) as usize] as char);
        out.push(CHARS[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < bytes.len() {
            out.push(CHARS[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < bytes.len() {
            out.push(CHARS[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_decode(input: &str) -> Result<String, String> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return Ok(String::new());
    }
    if clean.len() % 4 != 0 {
        return Err("Invalid Base64 length".to_string());
    }
    let pad = clean.iter().rev().take_while(|&&b| b == b'=').count();
    if pad > 2 {
        return Err("Invalid Base64 padding".to_string());
    }
    let valid_len = clean.len() - pad;
    if clean[..valid_len].contains(&b'=') {
        return Err("Invalid Base64 padding in the middle".to_string());
    }
    match (valid_len % 4, pad) {
        (0, 0) | (2, 2) | (3, 1) => {}
        _ => return Err("Invalid Base64 padding length".to_string()),
    }
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0usize;
    for &b in &clean[..valid_len] {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("invalid Base64 character: {:?}", b as char)),
        } as u32;
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    if buf != 0 {
        return Err("Invalid Base64 trailing bits".to_string());
    }
    String::from_utf8(out).map_err(|e| format!("invalid UTF-8 after Base64 decode: {e}"))
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for &b in input.as_bytes() {
        match b {
            // RFC 3986 unreserved characters — keep as-is.
            b'-' | b'_' | b'.' | b'~' | b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn url_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|e| format!("invalid UTF-8 after URL decode: {e}"))
}

fn hex_val(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        _ => Err(format!("invalid hex digit: {:?}", b as char)),
    }
}

/// Join and split lines.
pub struct JoinSplitPlugin;

impl Plugin for JoinSplitPlugin {
    fn name(&self) -> &str {
        "Join/Split"
    }

    fn description(&self) -> &str {
        "Join, split and reflow lines"
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("join", "Join Lines"),
            PluginCommand::new("split_csv", "Split CSV/TSV into Columns"),
        ]
    }

    fn run(&self, command_id: &str, ctx: &PluginContext) -> Result<PluginOutput, String> {
        let had_trailing = ctx.text.ends_with('\n');
        match command_id {
            "join" => {
                let lines: Vec<&str> = ctx.text.lines().collect();
                let joined = lines.join(" ");
                Ok(PluginOutput::OverwriteDocument(if had_trailing {
                    joined + "\n"
                } else {
                    joined
                }))
            }
            "split_csv" => {
                // Convert TSV to aligned columns (tab-separated input).
                let rows: Vec<Vec<&str>> =
                    ctx.text.lines().map(|l| l.split('\t').collect()).collect();
                if rows.is_empty() {
                    return Ok(PluginOutput::OverwriteDocument(ctx.text.to_string()));
                }
                let col_count = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                let mut widths = vec![0usize; col_count];
                for row in &rows {
                    for (i, cell) in row.iter().enumerate() {
                        widths[i] = widths[i].max(cell.chars().count());
                    }
                }
                let mut out = String::new();
                for row in &rows {
                    for (i, cell) in row.iter().enumerate() {
                        if i > 0 {
                            out.push_str(" | ");
                        }
                        out.push_str(cell);
                        if i < col_count - 1 {
                            let pad = widths[i].saturating_sub(cell.chars().count());
                            for _ in 0..pad {
                                out.push(' ');
                            }
                        }
                    }
                    out.push('\n');
                }
                Ok(PluginOutput::OverwriteDocument(out))
            }
            other => Err(format!("unknown command: {other}")),
        }
    }
}
fn map_lines(text: &str, f: impl Fn(&str) -> String) -> String {
    let had_trailing = text.ends_with('\n');
    let mut out = text.lines().map(&f).collect::<Vec<_>>().join("\n");
    if had_trailing {
        out.push('\n');
    }
    out
}

fn title_case(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut start = true;
    for ch in line.chars() {
        if ch.is_alphanumeric() {
            if start {
                out.extend(ch.to_uppercase());
                start = false;
            } else {
                out.extend(ch.to_lowercase());
            }
        } else {
            out.push(ch);
            start = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(text: &str) -> PluginContext<'_> {
        PluginContext {
            text,
            file_name: None,
            language: "normal".to_string(),
            selection: None,
            selection_range: None,
        }
    }

    fn unwrap_doc(r: Result<PluginOutput, String>) -> String {
        match r.unwrap() {
            PluginOutput::OverwriteDocument(t) => t,
            PluginOutput::ReplaceSelection(t) => t,
            PluginOutput::ShowInDialog(t) => t,
        }
    }

    #[test]
    fn registry_lists_builtin_commands() {
        let registry = registry_with_builtins();
        assert!(
            registry.len() >= 7,
            "expected at least 7 plugins, got {}",
            registry.len()
        );
        let commands = registry.commands();
        assert!(
            commands
                .iter()
                .any(|(p, c, _)| p == "Sort" && c == "sort_asc")
        );
        assert!(
            commands
                .iter()
                .any(|(p, _, l)| p == "Case" && l == "To UPPER CASE")
        );
    }

    #[test]
    fn trim_trailing_whitespace() {
        let registry = registry_with_builtins();
        let output = registry
            .run("Whitespace", "trim_trailing", &ctx("a  \nb\t\nc"))
            .unwrap();
        assert_eq!(unwrap_doc(Ok(output)), "a\nb\nc");
    }

    #[test]
    fn natural_sort_orders_numbers_numerically() {
        let registry = registry_with_builtins();
        let output = registry
            .run(
                "Sort",
                "sort_natural",
                &ctx("10\n2\n1-abc\n21-abc\n11-def\n"),
            )
            .unwrap();
        assert_eq!(unwrap_doc(Ok(output)), "1-abc\n2\n10\n11-def\n21-abc\n");
    }

    #[test]
    fn sort_and_dedupe_lines() {
        let registry = registry_with_builtins();
        let output = registry.run("Sort", "sort_asc", &ctx("b\na\nb\n")).unwrap();
        assert_eq!(unwrap_doc(Ok(output)), "a\nb\nb\n");
        let output = registry.run("Sort", "dedupe", &ctx("a\nb\nb\n")).unwrap();
        assert_eq!(unwrap_doc(Ok(output)), "a\nb\n");
    }

    #[test]
    fn case_conversion() {
        let registry = registry_with_builtins();
        let output = registry.run("Case", "upper", &ctx("hello world")).unwrap();
        assert_eq!(unwrap_doc(Ok(output)), "HELLO WORLD");
        let output = registry.run("Case", "title", &ctx("HELLO WORLD")).unwrap();
        assert_eq!(unwrap_doc(Ok(output)), "Hello World");
    }

    #[test]
    fn unknown_plugin_and_command_error() {
        let registry = registry_with_builtins();
        assert!(registry.run("Nope", "x", &ctx("x")).is_err());
        assert!(registry.run("Case", "nope", &ctx("x")).is_err());
    }
}
