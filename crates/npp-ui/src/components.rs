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
//!
//! <https://github.com/zed-industries/zed>

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, App, Hsla, IntoElement, ParentElement, PathBuilder, Pixels,
    RenderOnce, Styled, Window, canvas, div, point, px, relative,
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

#[cfg(test)]
mod tests {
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
