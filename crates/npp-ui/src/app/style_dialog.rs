//! Style override dialog.

use super::*;

impl NotepadApp {
    /// Lexer name of the active document.
    pub(super) fn active_lexer(&self, cx: &Context<Self>) -> String {
        self.tabs
            .get(self.active_index())
            .map(|t| t.view.read(cx).state.language().lexer().to_string())
            .unwrap_or_else(|| "normal".to_string())
    }

    /// Styles of `lexer` from the embedded table.
    pub(super) fn lexer_styles(&self, lexer: &str) -> Vec<npp_core::StyleDef> {
        npp_core::StyleTable::embedded()
            .lexer(lexer)
            .map(|l| l.styles.clone())
            .unwrap_or_default()
    }

    /// Select a style row and load its colour / bold / italic into the inputs.
    pub(super) fn select_style(&mut self, index: usize, cx: &mut Context<Self>) {
        self.style_selected = Some(index);
        let lexer = self.active_lexer(cx);
        if let Some(style) = self.lexer_styles(&lexer).get(index) {
            let hex = style
                .fg_color
                .map(|c| format!("{c:06X}"))
                .unwrap_or_default();
            self.style_color_input
                .update(cx, |input, cx| input.set_value(hex, cx));
            self.style_bold = style.is_bold();
            self.style_italic = style.is_italic();
        }
        cx.notify();
    }

    /// Apply the edited colour / bold / italic to the selected style.
    pub(super) fn apply_style_override(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.style_selected else {
            return;
        };
        let lexer = self.active_lexer(cx);
        let Some(style) = self.lexer_styles(&lexer).get(index).cloned() else {
            return;
        };
        let hex = self.style_color_input.read(cx).value().trim().to_string();
        let fg = if hex.is_empty() {
            None
        } else {
            match u32::from_str_radix(hex.trim_start_matches('#'), 16) {
                Ok(value) if value <= 0xFFFFFF => Some(value),
                _ => {
                    self.status_message =
                        Some(loc_format(self.loc.get("status.invalid_color"), &[&hex]));
                    cx.notify();
                    return;
                }
            }
        };
        let mut font_style = 0u8;
        if self.style_bold {
            font_style |= 1;
        }
        if self.style_italic {
            font_style |= 2;
        }
        let entry = self
            .style_overrides
            .entry(lexer)
            .or_default()
            .entry(style.name.clone())
            .or_default();
        entry.fg_color = fg;
        entry.font_style = Some(font_style);
        let _ = npp_core::save_user_styles(&self.style_overrides);
        let overrides = self.style_overrides.clone();
        for tab in &self.tabs {
            tab.view
                .update(cx, |v, cx| v.set_style_overrides(overrides.clone(), cx));
        }
        self.status_message = Some(loc_format(
            self.loc.get("status.style_updated"),
            &[&style.name],
        ));
        cx.notify();
    }

    pub(super) fn render_style_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let lexer = self.active_lexer(cx);
        let styles = self.lexer_styles(&lexer);
        let rows: Vec<gpui::AnyElement> = styles
            .iter()
            .enumerate()
            .map(|(i, style)| {
                let label = format!(
                    "{:<24} {}",
                    style.name,
                    style
                        .fg_color
                        .map(|c| format!("#{c:06X}"))
                        .unwrap_or_else(|| "#------".to_string())
                );
                let selected = self.style_selected == Some(i);
                let row = div()
                    .id(("style-row", i))
                    .w_full()
                    .px(px(8.0))
                    .py(px(1.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.select_style(i, cx);
                    }))
                    .child(label);
                let row = if selected {
                    row.bg(rgb(theme::hover_bg()))
                } else {
                    row
                };
                row.into_any_element()
            })
            .collect();
        div()
            .key_context("StylePanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(560.0))
                    .max_h(px(560.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(loc_format(
                        self.loc.get("dialog.style_with_lexer"),
                        &[&lexer],
                    ))
                    .child(
                        div()
                            .id("style-list")
                            .max_h(px(320.0))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(rows),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(self.loc.get("style.color").to_string())
                            .child(
                                div()
                                    .w(px(120.0))
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.style_color_input.clone()),
                            )
                            .child(toggle_chip(
                                "B".to_string(),
                                "style-bold",
                                self.style_bold,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.style_bold = !this.style_bold;
                                    cx.notify();
                                }),
                            ))
                            .child(toggle_chip(
                                "I".to_string(),
                                "style-italic",
                                self.style_italic,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.style_italic = !this.style_italic;
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.apply").to_string(),
                                "style-apply",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.apply_style_override(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "style-close",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.style_dialog_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }
}
