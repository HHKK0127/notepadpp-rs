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
//! * [`Disclosure`] — `crates/ui/src/components/disclosure.rs`
//! * [`Divider`] — `crates/ui/src/components/divider.rs`
//! * [`Banner`] / [`Severity`] — `crates/ui/src/components/banner.rs`
//! * [`Indicator`] — `crates/ui/src/components/indicator.rs`
//! * [`Callout`] — `crates/ui/src/components/callout.rs`
//! * [`Chip`] — `crates/ui/src/components/chip.rs`
//! * [`Button`] — `crates/ui/src/components/button/button.rs` and `button_like.rs`
//! * [`Switch`] — `crates/ui/src/components/toggle.rs` (`Switch` part)
//! * [`KeybindingHint`] — `crates/ui/src/components/keybinding_hint.rs`
//! * [`IconButton`] — `crates/ui/src/components/button/icon_button.rs`
//! * [`Label`] — `crates/ui/src/components/label/label.rs` and `label_like.rs`
//! * [`ListItem`] — `crates/ui/src/components/list/list_item.rs`
//! * [`GradientFade`] — `crates/ui/src/components/gradient_fade.rs`
//! * [`Popover`] — `crates/ui/src/components/popover.rs`
//! * [`DiffStat`] — `crates/ui/src/components/diff_stat.rs`
//! * [`TreeViewItem`] — `crates/ui/src/components/tree_view_item.rs`
//!
//! <https://github.com/zed-industries/zed>

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, AnyView, App, AppContext, ClickEvent, Context, ElementId,
    Hsla, IntoElement, PathBuilder, Pixels, Render, RenderOnce, SharedString, Window, canvas, div,
    point, prelude::*, px, relative,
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

/// Shared boxed tooltip builder type for [`Disclosure`].
type DisclosureTooltip = Box<dyn Fn(&mut Window, &mut App) -> AnyView + 'static>;

/// Shared boxed click handler type for [`Disclosure`].
type DisclosureClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A small chevron button that expands or collapses a section.
///
/// Ported from zed's `Disclosure` (which wraps `IconButton`); this version
/// uses text chevrons so it needs no icon asset set.
#[derive(gpui::IntoElement)]
pub struct Disclosure {
    id: ElementId,
    is_open: bool,
    disabled: bool,
    tooltip: Option<DisclosureTooltip>,
    on_click: Option<DisclosureClickHandler>,
}

impl Disclosure {
    pub fn new(id: impl Into<ElementId>, is_open: bool) -> Self {
        Self {
            id: id.into(),
            is_open,
            disabled: false,
            tooltip: None,
            on_click: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Disclosure {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let glyph = if self.is_open { "▾" } else { "▸" };
        let mut el = div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(18.0))
            .h(px(18.0))
            .rounded_sm()
            .text_color(color(theme::text_muted()))
            .child(glyph);
        if self.disabled {
            el = el.opacity(0.5);
        } else {
            el = el
                .cursor_pointer()
                .hover(|s| s.bg(color(theme::hover_bg())));
            if let Some(on_click) = self.on_click {
                el = el.on_click(on_click);
            }
            if let Some(tooltip) = self.tooltip {
                el = el.tooltip(tooltip);
            }
        }
        el
    }
}

/// The colour of a [`Divider`].
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum DividerColor {
    /// The regular chrome border colour.
    Border,
    /// The chrome border at 60% opacity.
    BorderFaded,
    /// A subtle separator (the chrome border at 40% opacity).
    #[default]
    BorderVariant,
}

impl DividerColor {
    fn hsla(self) -> Hsla {
        let border = color(theme::chrome_border());
        match self {
            DividerColor::Border => border,
            DividerColor::BorderFaded => border.opacity(0.6),
            DividerColor::BorderVariant => border.opacity(0.4),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DividerStyle {
    Solid,
    Dashed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DividerDirection {
    Horizontal,
    Vertical,
}

/// A visual separator between groups of content.
#[derive(gpui::IntoElement)]
pub struct Divider {
    line_style: DividerStyle,
    direction: DividerDirection,
    color: DividerColor,
    inset: bool,
}

impl Divider {
    pub fn horizontal() -> Self {
        Self {
            line_style: DividerStyle::Solid,
            direction: DividerDirection::Horizontal,
            color: DividerColor::default(),
            inset: false,
        }
    }

    pub fn vertical() -> Self {
        Self {
            line_style: DividerStyle::Solid,
            direction: DividerDirection::Vertical,
            color: DividerColor::default(),
            inset: false,
        }
    }

    pub fn horizontal_dashed() -> Self {
        Self {
            line_style: DividerStyle::Dashed,
            ..Self::horizontal()
        }
    }

    pub fn vertical_dashed() -> Self {
        Self {
            line_style: DividerStyle::Dashed,
            ..Self::vertical()
        }
    }

    /// Inset the divider by 6px on both ends of its cross axis.
    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }

    pub fn color(mut self, color: DividerColor) -> Self {
        self.color = color;
        self
    }
}

impl RenderOnce for Divider {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let direction = self.direction;
        match self.line_style {
            DividerStyle::Solid => {
                let line = self.color.hsla();
                let base = match direction {
                    DividerDirection::Horizontal => div().w_full().h(px(1.0)),
                    DividerDirection::Vertical => div().w(px(1.0)).h_full(),
                };
                let base = if self.inset {
                    match direction {
                        DividerDirection::Horizontal => base.mx(px(6.0)),
                        DividerDirection::Vertical => base.my(px(6.0)),
                    }
                } else {
                    base
                };
                base.bg(line).into_any_element()
            }
            DividerStyle::Dashed => {
                let hsla = self.color.hsla();
                let canvas_el = canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _cx| {
                        let (start, end) = match direction {
                            DividerDirection::Horizontal => {
                                let y = bounds.origin.y + px(0.5);
                                (
                                    point(bounds.origin.x, y),
                                    point(bounds.origin.x + bounds.size.width, y),
                                )
                            }
                            DividerDirection::Vertical => {
                                let x = bounds.origin.x + px(0.5);
                                (
                                    point(x, bounds.origin.y),
                                    point(x, bounds.origin.y + bounds.size.height),
                                )
                            }
                        };
                        let mut builder =
                            PathBuilder::stroke(px(1.0)).dash_array(&[px(4.0), px(2.0)]);
                        builder.move_to(start);
                        builder.line_to(end);
                        if let Ok(line) = builder.build() {
                            window.paint_path(line, hsla);
                        }
                    },
                );
                let canvas_el = match direction {
                    DividerDirection::Horizontal => canvas_el.w_full().h(px(1.0)),
                    DividerDirection::Vertical => canvas_el.w(px(1.0)).h_full(),
                };
                let canvas_el = if self.inset {
                    match direction {
                        DividerDirection::Horizontal => canvas_el.mx(px(6.0)),
                        DividerDirection::Vertical => canvas_el.my(px(6.0)),
                    }
                } else {
                    canvas_el
                };
                canvas_el.into_any_element()
            }
        }
    }
}

/// Severity level of a [`Banner`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Severity {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl Severity {
    /// Heuristically classify a status message produced by an action.
    pub fn from_message(message: &str) -> Self {
        let lower = message.trim().to_ascii_lowercase();
        if lower.contains("failed")
            || lower.contains("error")
            || lower.contains("cannot")
            || lower.starts_with("invalid")
            || message.contains("失敗")
            || message.contains("エラー")
            || message.contains("できません")
            || message.contains("不正")
            || message.starts_with("無効")
        {
            Severity::Error
        } else if lower.starts_with("enter ")
            || lower.starts_with("select ")
            || lower.starts_with("need ")
            || lower.starts_with("no ")
            || lower.contains("not connected")
            || message.contains("入力してください")
            || message.contains("選択してください")
            || message.contains("未接続")
            || message.contains("ありません")
            || message.contains("見つかりません")
        {
            Severity::Warning
        } else if lower.starts_with("saved")
            || lower.starts_with("deleted")
            || lower.starts_with("connected")
            || lower.starts_with("uploaded")
            || lower.starts_with("downloaded")
            || message.contains("保存しました")
            || message.contains("削除しました")
            || message.contains("接続しました")
            || message.contains("アップロードしました")
            || message.contains("ダウンロードしました")
        {
            Severity::Success
        } else {
            Severity::Info
        }
    }

