//! Document map and outline panel rendering.

use super::*;

impl NotepadApp {
    pub(super) fn on_toggle_document_map(
        &mut self,
        _: &ToggleDocumentMap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_map_open = !self.document_map_open;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Bucket widths (0..1) for the document map, plus `(line_count, buckets)`.
    /// Representative `(line, text)` rows for the document map (mini text).
    pub(super) fn document_buckets(&mut self, cx: &mut Context<Self>) -> Vec<(usize, String)> {
        const BUCKETS: usize = 160;
        const CHARS: usize = 52;
        let Some(tab) = self.tabs.get(self.active_index()) else {
            return Vec::new();
        };
        let doc_id = tab.doc_id.clone();
        let view = tab.view.clone();
        let (version, line_count) = {
            let v = view.read(cx);
            (v.state.version(), v.state.line_count().max(1))
        };
        if let Some((id, v, lc, items)) = &self.map_cache
            && *id == doc_id
            && *v == version
            && *lc == line_count
        {
            return items.clone();
        }
        let buckets = BUCKETS.min(line_count).max(1);
        let mut rep = vec![(0usize, 0usize); buckets];
        {
            let v = view.read(cx);
            for line in 0..line_count {
                let len = v
                    .state
                    .line_char_range(line)
                    .map(|(s, e)| e.saturating_sub(s))
                    .unwrap_or(0);
                let b = (line * buckets) / line_count;
                if b < buckets && len > rep[b].1 {
                    rep[b] = (line, len);
                }
            }
        }
        let items: Vec<(usize, String)> = {
            let v = view.read(cx);
            rep.iter()
                .map(|&(line, _)| {
                    let text: String = v
                        .state
                        .line(line)
                        .unwrap_or_default()
                        .chars()
                        .take(CHARS)
                        .collect();
                    (line, text)
                })
                .collect()
        };
        self.map_cache = Some((doc_id, version, line_count, items.clone()));
        items
    }

    pub(super) fn render_document_map(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        const MAP_W: f32 = 110.0;
        const ROW_H: f32 = 4.0;
        let items = self.document_buckets(cx);
        let (scroll_row, viewport_rows, total_rows) = self
            .tabs
            .get(self.active_index())
            .map(|tab| {
                let v = tab.view.read(cx);
                (v.scroll_row(), v.viewport_rows(), v.total_row_count())
            })
            .unwrap_or((0, 1, 1));
        let map_h = items.len() as f32 * ROW_H;
        let rows: Vec<gpui::AnyElement> = items
            .iter()
            .enumerate()
            .map(|(i, (line, text))| {
                let line = *line;
                let text = text.clone();
                div()
                    .id(("map-row", i))
                    .w_full()
                    .h(px(ROW_H))
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                        if let Some(view) =
                            this.tabs.get(this.active_index()).map(|t| t.view.clone())
                        {
                            view.update(cx, |v, cx| v.scroll_to_line(line, cx));
                        }
                        cx.notify();
                    }))
                    .text_size(px(ROW_H))
                    .text_color(rgb(theme::text_muted()))
                    .child(text)
                    .into_any_element()
            })
            .collect();
        let (ind_top, ind_h) = if total_rows > 0 {
            let top = (scroll_row as f32 / total_rows as f32) * map_h;
            let h = ((viewport_rows as f32 / total_rows as f32) * map_h).max(6.0);
            (top, h)
        } else {
            (0.0, 6.0)
        };
        div()
            .relative()
            .w(px(MAP_W))
            .h_full()
            .overflow_hidden()
            .bg(rgb(theme::panel_bg()))
            .border_l_1()
            .border_color(rgb(theme::chrome_border()))
            .flex()
            .flex_col()
            .children(rows)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .top(px(ind_top))
                    .h(px(ind_h))
                    .bg(rgba(theme::selection())),
            )
    }

    pub(super) fn render_outline_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let count = self.current_outline(cx).len();
        div()
            .w(px(260.0))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::panel_bg()))
            .border_l_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_color(rgb(theme::text_muted()))
                    .child(loc_format(
                        self.loc.get("panel.function_list_count"),
                        &[&count.to_string()],
                    )),
            )
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    // Virtualized: only the visible rows of a large outline
                    // are rendered.
                    uniform_list(
                        "outline-rows",
                        count,
                        cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                            let entries = this.current_outline(cx);
                            let mut items = Vec::with_capacity(range.end - range.start);
                            for i in range {
                                let Some(entry) = entries.get(i) else {
                                    continue;
                                };
                                let line = entry.line;
                                let marker = match entry.kind {
                                    npp_core::OutlineKind::Function => "ƒ",
                                    npp_core::OutlineKind::Class => "C",
                                    npp_core::OutlineKind::Heading => "#",
                                };
                                items.push(
                                    crate::components::ListItem::new(("outline-item", i))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                this.goto_line(line, window, cx);
                                            },
                                        ))
                                        .child(
                                            crate::components::Label::new(format!(
                                                "{marker} {}",
                                                entry.name
                                            ))
                                            .truncate(),
                                        )
                                        .into_any_element(),
                                );
                            }
                            items
                        }),
                    )
                    .size_full(),
                ),
            )
    }
}
