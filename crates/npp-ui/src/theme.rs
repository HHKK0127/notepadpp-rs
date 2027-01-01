//! Colour palettes and runtime theme selection (light / dark / follow system).
//!
//! Widgets read colours through the accessor functions (for example
//! [`chrome_bg`]) instead of constants so switching the active theme updates
//! the whole UI on the next redraw. The active palette is process-global
//! because GPUI renders every view on the UI thread.

use std::sync::atomic::{AtomicBool, Ordering};

use npp_core::config::ThemeMode;

/// One complete set of UI colours. Values are `0xRRGGBB` or `0xRRGGBBAA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub editor_bg: u32,
    pub editor_fg: u32,
    pub active_line: u32,
    pub selection: u32,
    pub cursor: u32,
    pub gutter_bg: u32,
    pub gutter_fg: u32,
    pub gutter_active_fg: u32,
    pub chrome_bg: u32,
    pub chrome_border: u32,
    pub tab_active_bg: u32,
    pub tab_inactive_bg: u32,
    pub status_bg: u32,
    pub text: u32,
    pub text_muted: u32,
    pub accent: u32,
    pub search_match: u32,
    pub search_current: u32,
    pub mark: u32,
    pub smart_highlight: u32,
    pub change_mark: u32,
    pub panel_bg: u32,
    pub surface: u32,
    pub surface_alt: u32,
    pub hover_bg: u32,
    pub chip_active_bg: u32,
    pub diff_insert_bg: u32,
    pub diff_delete_bg: u32,
    pub danger_bg: u32,
    pub spell_error: u32,
}

/// Classic light palette (Notepad++ default).
pub const LIGHT: Palette = Palette {
    editor_bg: 0xFFFFFF,
    editor_fg: 0x000000,
    active_line: 0xE8F2FE33,
    selection: 0x2F6FDE40,
    cursor: 0x000000,
    gutter_bg: 0xF0F0F0,
    gutter_fg: 0x909090,
    gutter_active_fg: 0x202020,
    chrome_bg: 0xF3F3F3,
    chrome_border: 0xD0D0D0,
    tab_active_bg: 0xFFFFFF,
    tab_inactive_bg: 0xE4E4E4,
    status_bg: 0xECECEC,
    text: 0x1E1E1E,
    text_muted: 0x606060,
    accent: 0x2F6FDE,
    search_match: 0xFFE97A99,
    search_current: 0xFFB347CC,
    mark: 0xFFF176AA,
    smart_highlight: 0x8AB4F855,
    change_mark: 0xF0A030,
    panel_bg: 0xF3F3F3,
    surface: 0xFFFFFF,
    surface_alt: 0xF7F7F7,
    hover_bg: 0xE0ECFF,
    chip_active_bg: 0xDCE8FF,
    diff_insert_bg: 0xE7F7E7,
    diff_delete_bg: 0xFBE7E7,
    danger_bg: 0xFFE0E0,
    spell_error: 0xD03030,
};

/// Dark palette (approximates Notepad++'s dark mode).
pub const DARK: Palette = Palette {
    editor_bg: 0x1E1E1E,
    editor_fg: 0xD4D4D4,
    active_line: 0xFFFFFF10,
    selection: 0x264F78AA,
    cursor: 0xFFFFFF,
    gutter_bg: 0x252526,
    gutter_fg: 0x858585,
    gutter_active_fg: 0xC6C6C6,
    chrome_bg: 0x2D2D30,
    chrome_border: 0x3E3E42,
    tab_active_bg: 0x1E1E1E,
    tab_inactive_bg: 0x2D2D30,
    status_bg: 0x252526,
    text: 0xE0E0E0,
    text_muted: 0xA0A0A0,
    accent: 0x4A9EFF,
    search_match: 0xE8C54766,
    search_current: 0xFFB347AA,
    mark: 0xFFF17688,
    smart_highlight: 0x8AB4F844,
    change_mark: 0xF0A030,
    panel_bg: 0x252526,
    surface: 0x2D2D30,
    surface_alt: 0x3A3A3D,
    hover_bg: 0x3A4A66,
    chip_active_bg: 0x2F4468,
    diff_insert_bg: 0x203A20,
    diff_delete_bg: 0x3A2020,
    danger_bg: 0x5A2A2A,
    spell_error: 0xFF6B6B,
};

