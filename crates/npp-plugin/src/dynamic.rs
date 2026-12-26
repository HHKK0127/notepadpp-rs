//! Dynamic plugin loading via a small C ABI.
//!
//! Plugins are shared libraries (`.so` / `.dylib` / `.dll`) that export
//! `npp_plugin_vtable() -> *const NppPluginVtable`. They are loaded from a
//! directory (by default `~/.config/notepadpp-rs/plugins`) and their commands
//! appear alongside the built-in ones.
//!
//! Loading a shared library is inherently unsafe: a plugin runs with the full
//! privileges of the editor. Only load plugins you trust.

use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};

use libloading::{Library, Symbol};

use crate::{NPP_PLUGIN_ABI_VERSION, NPP_PLUGIN_ENTRY, NppPluginVtable};

/// One loaded dynamic plugin.
pub struct DynamicPlugin {
    name: String,
    commands: Vec<(String, String)>,
    vtable: NppPluginVtable,
    /// Keeps the library mapped for the plugin's lifetime.
    _lib: Library,
}

/// All dynamic plugins found in a directory.
#[derive(Default)]
pub struct DynamicPlugins {
    plugins: Vec<DynamicPlugin>,
    errors: Vec<String>,
}

impl DynamicPlugins {
    /// Load every shared library in `dir` (missing directory = none).
    pub fn load_dir(dir: &Path) -> Self {
        let mut plugins = Vec::new();
        let mut errors = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    matches!(
                        p.extension().and_then(|e| e.to_str()),
                        Some("so") | Some("dylib") | Some("dll")
                    )
                })
                .collect();
            paths.sort();
            for path in paths {
                match Self::load_one(&path) {
                    Ok(plugin) => plugins.push(plugin),
                    Err(err) => errors.push(format!("{}: {err}", path.display())),
                }
            }
        }
        Self { plugins, errors }
    }

    fn load_one(path: &Path) -> Result<DynamicPlugin, String> {
        // SAFETY: the caller opted into running arbitrary plugin code.
        unsafe {
            let lib = Library::new(path).map_err(|e| e.to_string())?;
            let entry: Symbol<unsafe extern "C" fn() -> *const NppPluginVtable> = lib
                .get(NPP_PLUGIN_ENTRY)
                .map_err(|e| format!("missing npp_plugin_vtable: {e}"))?;
            let ptr = entry();
            if ptr.is_null() {
                return Err("npp_plugin_vtable returned null".to_string());
            }
            let vtable = *ptr;
            if vtable.abi_version != NPP_PLUGIN_ABI_VERSION {
                return Err(format!(
                    "ABI version {} != {}",
                    vtable.abi_version, NPP_PLUGIN_ABI_VERSION
                ));
            }
            if vtable.command_id.is_none() || vtable.command_label.is_none() || vtable.run.is_none()
            {
                return Err("vtable contains a null function pointer".to_string());
            }
            let (Some(command_id), Some(command_label)) = (vtable.command_id, vtable.command_label)
            else {
                return Err("vtable contains a null function pointer".to_string());
            };
            if vtable.command_count == 0 || vtable.command_count > 4096 {
                return Err(format!("invalid command_count {}", vtable.command_count));
            }
            let name = if vtable.name.is_null() {
                path.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            } else {
                CStr::from_ptr(vtable.name).to_string_lossy().into_owned()
            };
            let mut commands = Vec::new();
            for i in 0..vtable.command_count {
                let id_ptr = command_id(i);
                let label_ptr = command_label(i);
                if id_ptr.is_null() || label_ptr.is_null() {
                    continue;
                }
                commands.push((
                    CStr::from_ptr(id_ptr).to_string_lossy().into_owned(),
                    CStr::from_ptr(label_ptr).to_string_lossy().into_owned(),
                ));
            }
            Ok(DynamicPlugin {
                name,
                commands,
                vtable,
                _lib: lib,
            })
        }
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// Load errors (shown once at startup).
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// `(plugin, command_id, label)` for every dynamic command.
    pub fn commands(&self) -> Vec<(String, String, String)> {
        self.plugins
            .iter()
            .flat_map(|plugin| {
                plugin
                    .commands
                    .iter()
                    .map(move |(id, label)| (plugin.name.clone(), id.clone(), label.clone()))
            })
            .collect()
    }

    /// Run a dynamic command on `input`, returning the transformed text.
    pub fn run(&self, plugin: &str, command: &str, input: &str) -> Option<String> {
        let plugin = self.plugins.iter().find(|p| p.name == plugin)?;
        let id = CString::new(command).ok()?;
        let run = plugin.vtable.run?;
        // SAFETY: the vtable was validated when the plugin was loaded.
        unsafe {
            let required = run(
                id.as_ptr(),
                input.as_ptr(),
                input.len(),
                std::ptr::null_mut(),
                0,
            );
            if required < 0 {
                return None;
            }
            let mut buf = vec![0u8; required as usize];
            let written = run(
                id.as_ptr(),
                input.as_ptr(),
                input.len(),
                buf.as_mut_ptr(),
                buf.len(),
            );
            if written < 0 {
                return None;
            }
            buf.truncate(written as usize);
            Some(String::from_utf8_lossy(&buf).into_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_directory_is_empty() {
        let plugins = DynamicPlugins::load_dir(Path::new("/nonexistent/notepadpp-rs/plugins"));
        assert!(plugins.is_empty());
        assert!(plugins.errors().is_empty());
        assert!(plugins.commands().is_empty());
        assert!(plugins.run("nope", "nope", "x").is_none());
    }
}
