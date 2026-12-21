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
    pub command_id: unsafe extern "C" fn(u32) -> *const std::os::raw::c_char,
    /// Command label at `index` (NUL-terminated UTF-8).
    pub command_label: unsafe extern "C" fn(u32) -> *const std::os::raw::c_char,
    /// Transform the input text.
    pub run: unsafe extern "C" fn(
        *const std::os::raw::c_char,
        *const u8,
        usize,
        *mut u8,
        usize,
    ) -> isize,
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

/// What a plugin command may read and modify.
pub struct PluginContext<'a> {
    /// The current document text (LF-normalized). Plugins may replace it.
    pub text: &'a mut String,
    /// The document's file name, if any.
    pub file_name: Option<String>,
    /// The detected language model name (e.g. `"cpp"`).
    pub language: String,
    /// Optional selected text (character range) if the host provides it.
    pub selection: Option<String>,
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
    fn run(&self, command_id: &str, ctx: &mut PluginContext) -> Result<(), String>;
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

    /// Run a command by plugin name and command id.
    pub fn run(
        &self,
        plugin_name: &str,
        command_id: &str,
        ctx: &mut PluginContext,
    ) -> Result<(), String> {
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

    fn run(&self, command_id: &str, ctx: &mut PluginContext) -> Result<(), String> {
        match command_id {
            "trim_trailing" => *ctx.text = map_lines(ctx.text, |l| l.trim_end().to_string()),
            "trim_leading" => *ctx.text = map_lines(ctx.text, |l| l.trim_start().to_string()),
            "trim_both" => *ctx.text = map_lines(ctx.text, |l| l.trim().to_string()),
            "tabs_to_spaces" => *ctx.text = ctx.text.replace('\t', "    "),
            "spaces_to_tabs" => *ctx.text = ctx.text.replace("    ", "\t"),
            other => return Err(format!("unknown command: {other}")),
        }
        Ok(())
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
            PluginCommand::new("dedupe", "Remove Duplicate Lines"),
        ]
    }

    fn run(&self, command_id: &str, ctx: &mut PluginContext) -> Result<(), String> {
        let had_trailing = ctx.text.ends_with('\n');
        let mut lines: Vec<&str> = ctx.text.lines().collect();
        match command_id {
            "sort_asc" => lines.sort_unstable(),
            "sort_desc" => lines.sort_unstable_by(|a, b| b.cmp(a)),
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
        *ctx.text = out;
        Ok(())
    }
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

    fn run(&self, command_id: &str, ctx: &mut PluginContext) -> Result<(), String> {
        match command_id {
            "upper" => *ctx.text = ctx.text.to_uppercase(),
            "lower" => *ctx.text = ctx.text.to_lowercase(),
            "title" => *ctx.text = map_lines(ctx.text, title_case),
            other => return Err(format!("unknown command: {other}")),
        }
        Ok(())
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

    fn run(&self, command_id: &str, ctx: &mut PluginContext) -> Result<(), String> {
        let had_trailing = ctx.text.ends_with('\n');
        match command_id {
            "number" => {
                *ctx.text = map_lines(ctx.text, |_| String::new());
                let mut out = String::new();
                for (i, line) in ctx.text.lines().enumerate() {
                    out.push_str(&format!("{:>4}  {}\n", i + 1, line));
                }
                *ctx.text = out;
            }
            "reverse" => {
                let mut lines: Vec<&str> = ctx.text.lines().collect();
                lines.reverse();
                let mut out = lines.join("\n");
                if had_trailing {
                    out.push('\n');
                }
                *ctx.text = out;
            }
            "remove_empty" => {
                let lines: Vec<&str> = ctx.text.lines().filter(|l| !l.trim().is_empty()).collect();
                let mut out = lines.join("\n");
                if had_trailing {
                    out.push('\n');
                }
                *ctx.text = out;
            }
            other => return Err(format!("unknown command: {other}")),
        }
        Ok(())
    }
}

fn map_lines(text: &str, f: impl Fn(&str) -> String) -> String {
    let had_trailing = text.ends_with('\n');
    let mut out = text.lines().map(|l| f(l)).collect::<Vec<_>>().join("\n");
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

    fn ctx<'a>(text: &'a mut String) -> PluginContext<'a> {
        PluginContext {
            text,
            file_name: None,
            language: "normal".to_string(),
            selection: None,
        }
    }

    #[test]
    fn registry_lists_builtin_commands() {
        let registry = registry_with_builtins();
        assert!(registry.len() >= 4);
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
        let mut text = "a  \nb\t\nc".to_string();
        registry
            .run("Whitespace", "trim_trailing", &mut ctx(&mut text))
            .unwrap();
        assert_eq!(text, "a\nb\nc");
    }

    #[test]
    fn sort_and_dedupe_lines() {
        let registry = registry_with_builtins();
        let mut text = "b\na\nb\n".to_string();
        registry
            .run("Sort", "sort_asc", &mut ctx(&mut text))
            .unwrap();
        assert_eq!(text, "a\nb\nb\n");
        registry.run("Sort", "dedupe", &mut ctx(&mut text)).unwrap();
        assert_eq!(text, "a\nb\n");
    }

    #[test]
    fn case_conversion() {
        let registry = registry_with_builtins();
        let mut text = "hello world".to_string();
        registry.run("Case", "upper", &mut ctx(&mut text)).unwrap();
        assert_eq!(text, "HELLO WORLD");
        registry.run("Case", "title", &mut ctx(&mut text)).unwrap();
        assert_eq!(text, "Hello World");
    }

    #[test]
    fn unknown_plugin_and_command_error() {
        let registry = registry_with_builtins();
        let mut text = "x".to_string();
        assert!(registry.run("Nope", "x", &mut ctx(&mut text)).is_err());
        assert!(registry.run("Case", "nope", &mut ctx(&mut text)).is_err());
    }
}
