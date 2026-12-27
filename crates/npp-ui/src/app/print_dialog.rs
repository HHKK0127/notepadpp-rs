//! Print settings dialog.

use super::*;

impl NotepadApp {
    pub(super) fn render_print_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ps = self.print_settings_draft.clone();
        let input_box = |input: gpui::Entity<TextInput>| {
            div()
                .flex_1()
                .min_w_0()
                .h(px(text_input::INPUT_HEIGHT))
                .border_1()
                .border_color(rgb(theme::chrome_border()))
                .rounded_md()
                .overflow_hidden()
                .child(input)
        };
        let option_labels = [
            ("print.option_normal", 0u8),
            ("print.option_invert", 1),
            ("print.option_black", 2),
            ("print.option_color", 3),
        ];
        let auto_label = self.loc.get("print.auto").to_string();
        let header_size_label = if ps.header_font_size > 0 {
            ps.header_font_size.to_string()
        } else {
            auto_label.clone()
        };
        let footer_size_label = if ps.footer_font_size > 0 {
            ps.footer_font_size.to_string()
        } else {
            auto_label
        };
        div()
            .id("print-settings-backdrop")
            .key_context("PrintSettings")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.print_settings_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-4")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(580.0))
                    .max_h(px(700.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .gap(px(8.0))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .text_base()
                            .child(self.loc.get("print.title").to_string()),
                    )
                    .child(settings_row(
                        self.loc.get("print.paper"),
                        div().flex().gap(px(4.0)).children(
                            npp_core::pdf::PaperSize::all()
                                .iter()
                                .enumerate()
                                .map(|(i, p)| {
                                    toggle_chip(
                                        p.label().to_string(),
                                        ("set-paper", i),
                                        *p == ps.paper,
                                        cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                            this.print_settings_draft.paper =
                                                npp_core::pdf::PaperSize::all()[i];
                                            cx.notify();
                                        }),
                                    )
                                    .into_any_element()
                                }),
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.font_size"),
                        stepper(
                            ps.font_size.to_string(),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.font_size =
                                    (this.print_settings_draft.font_size - 1).max(6);
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.font_size =
                                    (this.print_settings_draft.font_size + 1).min(24);
                                cx.notify();
                            }),
                            "set-print-font-dec",
                            "set-print-font-inc",
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.margin"),
                        stepper(
                            ps.margin_top.to_string(),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.margin_top =
                                    (this.print_settings_draft.margin_top - 5).max(10);
                                this.print_settings_draft.margin_bottom =
                                    this.print_settings_draft.margin_top;
                                this.print_settings_draft.margin_left =
                                    this.print_settings_draft.margin_top;
                                this.print_settings_draft.margin_right =
                                    this.print_settings_draft.margin_top;
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.margin_top =
                                    (this.print_settings_draft.margin_top + 5).min(150);
                                this.print_settings_draft.margin_bottom =
                                    this.print_settings_draft.margin_top;
                                this.print_settings_draft.margin_left =
                                    this.print_settings_draft.margin_top;
                                this.print_settings_draft.margin_right =
                                    this.print_settings_draft.margin_top;
                                cx.notify();
                            }),
                            "set-print-margin-dec",
                            "set-print-margin-inc",
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.from_page"),
                        input_box(self.print_page_from_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.to_page"),
                        input_box(self.print_page_to_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.line_numbers"),
                        toggle_switch(
                            "set-print-linenumbers",
                            ps.line_numbers,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.line_numbers =
                                    !this.print_settings_draft.line_numbers;
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.form_feed"),
                        toggle_switch(
                            "set-print-formfeed",
                            ps.form_feed_page_break,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.print_settings_draft.form_feed_page_break =
                                    !this.print_settings_draft.form_feed_page_break;
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.print_option"),
                        div().flex().items_center().gap(px(4.0)).children(
                            option_labels
                                .into_iter()
                                .enumerate()
                                .map(|(i, (key, value))| {
                                    toggle_chip(
                                        self.loc.get(key).to_string(),
                                        ("set-print-option", i),
                                        ps.print_option == value,
                                        cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                            this.print_settings_draft.print_option = value;
                                            cx.notify();
                                        }),
                                    )
                                }),
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.header_left"),
                        input_box(self.print_header_left_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.header_middle"),
                        input_box(self.print_header_middle_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.header_right"),
                        input_box(self.print_header_right_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.footer_left"),
                        input_box(self.print_footer_left_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.footer_middle"),
                        input_box(self.print_footer_middle_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.footer_right"),
                        input_box(self.print_footer_right_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.header_font_name"),
                        input_box(self.print_header_font_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.header_font_style"),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(toggle_chip(
                                self.loc.get("print.font_bold").to_string(),
                                "set-print-hbold",
                                ps.header_font_style & 1 != 0,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.print_settings_draft.header_font_style ^= 1;
                                    cx.notify();
                                }),
                            ))
                            .child(toggle_chip(
                                self.loc.get("print.font_italic").to_string(),
                                "set-print-hitalic",
                                ps.header_font_style & 2 != 0,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.print_settings_draft.header_font_style ^= 2;
                                    cx.notify();
                                }),
                            )),
                    ))
                    .child(settings_row(
                        self.loc.get("print.header_font_size"),
                        stepper(
                            header_size_label,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                let size = &mut this.print_settings_draft.header_font_size;
                                *size = (*size - 1).max(0);
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                let size = &mut this.print_settings_draft.header_font_size;
                                *size = (*size + 1).clamp(1, 72);
                                cx.notify();
                            }),
                            "set-print-hfont-dec",
                            "set-print-hfont-inc",
                        ),
                    ))
                    .child(settings_row(
                        self.loc.get("print.footer_font_name"),
                        input_box(self.print_footer_font_input.clone()),
                    ))
                    .child(settings_row(
                        self.loc.get("print.footer_font_style"),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(toggle_chip(
                                self.loc.get("print.font_bold").to_string(),
                                "set-print-fbold",
                                ps.footer_font_style & 1 != 0,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.print_settings_draft.footer_font_style ^= 1;
                                    cx.notify();
                                }),
                            ))
                            .child(toggle_chip(
                                self.loc.get("print.font_italic").to_string(),
                                "set-print-fitalic",
                                ps.footer_font_style & 2 != 0,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.print_settings_draft.footer_font_style ^= 2;
                                    cx.notify();
                                }),
                            )),
                    ))
                    .child(settings_row(
                        self.loc.get("print.footer_font_size"),
                        stepper(
                            footer_size_label,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                let size = &mut this.print_settings_draft.footer_font_size;
                                *size = (*size - 1).max(0);
                                cx.notify();
                            }),
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                let size = &mut this.print_settings_draft.footer_font_size;
                                *size = (*size + 1).clamp(1, 72);
                                cx.notify();
                            }),
                            "set-print-ffont-dec",
                            "set-print-ffont-inc",
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "print-cancel",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.print_settings_open = false;
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.apply").to_string(),
                                "print-ok",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.print_settings_open = false;
                                    let mut settings = this.print_settings_draft.clone();
                                    settings.header_left =
                                        this.print_header_left_input.read(cx).value().to_string();
                                    settings.header_middle =
                                        this.print_header_middle_input.read(cx).value().to_string();
                                    settings.header_right =
                                        this.print_header_right_input.read(cx).value().to_string();
                                    settings.header_font_name = this
                                        .print_header_font_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .to_string();
                                    settings.footer_font_name = this
                                        .print_footer_font_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .to_string();
                                    settings.footer_left =
                                        this.print_footer_left_input.read(cx).value().to_string();
                                    settings.footer_middle =
                                        this.print_footer_middle_input.read(cx).value().to_string();
                                    settings.footer_right =
                                        this.print_footer_right_input.read(cx).value().to_string();
                                    settings = settings.sanitized();
                                    this.config.print_settings = settings.clone();
                                    let _ = this.config.save();
                                    let from = this
                                        .print_page_from_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .parse::<usize>()
                                        .ok();
                                    let to = this
                                        .print_page_to_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .parse::<usize>()
                                        .ok();
                                    let range = npp_core::pdf::PrintPageRange::new(from, to);
                                    let range = (!range.is_empty()).then_some(range);
                                    this.print_active_with_settings(settings, range, cx);
                                }),
                            )),
                    ),
            )
    }
}