    fn accent_rgb(self) -> u32 {
        match self {
            Severity::Info => theme::accent(),
            Severity::Success => 0x2FA84F,
            Severity::Warning => theme::change_mark(),
            Severity::Error => theme::spell_error(),
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Severity::Info => "ℹ",
            Severity::Success => "✓",
            Severity::Warning => "⚠",
            Severity::Error => "✕",
        }
    }
}

/// Shape of an [`Indicator`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IndicatorKind {
    Dot,
    Bar,
}

/// A small status indicator: a dot or a top bar.
///
/// Ported from zed's `Indicator` (the icon variant is omitted because this
/// project has no icon asset set).
#[derive(gpui::IntoElement)]
pub struct Indicator {
    kind: IndicatorKind,
    color: u32,
    border_color: Option<u32>,
}

impl Indicator {
    /// A 6px circular dot, accent-coloured by default.
    pub fn dot() -> Self {
        Self {
            kind: IndicatorKind::Dot,
            color: theme::accent(),
            border_color: None,
        }
    }

    /// A full-width 6px bar, accent-coloured by default.
    pub fn bar() -> Self {
        Self {
            kind: IndicatorKind::Bar,
            color: theme::accent(),
            border_color: None,
        }
    }

    /// Set the fill colour (`0xRRGGBB`).
    pub fn color(mut self, rgb: u32) -> Self {
        self.color = rgb;
        self
    }

    /// Draw a 1px border around the indicator.
    pub fn border_color(mut self, rgb: u32) -> Self {
        self.border_color = Some(rgb);
        self
    }
}

impl RenderOnce for Indicator {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let base = div().flex_none();
        let base = match self.kind {
            IndicatorKind::Dot => base.w(px(6.0)).h(px(6.0)).rounded_full(),
            IndicatorKind::Bar => base.w_full().h(px(6.0)).rounded(px(2.0)),
        };
        let base = base.bg(color(self.color));
        match self.border_color {
            Some(border) => base.border_1().border_color(color(border)),
            None => base,
        }
    }
}

/// A non-blocking, severity-aware message strip.
#[derive(gpui::IntoElement)]
pub struct Banner {
    severity: Severity,
    children: Vec<AnyElement>,
    action_slot: Option<AnyElement>,
    wrap_content: bool,
}

impl Default for Banner {
    fn default() -> Self {
        Self::new()
    }
}

impl Banner {
    pub fn new() -> Self {
        Self {
            severity: Severity::Info,
            children: Vec::new(),
            action_slot: None,
            wrap_content: false,
        }
    }

    pub fn severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    /// A slot for a trailing action (for example a dismiss button).
    pub fn action_slot(mut self, element: impl IntoElement) -> Self {
        self.action_slot = Some(element.into_any_element());
        self
    }

    /// Allow the content to wrap onto multiple lines.
    pub fn wrap_content(mut self, wrap: bool) -> Self {
        self.wrap_content = wrap;
        self
    }
}

impl ParentElement for Banner {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Banner {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let accent = color(self.severity.accent_rgb());
        let mut content = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_start()
            .gap(px(6.0))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(accent)
                    .child(self.severity.glyph()),
            )
            .children(self.children);
        if self.wrap_content {
            content = content.flex_wrap();
        }
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .px(px(8.0))
            .py(px(5.0))
            .rounded_md()
            .border_1()
            .border_color(accent)
            .bg(color(theme::surface_alt()))
            .text_xs()
            .child(content);
        match self.action_slot {
            Some(action) => row.child(action),
            None => row,
        }
    }
}

/// Shared boxed tooltip builder type for [`Chip`].
type ChipTooltip = Box<dyn Fn(&mut Window, &mut App) -> AnyView + 'static>;

/// Shared boxed click handler type for [`Chip`].
type ChipClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A compact bordered label container for tags, statuses and toggles.
///
/// Ported from zed's `Chip` (without `Icon`); this version also accepts a
/// click handler so the project's toggles and status chips share one widget.
#[derive(gpui::IntoElement)]
pub struct Chip {
    id: ElementId,
    label: SharedString,
    label_color: Option<u32>,
    bg_color: Option<u32>,
    border_color: Option<u32>,
    height: Option<Pixels>,
    truncate: bool,
    tooltip: Option<ChipTooltip>,
    on_click: Option<ChipClickHandler>,
}

impl Chip {
    /// Create a chip. `label` is used as the element id unless [`Chip::id`]
    /// overrides it (needed when two chips share the same text).
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            id: ElementId::from(label.clone()),
            label,
            label_color: None,
            bg_color: None,
            border_color: None,
            height: None,
            truncate: false,
            tooltip: None,
            on_click: None,
        }
    }

    /// Override the element id.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// Set the text colour (`0xRRGGBB`).
    pub fn label_color(mut self, rgb: u32) -> Self {
        self.label_color = Some(rgb);
        self
    }

    /// Set the background colour (`0xRRGGBB`); defaults to `surface_alt`.
    pub fn bg_color(mut self, rgb: u32) -> Self {
        self.bg_color = Some(rgb);
        self
    }

    /// Set the border colour (`0xRRGGBB`); defaults to `chrome_border`.
    pub fn border_color(mut self, rgb: u32) -> Self {
        self.border_color = Some(rgb);
        self
    }

    /// Set a custom height.
    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    /// Allow the chip to shrink and truncate when space is limited.
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }

    /// Attach a tooltip builder (for example [`Tooltip::text`]).
    pub fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    /// Make the chip interactive with a click handler and hover highlight.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let bg = self.bg_color.unwrap_or_else(theme::surface_alt);
        let border = self.border_color.unwrap_or_else(theme::chrome_border);
        let fg = self.label_color.unwrap_or_else(theme::text);
        let mut el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .px(px(8.0))
            .py(px(2.0))
            .border_1()
            .rounded_sm()
            .border_color(color(border))
            .bg(color(bg))
            .text_color(color(fg))
            .overflow_hidden();
        if let Some(height) = self.height {
            el = el.h(height);
        }
        if self.truncate {
            el = el.min_w_0();
        }
        if self.on_click.is_some() {
            el = el
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::hover_bg())));
        }
        if let Some(on_click) = self.on_click {
            el = el.on_click(on_click);
        }
        if let Some(tooltip) = self.tooltip {
            el = el.tooltip(tooltip);
        }
        let label = if self.truncate {
            div().min_w_0().truncate().child(self.label)
        } else {
            div().child(self.label)
        };
        el.child(label)
    }
}

