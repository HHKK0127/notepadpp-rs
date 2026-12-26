//! Character panel and clipboard history.

use super::*;

impl NotepadApp {
    pub(super) fn render_char_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let clip_items: Vec<gpui::AnyElement> = self
            .clipboard_history
            .iter()
            .rev()
            .take(20)
            .map(|text| {
                let t = text.clone();
                let label = if t.chars().count() > 40 {
                    let mut s: String = t.chars().take(40).collect();
                    s.push_str("...");
                    s
                } else {
                    t.clone()
                };
                let id = gpui::SharedString::from(label.clone());
                div()
                    .id(id)
                    .px(px(6.0))
                    .py(px(3.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let Some(view) = this.tabs.get(this.active_index()).map(|t| t.view.clone())
                        else {
                            return;
                        };
                        view.update(cx, |v, cx| {
                            v.state.insert_str_multi(&t);
                            cx.notify();
                        });
                    }))
                    .child(label)
                    .into_any_element()
            })
            .collect();

        div()
            .id("char-panel")
            .key_context("CharPanel")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.char_panel_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("dialog-content-2")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(380.0))
                    .max_h(relative(0.8))
                    .flex()
                    .flex_col()
                    .p(px(12.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .text_base()
                            .mb(px(4.0))
                            .child(self.loc.get("char.clipboard").to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .max_h(px(200.0))
                            .children(clip_items),
                    )
                    .child(div().h(px(1.0)).my(px(6.0)).bg(rgb(theme::chrome_border())))
                    .child(
                        div()
                            .text_base()
                            .mb(px(4.0))
                            .child(self.loc.get("char.panel").to_string()),
                    )
                    .child(
                        div().flex().flex_wrap().gap(px(2.0)).children(
                            [
                                "\u{2190}", "\u{2191}", "\u{2192}", "\u{2193}", "\u{2194}",
                                "\u{2195}", "\u{00B1}", "\u{00D7}", "\u{00F7}", "\u{221A}",
                                "\u{221E}", "\u{2248}", "\u{2013}", "\u{2014}", "\u{2022}",
                                "\u{00B7}", "\u{2026}", "\u{2032}", "$", "\u{00A2}", "\u{00A3}",
                                "\u{00A5}", "\u{20AC}", "\u{20B1}", "\u{03B1}", "\u{03B2}",
                                "\u{03B3}", "\u{03B4}", "\u{03B5}", "\u{03C0}", "\u{300C}",
                                "\u{300D}", "\u{300E}", "\u{300F}", "\u{3010}", "\u{3011}",
                            ]
                            .iter()
                            .map(|ch_str| {
                                let ch = ch_str.to_string();
                                let ch_display = ch.clone();
                                let id = gpui::SharedString::from(format!("ch-{ch}"));
                                div()
                                    .id(id)
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                                    .rounded_sm()
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            let Some(view) = this
                                                .tabs
                                                .get(this.active_index())
                                                .map(|t| t.view.clone())
                                            else {
                                                return;
                                            };
                                            view.update(cx, |v, cx| {
                                                v.state.insert_str_multi(&ch);
                                                cx.notify();
                                            });
                                        },
                                    ))
                                    .child(ch_display)
                                    .into_any_element()
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(rgb(theme::chrome_border()))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "char-close",
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.char_panel_open = false;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }
}
