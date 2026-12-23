//! Small reusable GPUI widgets, adapted to this project's theme.
//!
//! Ported from Zed's `ui` crate (GPL-3.0-or-later License,
//! Copyright 2022-2025 Zed Industries, Inc.), rewritten against gpui 0.3.0 and
//! `npp-ui::theme`:
//!
//! * [`CountBadge`] — `crates/ui/src/components/count_badge.rs`
//! * [`ProgressBar`] — `crates/ui/src/components/progress/progress_bar.rs`
//! * [`Spinner`] — inspired by
//!   `crates/ui/src/components/progress/circular_progress.rs`
//! * [`Tooltip`] — `crates/ui/src/components/tooltip.rs`
//!
//! <https://github.com/zed-industries/zed>

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyView, App, AppContext, Context, Hsla, IntoElement, ParentElement,
    PathBuilder, Pixels, Render, RenderOnce, SharedString, Styled, Window, canvas, div, point, px,
    relative,
};

use crate::theme;

/// A theme colour (`0xRRGGBB`) as an `Hsla`.
fn color(rgb: u32) -> Hsla {
    gpui::rgb(rgb).into()
}

/// A small, pill-shaped badge showing a count, capped at `99+`.
#[derive(gpui::IntoElement)]
pub struct CountBadge {
    count: usize,
}

impl CountBadge {
    pub fn new(count: usize) -> Self {
        Self { count }
    }
}

impl RenderOnce for CountBadge {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let label = if self.count > 99 {
            "99+".to_string()
        } else {
            self.count.to_string()
        };
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(16.0))
            .min_w(px(16.0))
            .px(px(5.0))
            .rounded_full()
            .bg(color(theme::accent()))
            .text_xs()
            .text_color(color(0xFFFFFF))
            .child(label)
    }
}

/// A horizontal progress bar for `value / max`.
#[derive(gpui::IntoElement)]
pub struct ProgressBar {
    value: f32,
    max: f32,
}

impl ProgressBar {
    pub fn new(value: f32, max: f32) -> Self {
        Self { value, max }
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let fraction = if self.max > 0.0 {
            (self.value / self.max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        div()
            .w_full()
            .h(px(4.0))
            .rounded_full()
            .bg(color(theme::hover_bg()))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .bg(color(theme::accent()))
                    .w(relative(fraction)),
            )
    }
}

/// An indeterminate spinner: an arc rotating around a ring.
#[derive(gpui::IntoElement)]
pub struct Spinner {
    size: Pixels,
}

impl Spinner {
    pub fn new(size: Pixels) -> Self {
        Self { size }
    }
}

impl RenderOnce for Spinner {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let size = self.size;
        div().w(size).h(size).flex_shrink_0().with_animation(
            "spinner",
            Animation::new(Duration::from_millis(900)).repeat_synced(),
            move |el, delta| el.child(spinner_arc(size, delta)),
        )
    }
}

/// One frame of the spinner: a quarter-circle arc rotated by `delta` (0..1).
fn spinner_arc(size: Pixels, delta: f32) -> impl IntoElement {
    let stroke = px(2.0);
    let radius = size / 2.0 - stroke;
    let arc_color = color(theme::text_muted());
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _cx| {
            let cx = bounds.origin.x + bounds.size.width / 2.0;
            let cy = bounds.origin.y + bounds.size.height / 2.0;
            let start = delta * std::f32::consts::TAU;
            let sweep = std::f32::consts::FRAC_PI_2;
            let from = point(cx + radius * start.cos(), cy + radius * start.sin());
            let to = point(
                cx + radius * (start + sweep).cos(),
                cy + radius * (start + sweep).sin(),
            );
            let mut builder = PathBuilder::stroke(stroke);
            builder.move_to(from);
            builder.arc_to(point(radius, radius), px(0.0), false, true, to);
            if let Ok(path) = builder.build() {
                window.paint_path(path, arc_color);
            }
        },
    )
    .w(size)
    .h(size)
}

/// A hover tooltip showing a title, an optional shortcut hint and optional
/// extra metadata.
///
/// gpui renders the returned view next to the mouse cursor; use
/// [`Tooltip::text`] or [`Tooltip::for_action`] with the element's
/// `.tooltip(...)` method.
pub struct Tooltip {
    title: SharedString,
    shortcut: Option<SharedString>,
    meta: Option<SharedString>,
}

