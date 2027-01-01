//! Style override dialog.

use super::*;

/// Style tables editable for `language`.
///
/// `.php` documents use the `html` table for markup outside PHP tags while
/// embedded PHP tokens resolve against the `php` table, so the dialog exposes
/// both. Every other language keeps its single lexer table (including UDL
/// lexers).
pub(super) fn style_lexers_for_language(language: Language) -> Vec<&'static str> {
    if language.name() == "php" {
        vec!["html", "php"]
    } else {
        vec![language.lexer()]
    }
}

/// Style table selected when the dialog opens for `language`.
pub(super) fn default_style_lexer(language: Language) -> &'static str {
    style_lexers_for_language(language)
        .into_iter()
        .next()
        .unwrap_or_else(|| language.lexer())
}

/// Style table that receives overrides for `language` and the selected table.
///
/// Falls back to the default table when `selected` is not editable for
/// `language`.
pub(super) fn style_override_lexer(language: Language, selected: Option<&str>) -> &'static str {
    let lexers = style_lexers_for_language(language);
    selected
        .and_then(|name| lexers.iter().copied().find(|lexer| *lexer == name))
        .unwrap_or_else(|| default_style_lexer(language))
}

/// Store an override in the style table chosen for `language`.
pub(super) fn store_style_override(
    style_overrides: &mut npp_core::UserStyles,
    language: Language,
    selected: Option<&str>,
    style_name: &str,
    fg_color: Option<u32>,
    font_style: u8,
) {
    let lexer = style_override_lexer(language, selected);
    let entry = style_overrides
        .entry(lexer.to_string())
        .or_default()
        .entry(style_name.to_string())
        .or_default();
    entry.fg_color = fg_color;
    entry.font_style = Some(font_style);
}

impl NotepadApp {
    /// Language of the active document.
    pub(super) fn active_language(&self, cx: &Context<Self>) -> Language {
        self.tabs
            .get(self.active_index())
            .map(|t| t.view.read(cx).state.language())
            .unwrap_or_default()
    }