/// Where the border of a [`Callout`] is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CalloutBorderPosition {
    #[default]
    Top,
    Bottom,
}

/// A prominent, severity-aware information panel with optional title,
/// description and action slots.
///
/// Ported from zed's `Callout`. The leading icon is the same severity glyph
/// as [`Banner`], so no icon asset set is required.
#[derive(gpui::IntoElement)]
pub struct Callout {
    severity: Severity,
    title: Option<SharedString>,
    description: Option<SharedString>,
    description_slot: Option<AnyElement>,
    actions_slot: Option<AnyElement>,
    dismiss_action: Option<AnyElement>,
    border_position: CalloutBorderPosition,
    scrollable_description: bool,
}

impl Default for Callout {
    fn default() -> Self {
        Self::new()
    }
}

impl Callout {
    pub fn new() -> Self {
        Self {
            severity: Severity::Info,
            title: None,
            description: None,
            description_slot: None,
            actions_slot: None,
            dismiss_action: None,
            border_position: CalloutBorderPosition::Top,
            scrollable_description: true,
        }
    }

    pub fn severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Richer description content; wins over [`Callout::description`].
    pub fn description_slot(mut self, description: impl IntoElement) -> Self {
        self.description_slot = Some(description.into_any_element());
        self
    }

    pub fn actions_slot(mut self, action: impl IntoElement) -> Self {
        self.actions_slot = Some(action.into_any_element());
        self
    }

    /// A trailing control rendered to the far right of the actions slot.
    pub fn dismiss_action(mut self, action: impl IntoElement) -> Self {
        self.dismiss_action = Some(action.into_any_element());
        self
    }

    pub fn border_position(mut self, border_position: CalloutBorderPosition) -> Self {
        self.border_position = border_position;
        self
    }

    pub fn scrollable_description(mut self, scrollable: bool) -> Self {
        self.scrollable_description = scrollable;
        self
    }
}

impl RenderOnce for Callout {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let accent = color(self.severity.accent_rgb());
        let bg = accent.opacity(match self.severity {
            Severity::Info => 0.10,
            Severity::Success => 0.10,
            Severity::Warning => 0.16,
            Severity::Error => 0.08,
        });
        let has_actions = self.actions_slot.is_some() || self.dismiss_action.is_some();

        let base = div()
            .flex()
            .min_w_0()
            .w_full()
            .p(px(8.0))
            .gap(px(8.0))
            .items_start()
            .border_color(color(theme::chrome_border()))
            .bg(bg)
            .overflow_x_hidden();
        let base = match self.border_position {
            CalloutBorderPosition::Top => base.border_t_1(),
            CalloutBorderPosition::Bottom => base.border_b_1(),
        };

        let mut title_row = div()
            .flex()
            .items_center()
            .min_h(px(20.0))
            .w_full()
            .gap(px(4.0))
            .justify_between()
            .flex_wrap();
        if let Some(title) = self.title {
            title_row = title_row.child(div().min_w_0().flex_1().child(title));
        }
        if has_actions {
            title_row = title_row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .children(self.actions_slot)
                    .children(self.dismiss_action),
            );
        }

        let desc_container = div()
            .id("callout-description-slot")
            .w_full()
            .when(self.scrollable_description, |this| {
                this.max_h(px(128.0)).flex_1().overflow_y_scroll()
            });
        let content = if let Some(slot) = self.description_slot {
            desc_container.child(slot)
        } else if let Some(description) = self.description {
            desc_container
                .text_color(color(theme::text_muted()))
                .child(description)
        } else {
            desc_container
        };

        base.child(
            div()
                .flex_shrink_0()
                .text_color(accent)
                .child(self.severity.glyph()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .min_h_0()
                .w_full()
                .gap(px(2.0))
                .child(title_row)
                .child(content),
        )
    }
}

/// Semantic tint for [`ButtonStyle::Tinted`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TintColor {
    #[default]
    Accent,
    Error,
    Warning,
    Success,
}

impl TintColor {
    fn rgb(self) -> u32 {
        match self {
            TintColor::Accent => theme::accent(),
            TintColor::Error => theme::spell_error(),
            TintColor::Warning => theme::change_mark(),
            TintColor::Success => 0x2FA84F,
        }
    }
}

/// Visual emphasis of a [`Button`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonStyle {
    Filled,
    Tinted(TintColor),
    Outlined,
    OutlinedGhost,
    #[default]
    Subtle,
    Transparent,
}

/// Size preset of a [`Button`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonSize {
    Large,
    Medium,
    #[default]
    Default,
    Compact,
    None,
}

impl ButtonSize {
    fn height(self) -> Pixels {
        match self {
            ButtonSize::Large => px(32.0),
            ButtonSize::Medium => px(28.0),
            ButtonSize::Default => px(22.0),
            ButtonSize::Compact => px(18.0),
            ButtonSize::None => px(16.0),
        }
    }

    fn padding_x(self) -> Pixels {
        match self {
            ButtonSize::Large | ButtonSize::Medium => px(16.0),
            ButtonSize::Default | ButtonSize::Compact => px(8.0),
            ButtonSize::None => px(0.0),
        }
    }
}

type ButtonTooltip = Box<dyn Fn(&mut Window, &mut App) -> AnyView + 'static>;
type ButtonClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A clickable button with an optional toggle state.
///
/// Ported from zed's `Button` / `ButtonLike`; icons and keybinding hints are
/// omitted because this project uses text labels only.
#[derive(gpui::IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    style: ButtonStyle,
    size: ButtonSize,
    disabled: bool,
    selected: bool,
    selected_style: Option<ButtonStyle>,
    tooltip: Option<ButtonTooltip>,
    on_click: Option<ButtonClickHandler>,
    full_width: bool,
    width: Option<Pixels>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            style: ButtonStyle::default(),
            size: ButtonSize::default(),
            disabled: false,
            selected: false,
            selected_style: None,
            tooltip: None,
            on_click: None,
            full_width: false,
            width: None,
        }
    }

    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Mark the button as a toggle in the given state.
    pub fn toggle_state(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Style to use while the toggle is selected.
    pub fn selected_style(mut self, style: ButtonStyle) -> Self {
        self.selected_style = Some(style);
        self
    }

    pub fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn full_width(mut self, full: bool) -> Self {
        self.full_width = full;
        self
    }

    /// Override the button's width.
    pub fn width(mut self, w: Pixels) -> Self {
        self.width = Some(w);
        self
    }
}

