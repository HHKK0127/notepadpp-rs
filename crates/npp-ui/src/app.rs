//! Root application view: menu bar, tab bar, editor and status bar.

use std::path::PathBuf;

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, FocusHandle, Focusable, KeyBinding, QuitMode,
    Render, Subscription, TaskExt, Window, WindowBounds, WindowOptions, actions, div, prelude::*,
    px, rgb, size,
};
use gpui_platform::application;
use npp_editor::EditorState;

use crate::editor_view::{self, EditorView};
use crate::theme;

actions!(
    notepad,
    [
        NewTab, OpenFile, SaveFile, SaveFileAs, CloseTab, QuitApp, NextTab, PrevTab,
    ]
);

pub struct Tab {
    pub view: gpui::Entity<EditorView>,
    pub untitled_id: usize,
}

pub struct NotepadApp {
    tabs: Vec<Tab>,
    active: usize,
    next_untitled: usize,
    subscriptions: Vec<Subscription>,
    focus_handle: FocusHandle,
    status_message: Option<String>,
}

impl NotepadApp {
    pub fn new(cx: &mut Context<Self>, files: Vec<PathBuf>) -> Self {
        let mut app = Self {
            tabs: Vec::new(),
            active: 0,
            next_untitled: 1,
            subscriptions: Vec::new(),
            focus_handle: cx.focus_handle(),
            status_message: None,
        };
        if files.is_empty() {
            app.new_tab(cx);
        } else {
            for path in files {
                app.open_path(path, cx);
            }
            if app.tabs.is_empty() {
                app.new_tab(cx);
            }
        }
        app
    }

    fn push_tab(
        &mut self,
        view: gpui::Entity<EditorView>,
        untitled_id: usize,
        cx: &mut Context<Self>,
    ) {
        let subscription = cx.observe(&view, |_this, _view, cx| cx.notify());
        self.subscriptions.push(subscription);
        self.tabs.push(Tab { view, untitled_id });
        self.active = self.tabs.len() - 1;
    }

