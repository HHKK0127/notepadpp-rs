//! Print settings dialog.

use super::*;

impl NotepadApp {
    pub(super) fn render_print_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ps = &self.print_settings_draft;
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
                    .w(px(420.0))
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
                            format!("{}", ps.font_size),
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
                            format!("{}", ps.margin_top),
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
                                    let settings = this.print_settings_draft;
                                    this.config.print_settings = settings;
                                    let _ = this.config.save();
                                    this.print_active_with_settings(settings, cx);
                                }),
                            )),
                    ),
            )
    }
}