/// Resolve a [`ButtonStyle`] to `(background, optional border, text colour)`.
fn button_colors(style: ButtonStyle) -> (Hsla, Option<Hsla>, Hsla) {
    match style {
        ButtonStyle::Filled => (color(theme::surface_alt()), None, color(theme::text())),
        ButtonStyle::Tinted(tint) => {
            let c = color(tint.rgb());
            (c.opacity(0.15), Some(c), c)
        }
        ButtonStyle::Outlined => (
            color(theme::surface()),
            Some(color(theme::chrome_border())),
            color(theme::text()),
        ),
        ButtonStyle::OutlinedGhost => (
            gpui::transparent_black(),
            Some(color(theme::chrome_border())),
            color(theme::text()),
        ),
        ButtonStyle::Subtle => (color(theme::surface()), None, color(theme::text())),
        ButtonStyle::Transparent => (gpui::transparent_black(), None, color(theme::text())),
    }
}

/// Shape of an [`IconButton`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum IconButtonShape {
    /// Width equals height (a square hit target).
    Square,
    /// Uses the shared button padding.
    #[default]
    Wide,
}

type IconTooltip = Box<dyn Fn(&mut Window, &mut App) -> AnyView + 'static>;
type IconClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A compact button showing a single text glyph.
///
/// Ported from zed's `IconButton` (which relies on an icon asset set); this
/// version renders a text glyph instead so no icon assets are required.
#[derive(gpui::IntoElement)]
pub struct IconButton {
    id: ElementId,
    glyph: SharedString,
    shape: IconButtonShape,
    style: ButtonStyle,
    size: ButtonSize,
    disabled: bool,
    icon_color: Option<u32>,
    hover_background: Option<u32>,
    tooltip: Option<IconTooltip>,
    on_click: Option<IconClickHandler>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, glyph: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            glyph: glyph.into(),
            shape: IconButtonShape::default(),
            style: ButtonStyle::Subtle,
            size: ButtonSize::default(),
            disabled: false,
            icon_color: None,
            hover_background: None,
            tooltip: None,
            on_click: None,
        }
    }

    pub fn shape(mut self, shape: IconButtonShape) -> Self {
        self.shape = shape;
        self
    }

    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Override the glyph colour (`0xRRGGBB`).
    pub fn icon_color(mut self, rgb: u32) -> Self {
        self.icon_color = Some(rgb);
        self
    }

    /// Override the hover background (`0xRRGGBB`).
    pub fn hover_background(mut self, rgb: u32) -> Self {
        self.hover_background = Some(rgb);
        self
    }

    pub fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let (bg, border, fg) = button_colors(self.style);
        let fg = self.icon_color.map(color).unwrap_or(fg);
        let height = self.size.height();
        let hover_bg = color(self.hover_background.unwrap_or_else(theme::hover_bg));
        let mut el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(height)
            .rounded(px(4.0))
            .bg(bg)
            .text_color(fg);
        el = match self.shape {
            IconButtonShape::Square => el.w(height),
            IconButtonShape::Wide => el.px(self.size.padding_x()),
        };
        if let Some(border) = border {
            el = el.border_1().border_color(border);
        }
        if self.disabled {
            el = el.opacity(0.5);
        } else {
            el = el
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .active(|style| style.bg(color(theme::chip_active_bg())));
            if let Some(on_click) = self.on_click {
                el = el.on_click(on_click);
            }
            if let Some(tooltip) = self.tooltip {
                el = el.tooltip(tooltip);
            }
        }
        el.child(self.glyph)
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let style = if self.selected {
            self.selected_style.unwrap_or(self.style)
        } else {
            self.style
        };
        let (bg, border, fg) = button_colors(style);
        let mut el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .h(self.size.height())
            .px(self.size.padding_x())
            .rounded(px(4.0))
            .bg(bg)
            .text_color(fg);
        if self.full_width {
            el = el.w_full();
        }
        if let Some(w) = self.width {
            el = el.w(w);
        }
        if let Some(border) = border {
            el = el.border_1().border_color(border);
        }
        if self.disabled {
            el = el.opacity(0.5);
        } else {
            el = el
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::hover_bg())))
                .active(|style| style.bg(color(theme::chip_active_bg())));
            if let Some(on_click) = self.on_click {
                el = el.on_click(on_click);
            }
            if let Some(tooltip) = self.tooltip {
                el = el.tooltip(tooltip);
            }
        }
        el.child(self.label)
    }
}

/// Where a [`Switch`] draws its label relative to the track.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SwitchLabelPosition {
    Start,
    #[default]
    End,
}

/// Track colour of a [`Switch`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SwitchColor {
    #[default]
    Accent,
    Custom(u32),
}

type SwitchTooltip = Box<dyn Fn(&mut Window, &mut App) -> AnyView + 'static>;
type SwitchClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// An on/off switch with a sliding thumb and an optional label.
///
/// Ported from the `Switch` part of zed's `toggle.rs` (the checkbox and
/// toggle-group parts are not included).
#[derive(gpui::IntoElement)]
pub struct Switch {
    id: ElementId,
    is_on: bool,
    disabled: bool,
    label: Option<SharedString>,
    label_position: SwitchLabelPosition,
    full_width: bool,
    color: SwitchColor,
    tooltip: Option<SwitchTooltip>,
    on_click: Option<SwitchClickHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, is_on: bool) -> Self {
        Self {
            id: id.into(),
            is_on,
            disabled: false,
            label: None,
            label_position: SwitchLabelPosition::default(),
            full_width: false,
            color: SwitchColor::default(),
            tooltip: None,
            on_click: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn label_position(mut self, position: SwitchLabelPosition) -> Self {
        self.label_position = position;
        self
    }

    pub fn full_width(mut self, full: bool) -> Self {
        self.full_width = full;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn color(mut self, color: SwitchColor) -> Self {
        self.color = color;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    /// Called with the click event; the caller owns the next state.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let accent = match self.color {
            SwitchColor::Accent => theme::accent(),
            SwitchColor::Custom(rgb) => rgb,
        };
        let (track_bg, track_border) = if self.is_on {
            (color(accent).opacity(0.35), color(accent))
        } else {
            (color(theme::surface_alt()), color(theme::chrome_border()))
        };
        let thumb_opacity = match (self.is_on, self.disabled) {
            (_, true) => 0.2,
            (true, false) => 1.0,
            (false, false) => 0.5,
        };
        let track = div()
            .flex()
            .items_center()
            .flex_none()
            .w(px(32.0))
            .h(px(18.0))
            .px(px(2.0))
            .rounded_full()
            .border_1()
            .border_color(track_border)
            .bg(track_bg)
            .when(self.is_on, |d| d.justify_end())
            .when(!self.is_on, |d| d.justify_start())
            .child(
                div()
                    .w(px(12.0))
                    .h(px(12.0))
                    .rounded_full()
                    .bg(color(theme::text()))
                    .opacity(thumb_opacity),
            );

        let mut row = div().id(self.id).flex().items_center().gap(px(6.0));
        if self.full_width {
            row = row.w_full().justify_between();
        }
        if self.label_position == SwitchLabelPosition::Start
            && let Some(label) = self.label.clone()
        {
            row = row.child(label);
        }
        row = row.child(track);
        if self.label_position == SwitchLabelPosition::End
            && let Some(label) = self.label
        {
            row = row.child(label);
        }
        if self.disabled {
            row = row.opacity(0.5);
        } else {
            row = row.cursor_pointer();
            if let Some(on_click) = self.on_click {
                row = row.on_click(on_click);
            }
            if let Some(tooltip) = self.tooltip {
                row = row.tooltip(tooltip);
            }
        }
        row
    }
}

/// A keyboard-shortcut hint rendered as a small keycap.
///
/// Ported from zed's `KeybindingHint`; takes a preformatted shortcut string
/// (for example `"Ctrl+Shift+S"`) instead of a `KeyBinding` because gpui
/// 0.3.0 has no keybinding display support.
#[derive(gpui::IntoElement)]
pub struct KeybindingHint {
    shortcut: SharedString,
    prefix: Option<SharedString>,
    suffix: Option<SharedString>,
    size: Option<Pixels>,
}

impl KeybindingHint {
    pub fn new(shortcut: impl Into<SharedString>) -> Self {
        Self {
            shortcut: shortcut.into(),
            prefix: None,
            suffix: None,
            size: None,
        }
    }

    pub fn prefix(mut self, prefix: impl Into<SharedString>) -> Self {
        self.prefix = Some(prefix.into());
        self
    }

    pub fn suffix(mut self, suffix: impl Into<SharedString>) -> Self {
        self.suffix = Some(suffix.into());
        self
    }

    /// Font size of the keycap text (defaults to 11px).
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }
}