    /// Style table currently shown in the dialog.
    pub(super) fn active_style_lexer(&self, cx: &Context<Self>) -> &'static str {
        let language = self.active_language(cx);
        style_override_lexer(language, self.style_lexer.as_deref())
    }

    /// Styles of `lexer` from the active theme table.
    pub(super) fn lexer_styles(&self, lexer: &str) -> Vec<npp_core::StyleDef> {
        npp_core::StyleTable::active()
            .lexer(lexer)
            .map(|l| l.styles.clone())
            .unwrap_or_default()
    }

    /// Switch the style table shown in the dialog and clear the active row.
    pub(super) fn select_style_lexer(&mut self, lexer: &str, cx: &mut Context<Self>) {
        self.style_lexer = Some(lexer.to_string());
        self.style_selected = None;
        self.style_bold = false;
        self.style_italic = false;
        self.style_color_input
            .update(cx, |input, cx| input.set_value(String::new(), cx));
        cx.notify();
    }

    /// Switch the active syntax theme, persist it and restyle every tab.
    pub(super) fn select_style_theme(&mut self, theme: &str, cx: &mut Context<Self>) {
        let active = npp_core::set_active_theme(theme);
        self.config.style_theme = active.to_string();
        let saved = self.config.save();
        // A new theme changes the style list, so any selected row / colour
        // input from the previous theme would be stale.
        self.style_selected = None;
        self.style_bold = false;
        self.style_italic = false;
        self.style_color_input
            .update(cx, |input, cx| input.set_value(String::new(), cx));
        let overrides = self.style_overrides.clone();
        for tab in &self.tabs {
            tab.view
                .update(cx, |v, cx| v.set_style_overrides(overrides.clone(), cx));
        }
        self.status_message = Some(match saved {
            Ok(()) => loc_format(self.loc.get("status.theme_updated"), &[active]),
            Err(err) => loc_format(self.loc.get("status.save_failed"), &[&err.to_string()]),
        });
        cx.notify();
    }

    /// Select a style row and load its colour / bold / italic into the inputs.
    pub(super) fn select_style(&mut self, index: usize, cx: &mut Context<Self>) {
        self.style_selected = Some(index);
        let lexer = self.active_style_lexer(cx);
        if let Some(style) = self.lexer_styles(lexer).get(index) {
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
        let language = self.active_language(cx);
        let lexer = style_override_lexer(language, self.style_lexer.as_deref());
        let Some(style) = self.lexer_styles(lexer).get(index).cloned() else {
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
        store_style_override(
            &mut self.style_overrides,
            language,
            self.style_lexer.as_deref(),
            &style.name,
            fg,
            font_style,
        );
        let saved = npp_core::save_user_styles(&self.style_overrides);
        let overrides = self.style_overrides.clone();
        for tab in &self.tabs {
            tab.view
                .update(cx, |v, cx| v.set_style_overrides(overrides.clone(), cx));
        }
        self.status_message = Some(match saved {
            Ok(()) => loc_format(self.loc.get("status.style_updated"), &[&style.name]),
            Err(err) => loc_format(self.loc.get("status.save_failed"), &[&err.to_string()]),
        });
        cx.notify();
    }

    pub(super) fn render_style_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let language = self.active_language(cx);
        let lexers = style_lexers_for_language(language);
        let lexer = style_override_lexer(language, self.style_lexer.as_deref());
        let styles = self.lexer_styles(lexer);
        let active_theme = npp_core::active_theme_name();
        let theme_chips: Vec<gpui::AnyElement> = npp_core::theme_names()
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                toggle_chip(
                    name.to_string(),
                    ("style-theme", i),
                    name == active_theme,
                    cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.select_style_theme(name, cx);
                    }),
                )
                .into_any_element()
            })
            .collect();
        let switcher = (lexers.len() > 1).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .children(lexers.iter().enumerate().map(|(i, name)| {
                    let name = *name;
                    toggle_chip(
                        name.to_string(),
                        ("style-lexer", i),
                        name == lexer,
                        cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.select_style_lexer(name, cx);
                        }),
                    )
                    .into_any_element()
                }))
        });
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
                    .w(px(620.0))
                    .max_h(px(660.0))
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
                        &[lexer],
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(self.loc.get("style.theme").to_string())
                            .child(
                                div()
                                    .id("style-theme-list")
                                    .max_h(px(84.0))
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(4.0))
                                    .children(theme_chips),
                            ),
                    )
                    .children(switcher)
                    .child(
                        div()
                            .id("style-list")
                            .max_h(px(260.0))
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
                                    this.style_lexer = None;
                                    this.style_selected = None;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::SyntaxStyles;
    use npp_core::{Embedded, StyleTable, TokenKind};

    #[test]
    fn php_documents_expose_html_and_php_style_tables() {
        let php = Language::from_name("php");
        assert_eq!(style_lexers_for_language(php), vec!["html", "php"]);
        assert_eq!(default_style_lexer(php), "html");

        let html = Language::from_name("html");
        assert_eq!(style_lexers_for_language(html), vec![html.lexer()]);
        assert_eq!(default_style_lexer(html), html.lexer());

        let css = Language::from_name("css");
        assert_eq!(style_lexers_for_language(css), vec![css.lexer()]);
        assert_eq!(default_style_lexer(css), css.lexer());

        let rust = Language::from_name("rust");
        assert_eq!(style_lexers_for_language(rust), vec![rust.lexer()]);
        assert_eq!(default_style_lexer(rust), rust.lexer());

        let plain = Language::plain();
        assert_eq!(style_lexers_for_language(plain), vec![plain.lexer()]);
    }

    #[test]
    fn style_override_lexer_uses_selected_table_only_when_valid() {
        let php = Language::from_name("php");
        assert_eq!(style_override_lexer(php, None), "html");
        assert_eq!(style_override_lexer(php, Some("html")), "html");
        assert_eq!(style_override_lexer(php, Some("php")), "php");
        assert_eq!(style_override_lexer(php, Some("css")), "html");

        let html = Language::from_name("html");
        assert_eq!(style_override_lexer(html, Some("php")), html.lexer());
    }

    #[test]
    fn php_override_applies_to_embedded_php_tokens() {
        let php = Language::from_name("php");
        let mut overrides = npp_core::UserStyles::new();
        store_style_override(
            &mut overrides,
            php,
            Some("php"),
            "VARIABLE",
            Some(0x111222),
            0,
        );
        assert!(!overrides.contains_key("html"));
        assert_eq!(
            overrides
                .get("php")
                .and_then(|styles| styles.get("VARIABLE"))
                .and_then(|entry| entry.fg_color),
            Some(0x111222)
        );
        let html_style = StyleTable::embedded().lexer("html").expect("html style");
        let syntax = SyntaxStyles::new(Some(html_style), Some(&overrides));
        assert_eq!(
            syntax
                .style(TokenKind::Variable, Embedded::Php)
                .and_then(|style| style.fg_color),
            Some(0x111222)
        );
    }
}
