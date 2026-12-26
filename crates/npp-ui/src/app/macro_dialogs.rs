//! Macro naming and management dialogs.

use super::*;

impl NotepadApp {
    pub(super) fn render_macro_name_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .key_context("MacroNamePanel")
            .id("macro-name-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.macro_name_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-7")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(360.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(self.loc.get("dialog.macro_name").to_string())
                    .child(
                        div()
                            .h(px(text_input::INPUT_HEIGHT))
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .rounded_md()
                            .overflow_hidden()
                            .child(self.macro_name_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.save").to_string(),
                                "macro-name-save",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.confirm_save_macro(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "macro-name-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.macro_name_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    pub(super) fn render_macro_manage_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows: Vec<gpui::AnyElement> = (0..self.macros.len())
            .map(|i| {
                let name = self.macros[i].name.clone();
                let steps = self.macros[i].steps.len();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .py(px(2.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(format!("{name} ({steps} steps)")),
                    )
                    .child(
                        div()
                            .id(("macro-play", i))
                            .px(px(8.0))
                            .py(px(1.0))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .bg(rgb(theme::surface()))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::hover_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.play_named_macro(i, window, cx);
                            }))
                            .child(self.loc.get("find.next").to_string()),
                    )
                    .child(
                        div()
                            .id(("macro-del", i))
                            .px(px(8.0))
                            .py(px(1.0))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .bg(rgb(theme::surface()))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::danger_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.delete_macro(i, cx);
                            }))
                            .child(self.loc.get("button.delete").to_string()),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .key_context("MacroManagePanel")
            .id("macro-manage-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.macro_manage_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-6")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(420.0))
                    .max_h(px(400.0))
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
                    .child(self.loc.get("dialog.macro_manage").to_string())
                    .children(rows)
                    .child(div().flex().justify_end().child(dialog_button(
                        self.loc.get("button.close").to_string(),
                        "macro-manage-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.macro_manage_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))),
            )
    }
}