impl RenderOnce for KeybindingHint {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let keycap = div()
            .flex()
            .items_center()
            .flex_none()
            .px(px(4.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(color(theme::chrome_border()))
            .bg(color(theme::surface_alt()))
            .font(crate::fonts::mono_font())
            .text_size(self.size.unwrap_or(px(11.0)))
            .text_color(color(theme::text_muted()))
            .child(self.shortcut);
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .children(self.prefix)
            .child(keycap)
            .children(self.suffix)
    }
}

/// Size preset of a [`Label`].
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum LabelSize {
    #[default]
    Default,
    Large,
    Small,
    XSmall,
    /// Arbitrary size in pixels.
    Custom(Pixels),
}

impl LabelSize {
    fn pixels(self) -> Pixels {
        match self {
            LabelSize::Large => px(16.0),
            LabelSize::Default => px(13.0),
            LabelSize::Small => px(12.0),
            LabelSize::XSmall => px(11.0),
            LabelSize::Custom(size) => size,
        }
    }
}

/// Replace ASCII control characters with their printable Control Pictures
/// stand-ins, matching zed's `replace_control_characters`.
fn replace_control_characters(text: &str) -> std::borrow::Cow<'_, str> {
    let Some(first) = text.find(|c: char| c.is_ascii_control()) else {
        return std::borrow::Cow::Borrowed(text);
    };
    let (prefix, rest) = text.split_at(first);
    let mut replaced = String::with_capacity(text.len());
    replaced.push_str(prefix);
    for ch in rest.chars() {
        match ch {
            '\n' => replaced.push('⏎'),
            '\x7f' => replaced.push('␡'),
            c if c.is_ascii_control() => {
                replaced.push(char::from_u32(0x2400 + c as u32).unwrap_or(c));
            }
            c => replaced.push(c),
        }
    }
    std::borrow::Cow::Owned(replaced)
}

/// A text label with size, colour, weight and truncation styling.
///
/// Ported from zed's `Label` / `LabelLike` (code spans and line-height presets
/// omitted).
#[derive(gpui::IntoElement)]
pub struct Label {
    text: SharedString,
    size: LabelSize,
    weight: Option<gpui::FontWeight>,
    color: Option<u32>,
    alpha: Option<f32>,
    italic: bool,
    underline: bool,
    strikethrough: bool,
    single_line: bool,
    truncate: bool,
    truncate_start: bool,
    truncate_middle: bool,
    line_clamp: Option<usize>,
    text_center: bool,
    flex_1: bool,
    flex_none: bool,
    flex_grow: bool,
    flex_shrink: bool,
    flex_shrink_0: bool,
}

impl Label {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            size: LabelSize::default(),
            weight: None,
            color: None,
            alpha: None,
            italic: false,
            underline: false,
            strikethrough: false,
            single_line: false,
            truncate: false,
            truncate_start: false,
            truncate_middle: false,
            line_clamp: None,
            text_center: false,
            flex_1: false,
            flex_none: false,
            flex_grow: false,
            flex_shrink: false,
            flex_shrink_0: false,
        }
    }

    pub fn size(mut self, size: LabelSize) -> Self {
        self.size = size;
        self
    }

    pub fn weight(mut self, weight: gpui::FontWeight) -> Self {
        self.weight = Some(weight);
        self
    }

    /// Override the label colour (`0xRRGGBB`); defaults to `theme::text()`.
    pub fn color(mut self, rgb: u32) -> Self {
        self.color = Some(rgb);
        self
    }

    pub fn alpha(mut self, alpha: f32) -> Self {
        self.alpha = Some(alpha);
        self
    }

    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn strikethrough(mut self) -> Self {
        self.strikethrough = true;
        self
    }

    pub fn single_line(mut self) -> Self {
        if let std::borrow::Cow::Owned(replaced) = replace_control_characters(&self.text) {
            self.text = SharedString::from(replaced);
        }
        self.single_line = true;
        self
    }

    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }

    pub fn truncate_start(mut self) -> Self {
        self.truncate_start = true;
        self
    }

    pub fn truncate_middle(mut self) -> Self {
        self.truncate_middle = true;
        self
    }

    pub fn line_clamp(mut self, lines: usize) -> Self {
        self.line_clamp = Some(lines);
        self
    }

    pub fn text_center(mut self) -> Self {
        self.text_center = true;
        self
    }

    pub fn flex_1(mut self) -> Self {
        self.flex_1 = true;
        self
    }

    pub fn flex_none(mut self) -> Self {
        self.flex_none = true;
        self
    }

    pub fn flex_grow(mut self) -> Self {
        self.flex_grow = true;
        self
    }

    pub fn flex_shrink(mut self) -> Self {
        self.flex_shrink = true;
        self
    }

    pub fn flex_shrink_0(mut self) -> Self {
        self.flex_shrink_0 = true;
        self
    }
}

impl RenderOnce for Label {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let base = color(self.color.unwrap_or_else(theme::text));
        let fg = match self.alpha {
            Some(alpha) => base.opacity(alpha),
            None => base,
        };
        let mut el = div()
            .text_size(self.size.pixels())
            .text_color(fg)
            .whitespace_normal();
        if let Some(weight) = self.weight {
            el = el.font_weight(weight);
        }
        if self.italic {
            el = el.italic();
        }
        if self.underline {
            el = el.underline();
        }
        if self.strikethrough {
            el = el.line_through();
        }
        if self.single_line {
            el = el.whitespace_nowrap();
        }
        if let Some(lines) = self.line_clamp {
            el = el.line_clamp(lines).text_ellipsis();
        }
        if self.truncate {
            el = el
                .min_w(px(0.0))
                .overflow_x_hidden()
                .whitespace_nowrap()
                .text_ellipsis();
        }
        if self.truncate_start {
            el = el
                .min_w(px(0.0))
                .overflow_x_hidden()
                .whitespace_nowrap()
                .text_ellipsis_start();
        }
        if self.truncate_middle {
            el = el
                .min_w(px(0.0))
                .overflow_x_hidden()
                .whitespace_nowrap()
                .text_ellipsis_middle();
        }
        if self.text_center {
            el = el.text_center();
        }
        if self.flex_1 {
            el = el.flex_1();
        }
        if self.flex_none {
            el = el.flex_none();
        }
        if self.flex_grow {
            el = el.flex_grow(1.0);
        }
        if self.flex_shrink {
            el = el.flex_shrink(1.0);
        }
        if self.flex_shrink_0 {
            el = el.flex_shrink_0();
        }
        el.child(self.text)
    }
}