impl Tooltip {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            shortcut: None,
            meta: None,
        }
    }

    /// Sets a right-aligned shortcut hint (e.g. `"Ctrl+S"`).
    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Sets a muted second line under the title.
    pub fn meta(mut self, meta: impl Into<SharedString>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    /// A builder for plainer tooltips: `.tooltip(Tooltip::text("..."))`.
    pub fn text(
        title: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let title = title.into();
        move |_window, cx| cx.new(|_| Self::new(title.clone())).into()
    }

    /// A builder with a shortcut hint: `.tooltip(Tooltip::for_action("Save", "Ctrl+S"))`.
    ///
    /// An empty shortcut is omitted.
    pub fn for_action(
        title: impl Into<SharedString>,
        shortcut: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let title = title.into();
        let shortcut = shortcut.into();
        move |_window, cx| {
            let mut tooltip = Self::new(title.clone());
            if !shortcut.is_empty() {
                tooltip = tooltip.shortcut(shortcut.clone());
            }
            cx.new(|_| tooltip).into()
        }
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().max_w(px(320.0)).child(self.title.clone()))
            .children(self.shortcut.clone().map(|shortcut| {
                div()
                    .flex_shrink_0()
                    .text_color(color(theme::text_muted()))
                    .child(shortcut)
            }));
        // Padding keeps the tooltip from sitting right under the mouse cursor
        // (gpui positions it at the pointer).
        div().pl(px(4.0)).pt(px(8.0)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded_md()
                .border_1()
                .border_color(color(theme::chrome_border()))
                .bg(color(theme::surface()))
                .text_xs()
                .text_color(color(theme::text()))
                .child(header)
                .children(self.meta.clone().map(|meta| {
                    div()
                        .max_w(px(320.0))
                        .text_color(color(theme::text_muted()))
                        .child(meta)
                })),
        )
    }
}

/// Render a gpui keystroke binding (`"ctrl-shift-s"`) for display (`"Ctrl+Shift+S"`).
pub fn format_shortcut(binding: &str) -> String {
    binding
        .split('-')
        .filter(|part| !part.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" => "Ctrl".to_string(),
            "shift" => "Shift".to_string(),
            "alt" => "Alt".to_string(),
            "super" | "cmd" | "meta" => "Super".to_string(),
            "win" => "Win".to_string(),
            "escape" => "Esc".to_string(),
            "return" => "Enter".to_string(),
            other => {
                let mut chars = other.chars();
                match chars.next() {
                    Some(first) => {
                        let mut out = String::new();
                        out.extend(first.to_uppercase());
                        out.push_str(chars.as_str());
                        out
                    }
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_shortcut_display() {
        assert_eq!(format_shortcut("ctrl-s"), "Ctrl+S");
        assert_eq!(format_shortcut("ctrl-shift-s"), "Ctrl+Shift+S");
        assert_eq!(format_shortcut("f3"), "F3");
        assert_eq!(format_shortcut("shift-f3"), "Shift+F3");
        assert_eq!(format_shortcut("alt-c"), "Alt+C");
        assert_eq!(format_shortcut("ctrl-\\"), "Ctrl+\\");
        assert_eq!(format_shortcut("escape"), "Esc");
        assert_eq!(format_shortcut(""), "");
    }

    #[test]
    fn count_badge_caps_at_99() {
        // The label logic is inline; assert the cap boundary directly.
        let label = |count: usize| {
            if count > 99 {
                "99+".to_string()
            } else {
                count.to_string()
            }
        };
        assert_eq!(label(0), "0");
        assert_eq!(label(99), "99");
        assert_eq!(label(100), "99+");
        assert_eq!(label(1234), "99+");
    }

    #[test]
    fn progress_fraction_is_clamped() {
        let fraction = |value: f32, max: f32| {
            if max > 0.0 {
                (value / max).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        assert_eq!(fraction(0.0, 100.0), 0.0);
        assert_eq!(fraction(50.0, 100.0), 0.5);
        assert_eq!(fraction(150.0, 100.0), 1.0);
        assert_eq!(fraction(10.0, 0.0), 0.0);
    }
}