    fn new_tab(&mut self, cx: &mut Context<Self>) {
        let view = cx.new(|cx| EditorView::new(EditorState::new(), cx));
        let untitled_id = self.next_untitled;
        self.next_untitled += 1;
        self.push_tab(view, untitled_id, cx);
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match EditorState::load(&path) {
            Ok(state) => {
                let view = cx.new(|cx| EditorView::new(state, cx));
                self.push_tab(view, 0, cx);
                self.status_message = Some(format!("Opened {}", path.display()));
            }
            Err(err) => {
                self.status_message = Some(format!("Failed to open {}: {err}", path.display()));
            }
        }
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.tabs.len() {
            self.active = index;
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.new_tab(cx);
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if index < self.active {
            self.active -= 1;
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get(self.active) {
            let handle = tab.view.focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    fn save_active(&mut self, force_dialog: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let view = tab.view.clone();
        let (existing_path, default_name) = {
            let v = view.read(cx);
            (
                v.state.path().map(|p| p.to_path_buf()),
                v.state
                    .file_name()
                    .unwrap_or_else(|| "untitled.txt".to_string()),
            )
        };
        let target = if force_dialog || existing_path.is_none() {
            rfd::FileDialog::new()
                .set_file_name(&default_name)
                .save_file()
        } else {
            existing_path
        };
        let Some(target) = target else {
            return;
        };
        let mut result: std::io::Result<()> = Ok(());
        let _ = view.update(cx, |view, _cx| {
            result = view.state.save_as(&target);
        });
        match result {
            Ok(()) => {
                self.status_message = Some(format!("Saved {}", target.display()));
            }
            Err(err) => {
                self.status_message = Some(format!("Save failed: {err}"));
            }
        }
        cx.notify();
    }

    // ---- action handlers -------------------------------------------------

    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.new_tab(cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    fn on_open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = rfd::FileDialog::new().pick_file() {
            self.open_path(path, cx);
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    fn on_save_file(&mut self, _: &SaveFile, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_active(false, cx);
    }

    fn on_save_file_as(&mut self, _: &SaveFileAs, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_active(true, cx);
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active;
        self.close_tab(active, window, cx);
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            self.active = (self.active + 1) % self.tabs.len();
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    // ---- rendering -------------------------------------------------------

    fn render_menu_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let menus = [
            "File", "Edit", "Search", "View", "Encoding", "Language", "Settings", "Tools", "Macro",
            "Run", "Plugins", "Window", "?",
        ];
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.0))
            .px(px(8.0))
            .bg(rgb(theme::CHROME_BG))
            .border_b_1()
            .border_color(rgb(theme::CHROME_BORDER))
            .text_sm()
            .text_color(rgb(theme::TEXT))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .children(menus.iter().map(|label| div().child(*label))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(toolbar_button(
                        "New",
                        "tb-new",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.on_new_tab(&NewTab, window, cx)
                        }),
                    ))
                    .child(toolbar_button(
                        "Open",
                        "tb-open",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.on_open_file(&OpenFile, window, cx)
                        }),
                    ))
                    .child(toolbar_button(
                        "Save",
                        "tb-save",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.on_save_file(&SaveFile, window, cx)
                        }),
                    ))
                    .child(toolbar_button(
                        "Save As",
                        "tb-save-as",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.on_save_file_as(&SaveFileAs, window, cx)
                        }),
                    )),
            )
    }

    fn render_tab_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = div()
            .flex()
            .items_center()
            .h(px(30.0))
            .bg(rgb(theme::CHROME_BG))
            .border_b_1()
            .border_color(rgb(theme::CHROME_BORDER))
            .overflow_hidden()
            .text_sm()
            .text_color(rgb(theme::TEXT));

        for i in 0..self.tabs.len() {
            let (title, dirty) = {
                let tab = &self.tabs[i];
                let v = tab.view.read(cx);
                let name = v
                    .state
                    .file_name()
                    .unwrap_or_else(|| format!("new {}", tab.untitled_id));
                (name, v.state.is_dirty())
            };
            let is_active = i == self.active;
            let bg = if is_active {
                theme::TAB_ACTIVE_BG
            } else {
                theme::TAB_INACTIVE_BG
            };
            let title_text = if dirty { format!("{title} ●") } else { title };
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .h_full()
                    .bg(rgb(bg))
                    .border_r_1()
                    .border_color(rgb(theme::CHROME_BORDER))
                    .child(
                        div()
                            .id(("tab", i))
                            .flex()
                            .items_center()
                            .h_full()
                            .px(px(10.0))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.activate_tab(i, window, cx)
                            }))
                            .child(title_text),
                    )
                    .child(
                        div()
                            .id(("tab-close", i))
                            .flex()
                            .items_center()
                            .h_full()
                            .px(px(6.0))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(0xE0E0E0)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.close_tab(i, window, cx)
                            }))
                            .child("×"),
                    ),
            );
        }

        row.child(
            div()
                .id("tab-new")
                .flex()
                .items_center()
                .h_full()
                .px(px(10.0))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0xE0E0E0)))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_new_tab(&NewTab, window, cx)
                }))
                .child("+"),
        )
    }

    fn render_status_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let text = if let Some(tab) = self.tabs.get(self.active) {
            let v = tab.view.read(cx);
            let state = &v.state;
            let (line, col) = state.line_col();
            let (sel_start, sel_end) = state.selection();
            format!(
                "Ln {}, Col {}   |   Sel {}   |   {} chars   |   {}   |   {}   |   {}",
                line + 1,
                col + 1,
                sel_end - sel_start,
                state.char_len(),
                state.eol().label(),
                state.encoding().label(),
                state.language().name
            )
        } else {
            String::new()
        };
        let message = self.status_message.clone().unwrap_or_default();
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(24.0))
            .px(px(8.0))
            .bg(rgb(theme::STATUS_BG))
            .border_t_1()
            .border_color(rgb(theme::CHROME_BORDER))
            .text_xs()
            .text_color(rgb(theme::TEXT))
            .child(div().child(text))
            .child(div().text_color(rgb(theme::TEXT_MUTED)).child(message))
    }
}

impl Focusable for NotepadApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for NotepadApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(tab) = self.tabs.get(self.active) {
            let v = tab.view.read(cx);
            let name = v
                .state
                .file_name()
                .unwrap_or_else(|| format!("new {}", tab.untitled_id));
            let title = format!(
                "{}{} - notepadpp-rs",
                name,
                if v.state.is_dirty() { "*" } else { "" }
            );
            window.set_window_title(&title);
        }

        let active_view = self.tabs.get(self.active).map(|tab| tab.view.clone());

        div()
            .key_context("NotepadApp")
            .track_focus(&self.focus_handle(cx))
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_save_file))
            .on_action(cx.listener(Self::on_save_file_as))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::CHROME_BG))
            .text_color(rgb(theme::TEXT))
            .child(self.render_menu_bar(cx))
            .child(self.render_tab_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(active_view),
            )
            .child(self.render_status_bar(cx))
    }
}