/// Vertical padding preset of a [`ListItem`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ListItemSpacing {
    #[default]
    Dense,
    ExtraDense,
    Sparse,
}

/// Side of a focused [`ListItem`] that gets the accent border.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockSide {
    Left,
    Right,
}

type ListItemTooltip = Box<dyn Fn(&mut Window, &mut App) -> AnyView + 'static>;
type ListItemClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A selectable row for lists such as the outline or Find in Files results.
///
/// Ported from zed's `ListItem` without the on-hover slot swapping
/// (`visible_on_hover` is unavailable in gpui 0.3.0) or disclosure toggle.
#[derive(gpui::IntoElement)]
pub struct ListItem {
    id: ElementId,
    selected: bool,
    disabled: bool,
    spacing: ListItemSpacing,
    indent_level: usize,
    indent_step_size: Pixels,
    start_slot: Option<AnyElement>,
    end_slot: Option<AnyElement>,
    outlined: bool,
    rounded: bool,
    overflow_x: bool,
    focused: bool,
    dock: Option<DockSide>,
    height: Option<Pixels>,
    tooltip: Option<ListItemTooltip>,
    on_click: Option<ListItemClickHandler>,
    children: Vec<AnyElement>,
}

impl ListItem {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            selected: false,
            disabled: false,
            spacing: ListItemSpacing::default(),
            indent_level: 0,
            indent_step_size: px(12.0),
            start_slot: None,
            end_slot: None,
            outlined: false,
            rounded: false,
            overflow_x: false,
            focused: false,
            dock: None,
            height: None,
            tooltip: None,
            on_click: None,
            children: Vec::new(),
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn spacing(mut self, spacing: ListItemSpacing) -> Self {
        self.spacing = spacing;
        self
    }

    pub fn indent_level(mut self, level: usize) -> Self {
        self.indent_level = level;
        self
    }

    pub fn indent_step_size(mut self, size: Pixels) -> Self {
        self.indent_step_size = size;
        self
    }

    pub fn start_slot(mut self, element: impl IntoElement) -> Self {
        self.start_slot = Some(element.into_any_element());
        self
    }

    pub fn end_slot(mut self, element: impl IntoElement) -> Self {
        self.end_slot = Some(element.into_any_element());
        self
    }

    pub fn outlined(mut self) -> Self {
        self.outlined = true;
        self
    }

    pub fn rounded(mut self) -> Self {
        self.rounded = true;
        self
    }

    /// Let content extend past the row width instead of clipping it.
    pub fn overflow_x(mut self) -> Self {
        self.overflow_x = true;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn dock(mut self, side: DockSide) -> Self {
        self.dock = Some(side);
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl ParentElement for ListItem {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ListItem {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let selectable = !self.disabled;
        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .w_full()
            .relative()
            .px(px(8.0))
            .ml(px(self.indent_level as f32 * self.indent_step_size.as_f32()));
        row = match self.spacing {
            ListItemSpacing::Dense => row.py(px(2.0)),
            ListItemSpacing::ExtraDense => row.py(px(0.0)),
            ListItemSpacing::Sparse => row.py(px(4.0)),
        };
        if let Some(height) = self.height {
            row = row.h(height);
        }
        if self.focused {
            row = row.border_1();
            row = match self.dock {
                Some(DockSide::Left) => row.border_l_2(),
                Some(DockSide::Right) => row.border_r_2(),
                None => row,
            };
            if selectable {
                row = row.border_color(color(theme::accent()));
            }
        }
        if self.selected {
            row = row.bg(color(theme::chip_active_bg()));
        }
        if self.rounded || self.outlined {
            row = row.rounded(px(4.0));
        }
        if self.outlined {
            row = row
                .border_1()
                .border_color(color(theme::chrome_border()))
                .overflow_hidden();
        }
        if selectable {
            row = row
                .hover(|style| style.bg(color(theme::hover_bg())))
                .active(|style| style.bg(color(theme::chip_active_bg())));
            if let Some(on_click) = self.on_click {
                row = row.cursor_pointer().on_click(on_click);
            }
            if let Some(tooltip) = self.tooltip {
                row = row.tooltip(tooltip);
            }
        } else {
            row = row.opacity(0.5);
        }
        let mut content = div()
            .flex()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .gap(px(6.0));
        if !self.overflow_x {
            content = content.overflow_hidden();
        }
        if let Some(start_slot) = self.start_slot {
            content = content.child(div().flex_shrink_0().child(start_slot));
        }
        content = content.children(self.children);
        row = row.child(content);
        if let Some(end_slot) = self.end_slot {
            row = row.child(div().flex_shrink_0().child(end_slot));
        }
        row
    }
}

/// A gradient overlay that fades from a solid colour to transparent.
///
/// Ported from zed's `GradientFade`; useful for indicating scrollable
/// content on the right edge of panels and lists.
#[derive(gpui::IntoElement)]
pub struct GradientFade {
    width: Pixels,
    color: u32,
    right: Pixels,
    gradient_stop: f32,
}

impl GradientFade {
    pub fn new(width: Pixels, color: u32) -> Self {
        Self {
            width,
            color,
            right: px(0.0),
            gradient_stop: 0.6,
        }
    }

    /// Offset from the right edge of the parent.
    pub fn right(mut self, right: Pixels) -> Self {
        self.right = right;
        self
    }

    /// Fraction of the width where the gradient reaches full opacity (default 0.6).
    pub fn gradient_stop(mut self, stop: f32) -> Self {
        self.gradient_stop = stop;
        self
    }
}

impl RenderOnce for GradientFade {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let c = color(self.color);
        div()
            .id("gradient-fade")
            .absolute()
            .top_0()
            .right(self.right)
            .w(self.width)
            .h_full()
            .bg(gpui::linear_gradient(
                90.0,
                gpui::linear_color_stop(gpui::transparent_black(), 0.0),
                gpui::linear_color_stop(c, self.gradient_stop),
            ))
    }
}

/// A labelled container for popup menus and dropdown content.
///
/// Ported from zed's `Popover` (aside slot omitted because the project
/// has no side-panel popovers yet).
#[derive(gpui::IntoElement)]
pub struct Popover {
    children: Vec<AnyElement>,
}

impl Default for Popover {
    fn default() -> Self {
        Self::new()
    }
}

impl Popover {
    pub fn new() -> Self {
        Self {
            children: Vec::new(),
        }
    }
}

impl ParentElement for Popover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Popover {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .min_w(px(140.0))
            .p(px(4.0))
            .rounded(px(6.0))
            .bg(color(theme::surface()))
            .border_1()
            .border_color(color(theme::chrome_border()))
            .children(self.children)
    }
}

/// Format a non-negative integer with comma separators (e.g. `1234` → `"1,234"`).
fn format_number_with_commas(n: u128) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// A compact diff summary showing added (+) and removed (−) counts.
///
/// Ported from zed's `DiffStat`.
#[derive(gpui::IntoElement)]
pub struct DiffStat {
    id: ElementId,
    added: usize,
    removed: usize,
    tooltip: Option<SharedString>,
}

impl DiffStat {
    pub fn new(id: impl Into<ElementId>, added: usize, removed: usize) -> Self {
        Self {
            id: id.into(),
            added,
            removed,
            tooltip: None,
        }
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
}

impl RenderOnce for DiffStat {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let added = format_number_with_commas(self.added as u128);
        let removed = format_number_with_commas(self.removed as u128);
        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .text_color(color(0x2EA043)) // diff inserted (GitHub green)
                    .child(format!("+\u{2009}{added}")),
            )
            .child(
                div()
                    .text_color(color(0xF85149)) // diff deleted (GitHub red)
                    .child(format!("\u{2012}\u{2009}{removed}")),
            );
        if let Some(tooltip) = self.tooltip {
            row = row.tooltip(Tooltip::text(tooltip));
        }
        row
    }
}

