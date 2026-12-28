//! Status bar and status menus.

use super::*;

impl NotepadApp {
    pub(super) fn render_status_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (text, eol_label, enc_label, lang_label) =
            if let Some(tab) = self.tabs.get(self.active_index()) {
                let v = tab.view.read(cx);
                let state = &v.state;
                let (line, col) = state.line_col();
                let col = col + state.head_virtual();
                let selected_count = state.selected_char_count();
                let mixed = if state.has_mixed_eol() {
                    self.loc.get("status.mixed")
                } else {
                    ""
                };
                let text = format!(
                    "{} {}, {} {}   |   {} {}   |   {} {}   |   {} {}",
                    self.loc.get("status.ln"),
                    line + 1,
                    self.loc.get("status.col"),
                    col + 1,
                    self.loc.get("status.sel"),
                    selected_count,
                    state.char_len(),
                    self.loc.get("status.chars"),
                    state.line_count(),
                    self.loc.get("status.lines")
                );
                (
                    text,
                    format!("{}{}", eol_label(&self.loc, state.eol()), mixed),
                    state.encoding().label().to_string(),
                    if state.language() == Language::plain() {
                        self.loc.get("lang.normal").to_string()
                    } else {
                        state.language().short_name().to_string()
                    },
                )
            } else {
                (String::new(), String::new(), String::new(), String::new())
            };
        let doc_id = self
            .tabs
            .get(self.active_index())
            .map(|tab| tab.doc_id.clone())
            .unwrap_or_default();
        let message = self.status_message.clone().unwrap_or_default();
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(24.0))
            .px(px(8.0))
            .bg(rgb(theme::status_bg()))
            .border_t_1()
            .border_color(rgb(theme::chrome_border()))
            .text_xs()
            .text_color(rgb(theme::text()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        crate::components::Label::new(text)
                            .size(crate::components::LabelSize::Small),
                    )
                    .when(!doc_id.is_empty(), |el| {
                        el.child(
                            crate::components::Label::new(loc_format(
                                self.loc.get("status.document_id"),
                                &[&doc_id],
                            ))
                            .color(theme::text_muted())
                            .size(crate::components::LabelSize::Small),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        crate::components::Label::new(message)
                            .color(theme::text_muted())
                            .size(crate::components::LabelSize::Small),
                    )
                    .child(status_chip(
                        eol_label,
                        "status-eol",
                        self.status_menu == Some(StatusMenu::Eol),
                        self.loc.get("status.eol_tooltip").to_string(),
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.toggle_status_menu(StatusMenu::Eol, cx)
                        }),
                    ))
                    .child(status_chip(
                        enc_label,
                        "status-enc",
                        self.status_menu == Some(StatusMenu::Encoding),
                        self.loc.get("menu.encoding").to_string(),
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.toggle_status_menu(StatusMenu::Encoding, cx)
                        }),
                    ))
                    .child(status_chip(
                        lang_label,
                        "status-lang",
                        self.status_menu == Some(StatusMenu::Language),
                        self.loc.get("menu.language").to_string(),
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.toggle_status_menu(StatusMenu::Language, cx)
                        }),
                    )),
            )
    }

    pub(super) fn toggle_status_menu(&mut self, menu: StatusMenu, cx: &mut Context<Self>) {
        self.status_menu = if self.status_menu == Some(menu) {
            None
        } else {
            Some(menu)
        };
        cx.notify();
    }

    pub(super) fn render_status_menu(
        &mut self,
        menu: StatusMenu,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (cur_eol, cur_enc, cur_lang) = self
            .tabs
            .get(self.active_index())
            .map(|tab| {
                let view = tab.view.read(cx);
                (
                    view.state.eol(),
                    view.state.encoding(),
                    view.state.language(),
                )
            })
            .unwrap_or((Eol::Lf, Encoding::Utf8, Language::plain()));

        let (title, body): (String, gpui::AnyElement) = match menu {
            StatusMenu::Eol => {
                let options = [Eol::Lf, Eol::CrLf, Eol::Cr];
                let items: Vec<gpui::AnyElement> = options
                    .iter()
                    .enumerate()
                    .map(|(i, &eol)| {
                        menu_item(
                            eol_label(&self.loc, eol).to_string(),
                            eol == cur_eol,
                            ("eol-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.apply_eol(eol, cx)
                            }),
                        )
                        .into_any_element()
                    })
                    .collect();
                (
                    self.loc.get("status.eol_title").to_string(),
                    div()
                        .flex()
                        .flex_col()
                        .w(px(280.0))
                        .children(items)
                        .into_any_element(),
                )
            }
            StatusMenu::Encoding => {
                let mut options: Vec<Encoding> = vec![
                    Encoding::Ansi,
                    Encoding::Utf8,
                    Encoding::Utf8Bom,
                    Encoding::Utf16Be,
                    Encoding::Utf16Le,
                ];
                options.extend(
                    npp_core::CODE_PAGES
                        .iter()
                        .map(|info| Encoding::CodePage(info.code_page)),
                );
                options.extend(
                    npp_core::oem::OEM_PAGES
                        .iter()
                        .map(|page| Encoding::CodePage(page.code_page)),
                );
                let items: Vec<gpui::AnyElement> = options
                    .iter()
                    .enumerate()
                    .map(|(i, &encoding)| {
                        menu_item(
                            encoding.label().to_string(),
                            encoding == cur_enc,
                            ("enc-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.apply_encoding(encoding, cx)
                            }),
                        )
                        .into_any_element()
                    })
                    .collect();
                (
                    self.loc.get("menu.encoding").to_string(),
                    div()
                        .flex()
                        .flex_col()
                        .w(px(280.0))
                        .children(items)
                        .into_any_element(),
                )
            }
            StatusMenu::Language => {
                let table = LanguageTable::embedded();
                let items: Vec<gpui::AnyElement> = table
                    .all()
                    .iter()
                    .enumerate()
                    .map(|(i, def)| {
                        let language = Language::from_name(&def.name);
                        let label = if language == Language::plain() {
                            self.loc.get("lang.normal").to_string()
                        } else {
                            def.short_name.clone()
                        };
                        menu_item(
                            label,
                            language == cur_lang,
                            ("lang-item", i),
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.apply_language(language, cx)
                            }),
                        )
                        .w(px(170.0))
                        .into_any_element()
                    })
                    .collect();
                (
                    self.loc.get("menu.language").to_string(),
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(2.0))
                        .w(px(880.0))
                        .children(items)
                        .into_any_element(),
                )
            }
        };

        div()
            .absolute()
            .bottom(px(26.0))
            .right(px(8.0))
            .max_h(px(460.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(8.0))
            .rounded_md()
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(div().text_color(rgb(theme::text_muted())).child(title))
            .child(body)
    }
}

/// Localized label for an EOL mode.
fn eol_label(loc: &npp_core::Localization, eol: Eol) -> &str {
    loc.get(match eol {
        Eol::Lf => "menu.eol_lf",
        Eol::CrLf => "menu.eol_crlf",
        Eol::Cr => "menu.eol_cr",
    })
}
