//! Menu bar, toolbar and tab bar rendering.

use super::*;

impl NotepadApp {
    // ---- rendering -------------------------------------------------------

    pub(super) fn render_menu_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        #[cfg(not(target_os = "windows"))]
        let maximized = window.is_maximized();
        let mut bar = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.0))
            .px(px(8.0))
            .bg(rgb(theme::chrome_bg()))
            .border_b_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .min_w_0()
                    .overflow_hidden()
                    .children(MENU_KEYS.iter().enumerate().map(|(i, key)| {
                        let label = self.loc.get(key).to_string();
                        let bg = if self.menu_open == Some(i) {
                            rgb(theme::hover_bg())
                        } else {
                            rgb(theme::chrome_bg())
                        };
                        div()
                            .id(("menu", i))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_md()
                            .bg(bg)
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::hover_bg())))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.menu_open = if this.menu_open == Some(i) {
                                    None
                                } else {
                                    Some(i)
                                };
                                cx.notify();
                            }))
                            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _w, cx| {
                                if this.menu_open.is_some() && this.menu_open != Some(i) {
                                    this.menu_open = Some(i);
                                    cx.notify();
                                }
                            }))
                            .child(label)
                    })),
            )
            .child(window_drag_handle());
        // Windows uses the native titlebar caption buttons; drawing our own
        // here would duplicate minimize / maximize / close controls.
        #[cfg(not(target_os = "windows"))]
        {
            bar = bar.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .child(window_control_button(
                        "—".to_string(),
                        "wc-minimize",
                        cx.listener(|_this, _: &ClickEvent, window, _cx| {
                            window.minimize_window();
                        }),
                    ))
                    .child(window_control_button(
                        if maximized {
                            "▣".to_string()
                        } else {
                            "▢".to_string()
                        },
                        "wc-maximize",
                        cx.listener(|_this, _: &ClickEvent, window, _cx| {
                            window.zoom_window();
                        }),
                    ))
                    .child(window_control_button(
                        "✕".to_string(),
                        "wc-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.request_quit(window, cx);
                        }),
                    )),
            );
        }
        bar
    }

    /// Build a tooltip handler showing the localized command name and the
    /// shortcut currently bound to `id` (falling back to `default`).
    pub(super) fn tooltip_for(
        &self,
        id: &str,
        label_key: &str,
        default: &str,
    ) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
        let title = self.loc.get(label_key).to_string();
        let shortcut = crate::components::format_shortcut(&self.current_key(id, default));
        crate::components::Tooltip::for_action(title, shortcut)
    }

    pub(super) fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let show_new = self.config.toolbar_show_new;
        let show_open = self.config.toolbar_show_open;
        let show_save = self.config.toolbar_show_save;
        let show_save_as = self.config.toolbar_show_save_as;
        let show_settings = self.config.toolbar_show_settings;
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .h(px(30.0))
            .px(px(8.0))
            .bg(rgb(theme::chrome_bg()))
            .border_b_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .children(show_new.then(|| {
                toolbar_button(
                    self.loc.get("menu.new").to_string(),
                    "tb-new",
                    self.tooltip_for("new", "menu.new", "ctrl-n"),
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.on_new_tab(&NewTab, window, cx)
                    }),
                )
            }))
            .children(show_open.then(|| {
                toolbar_button(
                    self.loc.get("menu.open").to_string(),
                    "tb-open",
                    self.tooltip_for("open", "menu.open", "ctrl-o"),
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.on_open_file(&OpenFile, window, cx)
                    }),
                )
            }))
            .children(show_save.then(|| {
                toolbar_button(
                    self.loc.get("menu.save").to_string(),
                    "tb-save",
                    self.tooltip_for("save", "menu.save", "ctrl-s"),
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.on_save_file(&SaveFile, window, cx)
                    }),
                )
            }))
            .children(show_save_as.then(|| {
                toolbar_button(
                    self.loc.get("menu.save_as").to_string(),
                    "tb-save-as",
                    self.tooltip_for("save_as", "menu.save_as", "ctrl-shift-s"),
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.on_save_file_as(&SaveFileAs, window, cx)
                    }),
                )
            }))
            .children(show_settings.then(|| {
                toolbar_button(
                    self.loc.get("menu.settings_item").to_string(),
                    "tb-settings",
                    self.tooltip_for("settings", "menu.settings_item", "ctrl-,"),
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.on_open_settings(&OpenSettings, window, cx)
                    }),
                )
            }))
    }

    /// Tab-bar mouse wheel handling matching upstream TabBar:
    /// Ctrl = wrap previous/next, Ctrl+Shift = first/last,
    /// Shift (drag enabled) = move active tab with wrapping,
    /// Shift (drag disabled) = previous/next without wrapping.
    fn on_tab_bar_scroll(
        &mut self,
        event: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta_y = match event.delta {
            gpui::ScrollDelta::Lines(p) => p.y,
            gpui::ScrollDelta::Pixels(p) => p.y.as_f32(),
        };
        if delta_y == 0.0 || self.tabs.len() < 2 {
            return;
        }
        let forward = delta_y < 0.0;
        let shift = event.modifiers.shift;
        let control = event.modifiers.control;
        if !control && !shift {
            // Plain wheel scrolls a horizontally overflowing native tab strip;
            // the GPUI bar wraps/clips tabs instead, so there is no offset.
            return;
        }
        let count = self.tabs.len();
        let current = self.active_index();
        if control && shift {
            self.set_focused_index(if forward { count - 1 } else { 0 });
        } else if shift && self.config.tab_drag_and_drop {
            let next = if forward {
                (current + 1) % count
            } else {
                (current + count - 1) % count
            };
            if next != current {
                self.move_tab(current, next, cx);
                self.set_focused_index(next);
            }
        } else if control {
            let next = if forward {
                (current + 1) % count
            } else {
                (current + count - 1) % count
            };
            self.set_focused_index(next);
        } else {
            // Shift without drag-and-drop: stop at the ends.
            let next = if forward {
                (current + 1).min(count - 1)
            } else {
                current.saturating_sub(1)
            };
            if next != current {
                self.set_focused_index(next);
            }
        }
        self.focus_active(window, cx);
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn render_tab_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let wrap = self.config.multi_line_tab;
        let vertical = self.config.tab_vertical;
        let compact_len = self.config.tab_compact_label_len;
        let mut row = div()
            .flex()
            .when(vertical, |d| d.flex_col().items_start())
            .when(wrap && !vertical, |d| d.flex_wrap())
            .items_center()
            .min_h(px(30.0))
            .bg(rgb(theme::chrome_bg()))
            .border_b_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .on_scroll(cx.listener(Self::on_tab_bar_scroll));

        // Disambiguate tab titles: when two tabs share a file name, show just
        // enough trailing path components to tell them apart.
        let tab_labels: Vec<String> = {
            let paths: Vec<Option<std::path::PathBuf>> = self
                .tabs
                .iter()
                .map(|t| {
                    t.view
                        .read(cx)
                        .state
                        .path()
                        .map(std::path::Path::to_path_buf)
                })
                .collect();
            let with_path: Vec<&std::path::Path> =
                paths.iter().filter_map(|p| p.as_deref()).collect();
            let mut disambiguated =
                npp_core::disambiguate::disambiguate_paths(&with_path).into_iter();
            paths
                .iter()
                .enumerate()
                .map(|(i, p)| match p {
                    Some(_) => disambiguated.next().unwrap_or_default(),
                    None => self.display_tab_name(i, cx),
                })
                .collect()
        };
        let tab_labels: Vec<String> = tab_labels
            .into_iter()
            .map(|label| {
                if compact_len > 0 && label.chars().count() > compact_len {
                    let mut truncated: String = label.chars().take(compact_len).collect();
                    truncated.push('…');
                    truncated
                } else {
                    label
                }
            })
            .collect();

        let active_tab = self.active_index();
        let close_button_enabled = self.config.tab_close_button;
        let pin_button_enabled = self.config.tab_pin_button;
        let inactive_buttons = self.config.tab_buttons_on_inactive_tabs;
        let only_pinned_button = self.config.tab_show_only_pinned_button;
        let double_click_close = self.config.tab_double_click2_close;
        for i in 0..self.tabs.len() {
            let dirty = self.tabs[i].view.read(cx).state.is_dirty();
            let title = tab_labels[i].clone();
            let is_active = i == self.active || (self.split_open && i == self.secondary);
            let bg = if is_active {
                theme::tab_active_bg()
            } else {
                theme::tab_inactive_bg()
            };
            let pinned = self.tabs[i].pinned;
            let color = self.tabs[i].color;
            let mut title_text = title;
            if pinned {
                title_text = format!("◆ {title_text}");
            }
            let drag_title = if dirty {
                format!("{title_text} ●")
            } else {
                title_text.clone()
            };
            let mut container = div()
                .relative()
                .flex()
                .items_center()
                .h(px(30.0))
                .bg(rgb(bg))
                .border_r_1()
                .border_color(rgb(theme::chrome_border()));
            if let Some(c) = color {
                let accent = TAB_COLORS[(c as usize).min(TAB_COLORS.len() - 1)];
                container = container.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(3.0))
                        .bg(rgb(accent)),
                );
            }
            let mut container = container.child(
                div()
                    .id(("tab", i))
                    .flex()
                    .items_center()
                    .h(px(30.0))
                    .px(px(10.0))
                    .cursor_pointer()
                    .when(self.config.tab_drag_and_drop, {
                        let cx_drag = &mut *cx;
                        move |el| {
                            el.on_drag(
                                TabDrag {
                                    index: i,
                                    title: drag_title,
                                },
                                |drag, _offset, _window, cx| {
                                    cx.new(|_| TabDragPreview {
                                        title: drag.title.clone(),
                                    })
                                },
                            )
                            .on_drop::<TabDrag>(cx_drag.listener(
                                move |this, drag: &TabDrag, _window, cx| {
                                    this.move_tab(drag.index, i, cx);
                                },
                            ))
                        }
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() >= 2 && double_click_close {
                            this.request_close_tab(i, window, cx);
                        } else {
                            this.activate_tab(i, window, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            this.open_tab_menu(i, event.position, cx);
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(move |this, _: &gpui::MouseUpEvent, window, cx| {
                            this.request_close_tab(i, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(title_text)
                            .children(dirty.then(|| {
                                crate::components::Indicator::dot().color(theme::change_mark())
                            })),
                    ),
            );
            let show_buttons = inactive_buttons || i == active_tab;
            if pin_button_enabled && show_buttons && (!only_pinned_button || pinned) {
                let pin_tip = self.loc.get(if pinned {
                    "tabmenu.unpin"
                } else {
                    "tabmenu.pin"
                });
                container = container.child(
                    crate::components::IconButton::new(("tab-pin", i), "◆")
                        .style(crate::components::ButtonStyle::Transparent)
                        .size(crate::components::ButtonSize::Compact)
                        .tooltip(crate::components::Tooltip::text(pin_tip))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.toggle_tab_pin_at(i, cx)
                        })),
                );
            }
            if close_button_enabled && show_buttons {
                container = container.child(
                    crate::components::IconButton::new(("tab-close", i), "×")
                        .style(crate::components::ButtonStyle::Transparent)
                        .size(crate::components::ButtonSize::Compact)
                        .tooltip(crate::components::Tooltip::text(self.loc.get("tab.close")))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.request_close_tab(i, window, cx)
                        })),
                );
            }
            row = row.child(container);
        }

        row.child(
            div()
                .id("tab-new")
                .flex()
                .items_center()
                .h(px(30.0))
                .px(px(10.0))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::hover_bg())))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_new_tab(&NewTab, window, cx)
                }))
                .child("+"),
        )
        .child(
            div()
                .id("tab-strip-filler")
                .flex_1()
                .h(px(30.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.on_new_tab(&NewTab, window, cx);
                        }
                    }),
                ),
        )
        .child(window_drag_handle())
    }
}