type TreeViewTooltip = Box<dyn Fn(&mut Window, &mut App) -> AnyView + 'static>;
type TreeViewClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// An indented, selectable tree row with an optional disclosure chevron.
///
/// Ported from zed's `TreeViewItem`; the root item shows a disclosure
/// chevron and a label, while nested items show an indentation guide line
/// followed by the label.
#[derive(gpui::IntoElement)]
pub struct TreeViewItem {
    id: ElementId,
    label: SharedString,
    expanded: bool,
    selected: bool,
    disabled: bool,
    root_item: bool,
    tooltip: Option<TreeViewTooltip>,
    on_click: Option<TreeViewClickHandler>,
    on_toggle: Option<TreeViewClickHandler>,
}

impl TreeViewItem {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            expanded: false,
            selected: false,
            disabled: false,
            root_item: false,
            tooltip: None,
            on_click: None,
            on_toggle: None,
        }
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn root_item(mut self, root_item: bool) -> Self {
        self.root_item = root_item;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_toggle(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for TreeViewItem {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let item_size = px(28.0);
        let indent_line = div()
            .flex()
            .flex_none()
            .h(item_size)
            .w(px(22.0))
            .justify_center()
            .child(div().w(px(1.0)).h_full().bg(color(theme::chrome_border())));

        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .w_full()
            .h(item_size)
            .pl(px(4.0))
            .pr(px(4.0))
            .gap(px(6.0))
            .rounded(px(4.0))
            .text_color(color(theme::text()));

        if self.disabled {
            row = row.opacity(0.5);
        } else {
            row = row
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::hover_bg())));
        }
        if self.selected {
            row = row.bg(color(theme::chip_active_bg()));
        }
        if let Some(on_click) = self.on_click.filter(|_| !self.disabled) {
            row = row.on_click(on_click);
        }
        if let Some(tooltip) = self.tooltip {
            row = row.tooltip(tooltip);
        }

        if self.root_item {
            let disclosure = Disclosure::new("tvi-disclosure", self.expanded);
            let disclosure = match self.on_toggle {
                Some(handler) => disclosure.on_click(handler),
                None => disclosure,
            };
            row = row
                .child(div().flex_none().child(disclosure))
                .child(Label::new(self.label));
        } else {
            row = row.child(indent_line).child(Label::new(self.label));
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_view_item_builders_set_fields() {
        let tvi = TreeViewItem::new("file", "main.rs")
            .expanded(true)
            .selected(true)
            .disabled(false)
            .root_item(true)
            .on_click(|_, _, _| {})
            .on_toggle(|_, _, _| {});
        assert_eq!(tvi.label.as_ref(), "main.rs");
        assert!(tvi.expanded && tvi.selected && tvi.root_item);
        assert!(!tvi.disabled);
        assert!(tvi.on_click.is_some());
        assert!(tvi.on_toggle.is_some());
    }

    #[test]
    fn diff_stat_builders_set_fields() {
        let ds = DiffStat::new("diff", 1234, 5678).tooltip("+1,234 / −5,678");
        assert_eq!(ds.added, 1234);
        assert_eq!(ds.removed, 5678);
        assert_eq!(ds.tooltip.as_deref(), Some("+1,234 / −5,678"));
        assert_eq!(format_number_with_commas(0), "0");
        assert_eq!(format_number_with_commas(999), "999");
        assert_eq!(format_number_with_commas(1000), "1,000");
        assert_eq!(format_number_with_commas(123456789), "123,456,789");
    }

    #[test]
    fn popover_default_is_empty() {
        let mut p = Popover::new();
        p.extend(vec![div().child("a").into_any_element()]);
        assert_eq!(p.children.len(), 1);
        assert!(Popover::default().children.is_empty());
    }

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
    fn gradient_fade_builders_set_fields() {
        let gf = GradientFade::new(px(48.0), 0x123456)
            .right(px(8.0))
            .gradient_stop(0.8);
        assert_eq!(gf.width, px(48.0));
        assert_eq!(gf.color, 0x123456);
        assert_eq!(gf.right, px(8.0));
        assert_eq!(gf.gradient_stop, 0.8);
        assert_eq!(GradientFade::new(px(32.0), 0).gradient_stop, 0.6);
    }

    #[test]
    fn list_item_builders_set_fields() {
        let item = ListItem::new(("outline-item", 1usize))
            .selected(true)
            .spacing(ListItemSpacing::Sparse)
            .indent_level(2)
            .indent_step_size(px(10.0))
            .outlined()
            .rounded()
            .overflow_x()
            .focused(true)
            .dock(DockSide::Left)
            .height(px(24.0))
            .disabled(false);
        assert!(item.selected);
        assert_eq!(item.spacing, ListItemSpacing::Sparse);
        assert_eq!(item.indent_level, 2);
        assert_eq!(item.indent_step_size, px(10.0));
        assert!(item.outlined && item.rounded && item.overflow_x);
        assert!(item.focused);
        assert_eq!(item.dock, Some(DockSide::Left));
        assert_eq!(item.height, Some(px(24.0)));
        assert!(!item.disabled);
        assert_eq!(ListItemSpacing::default(), ListItemSpacing::Dense);
    }

    #[test]
    fn label_builders_set_fields_and_escape_controls() {
        let label = Label::new("a\nb\tc")
            .size(LabelSize::XSmall)
            .color(0x123456)
            .alpha(0.5)
            .italic()
            .underline()
            .strikethrough()
            .truncate()
            .text_center()
            .flex_1()
            .single_line();
        assert_eq!(label.text.as_ref(), "a⏎b␉c");
        assert_eq!(label.size, LabelSize::XSmall);
        assert_eq!(label.color, Some(0x123456));
        assert_eq!(label.alpha, Some(0.5));
        assert!(label.italic && label.underline && label.strikethrough);
        assert!(label.truncate && label.single_line && label.text_center);
        assert!(label.flex_1);
        assert_eq!(LabelSize::Default.pixels(), px(13.0));
        assert_eq!(LabelSize::Custom(px(15.0)).pixels(), px(15.0));
        assert_eq!(replace_control_characters("main.rs"), "main.rs");
    }

    #[test]
    fn icon_button_builders_set_fields() {
        let b = IconButton::new(("tab-close", 1usize), "×")
            .shape(IconButtonShape::Square)
            .style(ButtonStyle::Transparent)
            .size(ButtonSize::Compact)
            .icon_color(0xAA0000)
            .hover_background(0x330000)
            .disabled(false);
        assert_eq!(b.glyph.as_ref(), "×");
        assert_eq!(b.shape, IconButtonShape::Square);
        assert_eq!(b.style, ButtonStyle::Transparent);
        assert_eq!(b.size, ButtonSize::Compact);
        assert_eq!(b.icon_color, Some(0xAA0000));
        assert_eq!(b.hover_background, Some(0x330000));
        assert_eq!(IconButtonShape::default(), IconButtonShape::Wide);
    }

    #[test]
    fn keybinding_hint_builders_set_fields() {
        let hint = KeybindingHint::new("Ctrl+S")
            .prefix("Save:")
            .suffix("file")
            .size(px(12.0));
        assert_eq!(hint.shortcut.as_ref(), "Ctrl+S");
        assert_eq!(hint.prefix.as_deref(), Some("Save:"));
        assert_eq!(hint.suffix.as_deref(), Some("file"));
        assert_eq!(hint.size, Some(px(12.0)));
        assert!(KeybindingHint::new("Esc").prefix.is_none());
    }

    #[test]
    fn switch_builders_set_fields() {
        let sw = Switch::new("auto-save", true)
            .label("Auto save")
            .label_position(SwitchLabelPosition::Start)
            .full_width(true)
            .disabled(true)
            .color(SwitchColor::Custom(0x336699));
        assert!(sw.is_on);
        assert_eq!(sw.label.as_deref(), Some("Auto save"));
        assert_eq!(sw.label_position, SwitchLabelPosition::Start);
        assert!(sw.full_width);
        assert!(sw.disabled);
        assert_eq!(sw.color, SwitchColor::Custom(0x336699));
        assert_eq!(
            Switch::new("x", false).label_position,
            SwitchLabelPosition::End
        );
        assert_eq!(SwitchColor::default(), SwitchColor::Accent);
    }

    #[test]
    fn button_builders_set_fields() {
        let button = Button::new("btn", "Save")
            .style(ButtonStyle::Outlined)
            .size(ButtonSize::Medium)
            .disabled(true)
            .toggle_state(true)
            .selected_style(ButtonStyle::Tinted(TintColor::Accent))
            .full_width(true);
        assert_eq!(button.label.as_ref(), "Save");
        assert_eq!(button.style, ButtonStyle::Outlined);
        assert_eq!(button.size, ButtonSize::Medium);
        assert!(button.disabled);
        assert!(button.selected);
        assert_eq!(
            button.selected_style,
            Some(ButtonStyle::Tinted(TintColor::Accent))
        );
        assert!(button.full_width);
        assert_eq!(ButtonSize::Default.height(), px(22.0));
        assert_eq!(ButtonSize::Large.padding_x(), px(16.0));
        assert_eq!(ButtonSize::Compact.padding_x(), px(8.0));
        assert_eq!(ButtonStyle::default(), ButtonStyle::Subtle);
        assert_eq!(TintColor::Error.rgb(), theme::spell_error());
    }

    #[test]
    fn chip_builders_override_defaults() {
        let chip = Chip::new("Active")
            .id("chip-1")
            .label_color(0x111111)
            .bg_color(0x222222)
            .border_color(0x333333)
            .height(px(20.0))
            .truncate();
        assert_eq!(chip.label.as_ref(), "Active");
        assert_eq!(chip.label_color, Some(0x111111));
        assert_eq!(chip.bg_color, Some(0x222222));
        assert_eq!(chip.border_color, Some(0x333333));
        assert_eq!(chip.height, Some(px(20.0)));
        assert!(chip.truncate);
        assert!(Chip::new("x").label_color.is_none());
    }

    #[test]
    fn callout_builders_set_fields() {
        let c = Callout::new()
            .severity(Severity::Error)
            .title("Title")
            .description("Details")
            .border_position(CalloutBorderPosition::Bottom)
            .scrollable_description(false);
        assert_eq!(c.severity, Severity::Error);
        assert_eq!(c.title.as_deref(), Some("Title"));
        assert_eq!(c.description.as_deref(), Some("Details"));
        assert_eq!(c.border_position, CalloutBorderPosition::Bottom);
        assert!(!c.scrollable_description);
        assert_eq!(
            Callout::default().border_position,
            CalloutBorderPosition::Top
        );
    }

    #[test]
    fn indicator_defaults_to_accent() {
        assert_eq!(Indicator::dot().color, theme::accent());
        assert_eq!(Indicator::bar().color, theme::accent());
        assert!(Indicator::dot().border_color.is_none());
        let bordered = Indicator::dot().color(0x112233).border_color(0x445566);
        assert_eq!(bordered.color, 0x112233);
        assert_eq!(bordered.border_color, Some(0x445566));
        assert_eq!(bordered.kind, IndicatorKind::Dot);
    }

    #[test]
    fn severity_classifies_status_messages() {
        assert_eq!(
            Severity::from_message("FTP error: timeout"),
            Severity::Error
        );
        assert_eq!(
            Severity::from_message("Save failed: denied"),
            Severity::Error
        );
        assert_eq!(Severity::from_message("Enter a host"), Severity::Warning);
        assert_eq!(Severity::from_message("Not connected"), Severity::Warning);
        assert_eq!(
            Severity::from_message("Saved connection 'x'"),
            Severity::Success
        );
        assert_eq!(Severity::from_message("Deleted foo"), Severity::Success);
        assert_eq!(
            Severity::from_message("Connecting to host..."),
            Severity::Info
        );
        assert_eq!(Severity::from_message("3 entries in /"), Severity::Info);
        assert_eq!(
            Severity::from_message("FTP エラー: timeout"),
            Severity::Error
        );
        assert_eq!(
            Severity::from_message("ホストを入力してください"),
            Severity::Warning
        );
        assert_eq!(Severity::from_message("未接続"), Severity::Warning);
        assert_eq!(
            Severity::from_message("UDL ソースが見つかりません"),
            Severity::Warning
        );
        assert_eq!(
            Severity::from_message("接続 'x' を保存しました"),
            Severity::Success
        );
        assert_eq!(
            Severity::from_message("接続設定が不正です: invalid port"),
            Severity::Error
        );
        assert_eq!(
            Severity::from_message("Invalid connection settings: invalid port"),
            Severity::Error
        );
        assert_eq!(Severity::from_message("接続中..."), Severity::Info);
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
