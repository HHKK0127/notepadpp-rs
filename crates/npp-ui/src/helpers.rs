//! Small reusable UI-helpers extracted from `app.rs`.
//!
//! These are wrappers around `crate::components` that the dialog and
//! panel render functions use extensively.
//!
//! GPL-3.0-or-later — Notepad++ RS project.

use gpui::{
    App, ClickEvent, IntoElement, MouseButton, MouseDownEvent, Window, div, prelude::*, px, rgb,
};

use crate::theme;

pub fn dialog_button(
    label: impl Into<gpui::SharedString>,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    crate::components::Button::new(id, label)
        .style(crate::components::ButtonStyle::Outlined)
        .size(crate::components::ButtonSize::Medium)
        .on_click(on_click)
}

pub fn panel_button(
    label: impl Into<gpui::SharedString>,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    crate::components::Button::new(id, label)
        .style(crate::components::ButtonStyle::Outlined)
        .on_click(on_click)
}

pub fn toggle_chip(
    label: impl Into<gpui::SharedString>,
    id: impl Into<gpui::ElementId>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (fg, bg, border) = if active {
        (theme::accent(), theme::chip_active_bg(), theme::accent())
    } else {
        (theme::text(), theme::surface(), theme::chrome_border())
    };
    crate::components::Chip::new(label)
        .id(id)
        .label_color(fg)
        .bg_color(bg)
        .border_color(border)
        .on_click(on_click)
}

pub fn toggle_switch(
    id: &'static str,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    crate::components::Switch::new(id, on).on_click(on_click)
}

pub fn status_chip(
    label: String,
    id: &'static str,
    active: bool,
    tooltip: impl Into<gpui::SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let bg = if active {
        theme::chip_active_bg()
    } else {
        theme::status_bg()
    };
    crate::components::Chip::new(label)
        .id(id)
        .label_color(if active {
            theme::accent()
        } else {
            theme::text()
        })
        .bg_color(bg)
        .border_color(theme::chrome_border())
        .tooltip(crate::components::Tooltip::text(tooltip))
        .on_click(on_click)
}

pub fn menu_item(
    label: String,
    selected: bool,
    id: impl Into<gpui::ElementId>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(8.0))
        .py(px(3.0))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::hover_bg())))
        .on_click(on_click)
        .child(div().w(px(12.0)).child(if selected { "✓" } else { "" }))
        .child(label)
}

pub fn settings_section(title: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pt(px(6.0))
        .child(crate::components::Divider::horizontal())
        .child(
            crate::components::Label::new(title.to_string())
                .color(theme::text_muted())
                .size(crate::components::LabelSize::Small),
        )
}

pub fn settings_row(label: &str, control: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            crate::components::Label::new(label.to_string())
                .size(crate::components::LabelSize::Small)
                .flex_shrink_0(),
        )
        .child(control)
}

pub fn stepper(
    value: String,
    on_minus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_plus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    id_minus: &'static str,
    id_plus: &'static str,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(small_button("−", id_minus, on_minus))
        .child(div().w(px(44.0)).text_center().child(value))
        .child(small_button("+", id_plus, on_plus))
}

pub fn small_button(
    label: &'static str,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    crate::components::IconButton::new(id, label)
        .style(crate::components::ButtonStyle::Outlined)
        .size(crate::components::ButtonSize::Compact)
        .on_click(on_click)
}

pub fn picker_button(
    label: String,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    crate::components::Button::new(id, label)
        .style(crate::components::ButtonStyle::Outlined)
        .on_click(on_click)
        .width(px(240.0))
}

pub fn window_control_button(
    label: String,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    crate::components::IconButton::new(id, label)
        .shape(crate::components::IconButtonShape::Square)
        .style(crate::components::ButtonStyle::Transparent)
        .size(crate::components::ButtonSize::Compact)
        .on_click(on_click)
}

pub fn toolbar_button(
    label: impl Into<gpui::SharedString>,
    id: &'static str,
    tooltip: impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    crate::components::Button::new(id, label)
        .style(crate::components::ButtonStyle::Outlined)
        .tooltip(tooltip)
        .on_click(on_click)
}

pub fn window_drag_handle() -> gpui::Div {
    div()
        .flex_1()
        .h_full()
        .cursor(gpui::CursorStyle::OpenHand)
        .on_mouse_down(
            MouseButton::Left,
            |_: &MouseDownEvent, window: &mut Window, _cx: &mut App| {
                window.start_window_move();
            },
        )
}

/// Approximate left offset (px) of a top-level menu label.
pub fn menu_x(index: usize, labels: &[&str]) -> f32 {
    let mut x = 8.0;
    for (i, label) in labels.iter().enumerate() {
        if i == index {
            return x;
        }
        x += menu_label_width(label) + 14.0;
    }
    x
}

/// Approximate advance width (px) of a menu label at the menu font size.
pub fn menu_label_width(label: &str) -> f32 {
    label
        .chars()
        .map(|c| if is_wide_char(c) { 14.4 } else { 7.2 })
        .sum()
}

/// Whether `c` occupies a full-width cell (CJK, Hangul, full-width forms).
pub fn is_wide_char(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11FF}'  // Hangul Jamo
        | '\u{2E80}'..='\u{2FFF}'  // CJK Radicals
        | '\u{3040}'..='\u{9FFF}'  // Hiragana..CJK
        | '\u{AC00}'..='\u{D7AF}'  // Hangul Syllables
        | '\u{F900}'..='\u{FAFF}'  // CJK Compatibility
        | '\u{FE30}'..='\u{FE6F}'  // CJK Compatibility Forms
        | '\u{FF00}'..='\u{FFEF}'  // Fullwidth Forms
    )
}

/// Store `s` in a process-lifetime cache and return a `&'static str`.
/// Used by `register_key_bindings` which stays in `app.rs`.
pub fn cache_key(s: String) -> &'static str {
    static KEY_CACHE: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut cache = KEY_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&existing) = cache.iter().find(|&&key| key == s) {
        return existing;
    }
    let leaked: &'static str = Box::leak(s.into_boxed_str());
    cache.push(leaked);
    leaked
}
