//! Key-binding editor dialog.

use super::*;

impl NotepadApp {
    /// Current key for a rebindable command (override or default).
    pub(super) fn current_key(&self, id: &str, default: &str) -> String {
        self.config
            .keybindings
            .get(id)
            .cloned()
            .unwrap_or_else(|| default.to_string())
    }

    /// Select a key-binding row and load its key into the input.
    pub(super) fn select_key_binding(&mut self, index: usize, cx: &mut Context<Self>) {
        self.keys_selected = Some(index);
        if let Some((id, _, default)) = REBINDABLE_KEYS.get(index) {
            let key = self.current_key(id, default);
            self.keys_input
                .update(cx, |input, cx| input.set_value(key, cx));
        }
        cx.notify();
    }

    /// Apply the input key to the selected command.
    pub(super) fn apply_key_binding(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.keys_selected else {
            return;
        };
        let Some((id, _, _)) = REBINDABLE_KEYS.get(index) else {
            return;
        };
        let key = self.keys_input.read(cx).value().trim().to_string();
        if key.is_empty() {
            return;
        }
        // Cache and validate the keystroke string without Box::leak.
        let leaked = cache_key(key.clone());
        if gpui::Keystroke::parse(leaked).is_err() {
            self.status_message = Some(loc_format(
                self.loc.get("status.invalid_keystroke"),
                &[&key],
            ));
            cx.notify();
            return;
        }
        self.config
            .keybindings
            .insert((*id).to_string(), key.clone());
        let _ = self.config.save();
        self.status_message = Some(loc_format(self.loc.get("status.key_bound"), &[id, &key]));
        cx.notify();
    }

    /// Remove the override for the selected command (restore the default).
    pub(super) fn reset_key_binding(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.keys_selected else {
            return;
        };
        let Some((id, _, default)) = REBINDABLE_KEYS.get(index) else {
            return;
        };
        self.config.keybindings.remove(*id);
        let _ = self.config.save();
        self.keys_input
            .update(cx, |input, cx| input.set_value(default.to_string(), cx));
        self.status_message = Some(loc_format(self.loc.get("status.key_reset"), &[id, default]));
        cx.notify();
    }

    pub(super) fn render_keys_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows: Vec<gpui::AnyElement> = REBINDABLE_KEYS
            .iter()
            .enumerate()
            .map(|(i, (id, label_key, default))| {
                let label = self.loc.get(label_key).to_string();
                let key = self.current_key(id, default);
                let selected = self.keys_selected == Some(i);
                let row = div()
                    .id(("keybind", i))
                    .w_full()
                    .px(px(8.0))
                    .py(px(3.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.select_key_binding(i, cx);
                    }))
                    .child(div().flex_1().min_w_0().child(label))
                    .child(div().text_color(rgb(theme::text_muted())).child(key));
                let row = if selected {
                    row.bg(rgb(theme::hover_bg()))
                } else {
                    row
                };
                row.into_any_element()
            })
            .collect();
        div()
            .key_context("KeysPanel")
            .id("keys-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.keys_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-2")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(460.0))
                    .max_h(px(520.0))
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
                    .child(self.loc.get("dialog.key_bindings").to_string())
                    .children(rows)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(text_input::INPUT_HEIGHT))
                                    .border_1()
                                    .border_color(rgb(theme::chrome_border()))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .child(self.keys_input.clone()),
                            )
                            .child(dialog_button(
                                self.loc.get("button.apply").to_string(),
                                "keys-apply",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.apply_key_binding(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.reset").to_string(),
                                "keys-reset",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.reset_key_binding(cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.close").to_string(),
                                "keys-close",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.keys_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }
}
