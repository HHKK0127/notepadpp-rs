//! Font discovery and registration for the chrome UI.
//!
//! On WSL, fonts under `/mnt/c/Windows/Fonts` are not indexed by fontconfig,
//! so Japanese (and other CJK) UI strings render as missing-glyph boxes. At
//! startup we register a few CJK faces from there when the system font
//! database has none, and pick a primary UI family that actually exists.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::OnceLock;

use gpui::{Font, SharedString, TextSystem};

use crate::editor_view::fallback_fonts;

/// Preferred primary families for the chrome UI, in order of preference.
const UI_PRIMARY_FAMILIES: &[&str] = &["Ubuntu", "DejaVu Sans", "Noto Sans", "Segoe UI", "Arial"];

/// Concrete families used when a generic (or missing) family is requested.
const MONO_FAMILIES: &[&str] = &[
    "DejaVu Sans Mono",
    "Ubuntu Mono",
    "Liberation Mono",
    "Noto Sans Mono",
    "Consolas",
    "Courier New",
];
const SANS_FAMILIES: &[&str] = &["Ubuntu", "DejaVu Sans", "Noto Sans", "Segoe UI", "Arial"];
const SERIF_FAMILIES: &[&str] = &[
    "DejaVu Serif",
    "Ubuntu Serif",
    "Liberation Serif",
    "Noto Serif",
    "Times New Roman",
];

/// Family names that indicate a CJK-capable font is already installed.
const CJK_PROBE_FAMILIES: &[&str] = &[
    "Noto Sans CJK JP",
    "Noto Sans Mono CJK JP",
    "Noto Sans JP",
    "IPAGothic",
    "IPAPGothic",
    "Meiryo",
    "Yu Gothic",
    "MS Gothic",
    "Malgun Gothic",
    "Microsoft YaHei",
    "SimSun",
];

/// Candidate files per script; the first existing file in each group is used.
const CJK_FONT_GROUPS: &[&[&str]] = &[
    &["meiryo.ttc", "YuGothR.ttc", "msgothic.ttc"],
    &["malgun.ttf"],
    &["msyh.ttc", "simsun.ttc"],
];

static UI_FONT_FAMILY: OnceLock<SharedString> = OnceLock::new();
static AVAILABLE_FAMILIES: OnceLock<HashSet<String>> = OnceLock::new();

/// Register CJK fonts when the system has none and choose the UI font family.
///
/// Must be called once during application startup before the first window is
/// opened.
pub fn init_fonts(text_system: &TextSystem) {
    let names = text_system.all_font_names();
    let has_cjk = names
        .iter()
        .any(|name| CJK_PROBE_FAMILIES.contains(&name.as_str()));
    if !has_cjk {
        let fonts = load_cjk_fonts();
        if !fonts.is_empty() {
            let _ = text_system.add_fonts(fonts);
        }
    }
    let names = text_system.all_font_names();
    let family = select_primary_family(&names);
    let _ = UI_FONT_FAMILY.set(SharedString::from(family));
    let _ = AVAILABLE_FAMILIES.set(names.into_iter().collect());
}

/// Resolve `requested` to an installed family, mapping generic names such as
/// `monospace` and unknown families (e.g. `Consolas` on Linux) to a concrete
/// installed fallback so the user fallback chain is preserved.
pub fn resolve_family(requested: &str) -> SharedString {
    let requested = requested.trim();
    let Some(available) = AVAILABLE_FAMILIES.get() else {
        return SharedString::from(requested.to_string());
    };
    if !requested.is_empty() && available.contains(requested) {
        return SharedString::from(requested.to_string());
    }
    let candidates = match requested {
        "serif" => SERIF_FAMILIES,
        "sans-serif" => SANS_FAMILIES,
        _ => MONO_FAMILIES,
    };
    let family = candidates
        .iter()
        .find(|candidate| available.contains(**candidate))
        .copied()
        .unwrap_or(requested);
    SharedString::from(family.to_string())
}

/// Monospace font with the shared CJK fallback chain (text inputs, hit-testing).
pub fn mono_font() -> Font {
    Font {
        family: resolve_family("monospace"),
        fallbacks: Some(fallback_fonts()),
        ..Font::default()
    }
}

/// All installed font families, sorted (case-insensitive) and de-duplicated.
/// Empty until [`init_fonts`] has run.
pub fn available_families() -> Vec<String> {
    let Some(set) = AVAILABLE_FAMILIES.get() else {
        return Vec::new();
    };
    let mut names: Vec<String> = set.iter().cloned().collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// Font for chrome UI text: an installed primary family plus the shared CJK
/// fallback chain.
pub fn ui_font() -> Font {
    let family = UI_FONT_FAMILY
        .get()
        .cloned()
        .unwrap_or_else(|| SharedString::from(".SystemUIFont"));
    Font {
        family,
        fallbacks: Some(fallback_fonts()),
        ..Font::default()
    }
}

/// Pick the first preferred primary family present in `available`.
fn select_primary_family(available: &[String]) -> String {
    UI_PRIMARY_FAMILIES
        .iter()
        .find(|candidate| available.iter().any(|name| name == *candidate))
        .map(|family| (*family).to_string())
        .unwrap_or_else(|| ".SystemUIFont".to_string())
}

/// Directories that may hold Windows fonts (WSL, or a native Windows `WINDIR`).
fn windows_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(windir) = std::env::var_os("WINDIR") {
        dirs.push(PathBuf::from(windir).join("Fonts"));
    }
    dirs.push(PathBuf::from("/mnt/c/Windows/Fonts"));
    dirs
}

/// Read CJK font files from the first Windows fonts directory that has any.
fn load_cjk_fonts() -> Vec<Cow<'static, [u8]>> {
    for dir in windows_font_dirs() {
        if !dir.is_dir() {
            continue;
        }
        let mut fonts = Vec::new();
        for group in CJK_FONT_GROUPS {
            for name in *group {
                if let Ok(bytes) = std::fs::read(dir.join(name)) {
                    fonts.push(Cow::Owned(bytes));
                    break;
                }
            }
        }
        if !fonts.is_empty() {
            return fonts;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_first_available_primary_family() {
        let available = vec!["DejaVu Sans".to_string(), "Ubuntu".to_string()];
        assert_eq!(select_primary_family(&available), "Ubuntu");
        let available = vec!["DejaVu Sans".to_string()];
        assert_eq!(select_primary_family(&available), "DejaVu Sans");
        assert_eq!(select_primary_family(&[]), ".SystemUIFont");
    }
}