static DARK_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether `mode` resolves to the dark palette given the OS appearance.
pub fn resolves_to_dark(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => system_dark,
    }
}

/// Activate the palette for `mode`. `system_dark` is only consulted for
/// [`ThemeMode::System`].
pub fn apply(mode: ThemeMode, system_dark: bool) {
    DARK_ACTIVE.store(resolves_to_dark(mode, system_dark), Ordering::Relaxed);
}

/// Whether the dark palette is currently active.
pub fn is_dark() -> bool {
    DARK_ACTIVE.load(Ordering::Relaxed)
}

/// The active palette.
pub fn palette() -> &'static Palette {
    if is_dark() { &DARK } else { &LIGHT }
}

/// Relative luminance (WCAG) of a packed `0xRRGGBB` colour.
fn relative_luminance(color: u32) -> f32 {
    let channel = |shift: u32| {
        let c = ((color >> shift) & 0xFF) as f32 / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/// Page background/foreground from a style theme's `<GlobalStyles>`
/// `Default Style`, falling back to the active UI palette.
fn theme_page_colors(table: &npp_core::StyleTable, fallback: &Palette) -> Option<(u32, u32)> {
    let style = table.global("Default Style")?;
    if style.bg_color.is_none() && style.fg_color.is_none() {
        return None;
    }
    Some((
        style.bg_color.unwrap_or(fallback.editor_bg),
        style.fg_color.unwrap_or(fallback.editor_fg),
    ))
}

fn active_syntax_page_colors() -> Option<(u32, u32)> {
    if npp_core::active_theme_name() == npp_core::style::DEFAULT_THEME_NAME {
        return None;
    }
    theme_page_colors(npp_core::StyleTable::active(), palette())
}

/// Whether the active syntax background is dark. This follows the active
/// syntax theme even when the UI palette uses the opposite mode.
pub fn syntax_is_dark() -> bool {
    relative_luminance(editor_bg()) < 0.5
}

/// Adapt a syntax foreground to `background` without touching global state.
fn adapt_syntax_foreground_on(color: u32, background: u32) -> u32 {
    if relative_luminance(background) >= 0.5 {
        return color;
    }
    crate::oklab::lighten(color, 0.72)
}

/// Brighten dark syntax colours so they stay readable on the dark editor
/// background, keeping hue and chroma (Oklab lightness). Light-background
/// colours are returned unchanged.
pub fn adapt_syntax_color(color: u32) -> u32 {
    adapt_syntax_foreground_on(color, editor_bg())
}

/// Maximum Oklab lightness of an explicit syntax background in dark mode.
/// Dark enough to sit behind foregrounds brightened by
/// [`adapt_syntax_color_on_background`] (WCAG AA contrast >= 4.5:1) while
/// remaining visibly lighter than the dark editor background.
const DARK_SYNTAX_BG_MAX_LIGHTNESS: f32 = 0.32;

/// Minimum Oklab lightness for foreground colours drawn over an explicit
/// syntax background in dark mode. Higher than [`adapt_syntax_color`]'s
/// target so tokens keep WCAG AA contrast against the highlighted background.
const DARK_SYNTAX_FG_ON_BG_LIGHTNESS: f32 = 0.85;

/// Adapt an explicit syntax background colour (a `WordsStyle` `bgColor` that
/// differs from its lexer's `DEFAULT` background) to the active theme.
///
/// Light-theme colours are returned unchanged. In dark mode bright pastel
/// backgrounds from the light style table (e.g. HTML/XML `ENTITY`'s
/// `FEFDE0`) are darkened while keeping their hue and chroma, so foreground
/// colours adapted by [`adapt_syntax_color_on_background`] remain readable.
pub fn adapt_syntax_background_color(color: u32) -> u32 {
    if !syntax_is_dark() {
        return color;
    }
    crate::oklab::darken(color, DARK_SYNTAX_BG_MAX_LIGHTNESS)
}

/// Brighten dark syntax foreground colours drawn over an explicit syntax
/// background in dark mode, preserving hue and chroma. Light-theme colours
/// are returned unchanged.
pub fn adapt_syntax_color_on_background(color: u32) -> u32 {
    if !syntax_is_dark() {
        return color;
    }
    crate::oklab::lighten(color, DARK_SYNTAX_FG_ON_BG_LIGHTNESS)
}

/// Editor page background: the active syntax theme's `Default Style` when a
/// named theme is selected, otherwise the active UI palette.
pub fn editor_bg() -> u32 {
    active_syntax_page_colors()
        .map(|(bg, _)| bg)
        .unwrap_or_else(|| palette().editor_bg)
}

/// Editor default foreground, matching [`editor_bg`].
pub fn editor_fg() -> u32 {
    active_syntax_page_colors()
        .map(|(_, fg)| fg)
        .unwrap_or_else(|| palette().editor_fg)
}
pub fn active_line() -> u32 {
    palette().active_line
}
pub fn selection() -> u32 {
    palette().selection
}
pub fn cursor() -> u32 {
    palette().cursor
}
pub fn gutter_bg() -> u32 {
    palette().gutter_bg
}
pub fn gutter_fg() -> u32 {
    palette().gutter_fg
}
pub fn gutter_active_fg() -> u32 {
    palette().gutter_active_fg
}
pub fn chrome_bg() -> u32 {
    palette().chrome_bg
}
pub fn chrome_border() -> u32 {
    palette().chrome_border
}
pub fn tab_active_bg() -> u32 {
    palette().tab_active_bg
}
pub fn tab_inactive_bg() -> u32 {
    palette().tab_inactive_bg
}
pub fn status_bg() -> u32 {
    palette().status_bg
}
pub fn text() -> u32 {
    palette().text
}
pub fn text_muted() -> u32 {
    palette().text_muted
}
pub fn accent() -> u32 {
    palette().accent
}
pub fn search_match() -> u32 {
    palette().search_match
}
pub fn search_current() -> u32 {
    palette().search_current
}
pub fn mark() -> u32 {
    palette().mark
}
pub fn smart_highlight() -> u32 {
    palette().smart_highlight
}
pub fn change_mark() -> u32 {
    palette().change_mark
}
pub fn panel_bg() -> u32 {
    palette().panel_bg
}
pub fn surface() -> u32 {
    palette().surface
}
pub fn surface_alt() -> u32 {
    palette().surface_alt
}
pub fn hover_bg() -> u32 {
    palette().hover_bg
}
pub fn chip_active_bg() -> u32 {
    palette().chip_active_bg
}
pub fn diff_insert_bg() -> u32 {
    palette().diff_insert_bg
}
pub fn diff_delete_bg() -> u32 {
    palette().diff_delete_bg
}
pub fn danger_bg() -> u32 {
    palette().danger_bg
}
pub fn spell_error() -> u32 {
    palette().spell_error
}

/// Serialises unit tests that mutate or assert on the process-global active
/// palette.
#[cfg(test)]
pub(crate) fn theme_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    /// Serialises tests that mutate the process-global active palette.
    fn palette_lock() -> MutexGuard<'static, ()> {
        theme_test_lock()
    }

    fn channel_sum(color: u32) -> u32 {
        ((color >> 16) & 0xFF) + ((color >> 8) & 0xFF) + (color & 0xFF)
    }

    #[test]
    fn mode_resolution() {
        assert!(!resolves_to_dark(ThemeMode::Light, true));
        assert!(resolves_to_dark(ThemeMode::Dark, false));
        assert!(!resolves_to_dark(ThemeMode::System, false));
        assert!(resolves_to_dark(ThemeMode::System, true));
    }

    #[test]
    fn palette_switch_updates_accessors() {
        let _guard = palette_lock();
        // This test mutates process-global state; restore the default after.
        apply(ThemeMode::Dark, false);
        assert!(is_dark());
        assert_eq!(editor_bg(), DARK.editor_bg);
        assert_ne!(chrome_bg(), LIGHT.chrome_bg);
        apply(ThemeMode::Light, true);
        assert!(!is_dark());
        assert_eq!(editor_bg(), LIGHT.editor_bg);
    }

    #[test]
    fn syntax_colors_brighten_only_in_dark_mode() {
        let _guard = palette_lock();
        apply(ThemeMode::Light, false);
        assert_eq!(adapt_syntax_color(0x000080), 0x000080);
        apply(ThemeMode::Dark, false);
        let adapted = adapt_syntax_color(0x000080);
        assert_ne!(adapted, 0x000080);
        let lum = ((adapted >> 16) & 0xFF) + ((adapted >> 8) & 0xFF) + (adapted & 0xFF);
        assert!(lum > 300, "expected a brighter colour, got {adapted:06X}");
        assert_eq!(adapt_syntax_color(0xFFCC00), 0xFFCC00);
        apply(ThemeMode::Light, false);
    }

    #[test]
    fn syntax_backgrounds_darken_only_in_dark_mode() {
        let _guard = palette_lock();
        let pastel = 0xFEFDE0;
        apply(ThemeMode::Light, false);
        assert_eq!(adapt_syntax_background_color(pastel), pastel);
        apply(ThemeMode::Dark, false);
        let dark_bg = adapt_syntax_background_color(pastel);
        assert_ne!(dark_bg, pastel);
        assert!(
            channel_sum(dark_bg) < channel_sum(pastel),
            "dark background should be darker: {dark_bg:06X}"
        );
        assert!(
            channel_sum(dark_bg) > channel_sum(DARK.editor_bg),
            "highlight should stay visible above the editor background: {dark_bg:06X}"
        );
        let adapted_fg = adapt_syntax_color(0x000000);
        assert!(
            channel_sum(dark_bg) < channel_sum(adapted_fg),
            "foreground should remain lighter than the background: {dark_bg:06X} vs {adapted_fg:06X}"
        );
        // Already-dark backgrounds are left alone.
        assert_eq!(adapt_syntax_background_color(0x202020), 0x202020);
        apply(ThemeMode::Light, false);
    }

    fn relative_luminance(color: u32) -> f64 {
        let channel = |shift: u32| {
            let c = ((color >> shift) & 0xFF) as f64 / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    fn contrast_ratio(a: u32, b: u32) -> f64 {
        let (la, lb) = (relative_luminance(a), relative_luminance(b));
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn syntax_theme_page_colors_drive_editor_background() {
        let monokai = npp_core::load_theme("Monokai");
        let (bg, fg) = theme_page_colors(&monokai, &LIGHT).expect("Monokai Default Style");
        assert_eq!(bg, 0x272822);
        assert_eq!(fg, 0xF8F8F2);
        // A dark syntax theme stays readable with the light UI palette.
        assert!(contrast_ratio(fg, bg) > 10.0);
        assert!(relative_luminance(bg) < 0.5);

        let solarized_light = npp_core::load_theme("Solarized-light");
        let (bg, fg) =
            theme_page_colors(&solarized_light, &DARK).expect("Solarized-light Default Style");
        assert_eq!(bg, 0xFDF6E3);
        assert_eq!(fg, 0x657B83);
        // A light syntax theme must not be darkened just because the UI is dark.
        let adapted = adapt_syntax_foreground_on(fg, bg);
        assert_eq!(adapted, fg);
        assert!(contrast_ratio(adapted, bg) > 4.0);
        assert!(relative_luminance(bg) >= 0.5);

        // Monokai colours are adapted against its own dark page background.
        let monokai_comment = 0x75715E;
        let adapted_comment = adapt_syntax_foreground_on(monokai_comment, 0x272822);
        assert!(
            contrast_ratio(adapted_comment, 0x272822) > contrast_ratio(monokai_comment, 0x272822)
        );
    }

    #[test]
    fn dark_syntax_backgrounds_keep_wcag_contrast_with_foregrounds() {
        let _guard = palette_lock();
        apply(ThemeMode::Dark, false);
        // Representative styled foreground/background pairs from
        // stylers.model.xml: ENTITY, SGML COMMAND, PARAM, SCALAR, HERE Q.
        let pairs = [
            (0x000000, 0xFEFDE0),
            (0x0000FF, 0xCFE2F7),
            (0x008080, 0x00FFFF),
            (0xFF8040, 0xFFFFD9),
            (0xFF0000, 0xFFFF80),
        ];
        for (fg, bg) in pairs {
            let adapted_fg = adapt_syntax_color_on_background(fg);
            let adapted_bg = adapt_syntax_background_color(bg);
            let ratio = contrast_ratio(adapted_fg, adapted_bg);
            assert!(
                ratio >= 4.5,
                "insufficient contrast for fg {fg:06X} on bg {bg:06X}: \
                 {adapted_fg:06X} on {adapted_bg:06X} = {ratio:.2}"
            );
            let editor_ratio = contrast_ratio(adapted_bg, DARK.editor_bg);
            assert!(
                editor_ratio > 1.05,
                "background {adapted_bg:06X} should stand out from editor background"
            );
        }
        apply(ThemeMode::Light, false);
    }
}