fn toolbar_button(
    label: &'static str,
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(2.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::CHROME_BORDER))
        .bg(rgb(0xFFFFFF))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(0xE0ECFF)))
        .on_click(on_click)
        .child(label)
}

fn register_key_bindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewTab, None),
        KeyBinding::new("ctrl-o", OpenFile, None),
        KeyBinding::new("ctrl-s", SaveFile, None),
        KeyBinding::new("ctrl-shift-s", SaveFileAs, None),
        KeyBinding::new("ctrl-w", CloseTab, None),
        KeyBinding::new("ctrl-q", QuitApp, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        // Editor
        KeyBinding::new("backspace", editor_view::Backspace, Some("Editor")),
        KeyBinding::new("delete", editor_view::Delete, Some("Editor")),
        KeyBinding::new("enter", editor_view::Enter, Some("Editor")),
        KeyBinding::new("tab", editor_view::Tab, Some("Editor")),
        KeyBinding::new("left", editor_view::Left, Some("Editor")),
        KeyBinding::new("right", editor_view::Right, Some("Editor")),
        KeyBinding::new("up", editor_view::Up, Some("Editor")),
        KeyBinding::new("down", editor_view::Down, Some("Editor")),
        KeyBinding::new("shift-left", editor_view::SelectLeft, Some("Editor")),
        KeyBinding::new("shift-right", editor_view::SelectRight, Some("Editor")),
        KeyBinding::new("shift-up", editor_view::SelectUp, Some("Editor")),
        KeyBinding::new("shift-down", editor_view::SelectDown, Some("Editor")),
        KeyBinding::new("home", editor_view::Home, Some("Editor")),
        KeyBinding::new("end", editor_view::End, Some("Editor")),
        KeyBinding::new("shift-home", editor_view::SelectHome, Some("Editor")),
        KeyBinding::new("shift-end", editor_view::SelectEnd, Some("Editor")),
        KeyBinding::new("ctrl-home", editor_view::DocStart, Some("Editor")),
        KeyBinding::new("ctrl-end", editor_view::DocEnd, Some("Editor")),
        KeyBinding::new(
            "ctrl-shift-home",
            editor_view::SelectDocStart,
            Some("Editor"),
        ),
        KeyBinding::new("ctrl-shift-end", editor_view::SelectDocEnd, Some("Editor")),
        KeyBinding::new("ctrl-left", editor_view::WordLeft, Some("Editor")),
        KeyBinding::new("ctrl-right", editor_view::WordRight, Some("Editor")),
        KeyBinding::new(
            "ctrl-shift-left",
            editor_view::SelectWordLeft,
            Some("Editor"),
        ),
        KeyBinding::new(
            "ctrl-shift-right",
            editor_view::SelectWordRight,
            Some("Editor"),
        ),
        KeyBinding::new("pageup", editor_view::PageUp, Some("Editor")),
        KeyBinding::new("pagedown", editor_view::PageDown, Some("Editor")),
        KeyBinding::new("shift-pageup", editor_view::SelectPageUp, Some("Editor")),
        KeyBinding::new(
            "shift-pagedown",
            editor_view::SelectPageDown,
            Some("Editor"),
        ),
        KeyBinding::new("ctrl-a", editor_view::SelectAll, Some("Editor")),
        KeyBinding::new("ctrl-z", editor_view::Undo, Some("Editor")),
        KeyBinding::new("ctrl-y", editor_view::Redo, Some("Editor")),
        KeyBinding::new("ctrl-shift-z", editor_view::Redo, Some("Editor")),
        KeyBinding::new("ctrl-c", editor_view::Copy, Some("Editor")),
        KeyBinding::new("ctrl-x", editor_view::Cut, Some("Editor")),
        KeyBinding::new("ctrl-v", editor_view::Paste, Some("Editor")),
    ]);
}

pub fn run(files: Vec<PathBuf>) {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            register_key_bindings(cx);
            cx.on_action(|_: &QuitApp, cx: &mut App| cx.quit());

            let bounds = Bounds::centered(None, size(px(1100.0), px(720.0)), cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |_window, cx| cx.new(move |cx| NotepadApp::new(cx, files)),
            );

            cx.spawn(async move |cx| {
                let window = opening.await?;
                cx.update(|cx| {
                    let _ = window.update(cx, |app, window, cx| {
                        app.focus_active(window, cx);
                    });
                    cx.activate(true);
                });
                Ok::<(), anyhow::Error>(())
            })
            .detach_and_log_err(cx);
        });
}
