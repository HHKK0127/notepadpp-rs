//! Markdown preview renderer built on `pulldown-cmark`.
//!
//! Upstream reference: Mark Text (`marktext`) renders CommonMark/GFM documents
//! in a read-only pane beside the source. This module converts the parser's
//! event stream into a GPUI element tree for that split-pane preview.

use std::ops::Range;

use gpui::{
    Div, ElementId, Font, FontFallbacks, FontStyle, FontWeight, Hsla, InteractiveText,
    ParentElement, Pixels, SharedString, StrikethroughStyle, Styled, StyledText, TextRun,
    UnderlineStyle, div, px, rgb,
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::theme;

/// Render a Markdown document into a GPUI element tree.
///
/// `font_family` is the editor's configured font, reused so the preview has the
/// same glyph coverage (including the CJK fallback chain).
pub fn render_markdown(text: &str, font_family: &str) -> Div {
    let blocks = parse_markdown(text);
    let family = crate::fonts::resolve_family(font_family).to_string();
    let fallbacks = crate::editor_view::fallback_fonts();

    let mut root = div().flex().flex_col().p(px(16.0));
    for (index, block) in blocks.into_iter().enumerate() {
        root = root.child(render_block(&block, index, &family, &fallbacks));
    }
    root
}

// ---------------------------------------------------------------------------
// Document model
// ---------------------------------------------------------------------------

/// Inline formatting flags accumulated from the parser's tag stack.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: bool,
}

/// A contiguous run of text sharing one inline style.
#[derive(Clone, Debug)]
struct Run {
    text: String,
    style: InlineStyle,
    /// Destination URL when this run is a clickable link.
    url: Option<String>,
}

impl Run {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: InlineStyle::default(),
            url: None,
        }
    }

    fn styled(text: impl Into<String>, style: InlineStyle) -> Self {
        Self {
            text: text.into(),
            style,
            url: None,
        }
    }
}

/// A block-level element produced from the Markdown event stream.
#[derive(Clone, Debug)]
enum MdBlock {
    Heading {
        level: u8,
        runs: Vec<Run>,
    },
    Paragraph(Vec<Run>),
    CodeBlock {
        lang: Option<String>,
        text: String,
    },
    ListItem {
        depth: usize,
        marker: String,
        runs: Vec<Run>,
    },
    Quote(Vec<Vec<Run>>),
    Table(Vec<TableRow>),
    Rule,
}

/// One table row; `header` rows are rendered bold.
#[derive(Clone, Debug)]
struct TableRow {
    header: bool,
    cells: Vec<Vec<Run>>,
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ListState {
    ordered: bool,
    next: u64,
}

struct TableState {
    rows: Vec<TableRow>,
    current_row: Vec<Vec<Run>>,
    current_cell: Vec<Run>,
    in_cell: bool,
    header: bool,
}

impl TableState {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            current_row: Vec::new(),
            current_cell: Vec::new(),
            in_cell: false,
            header: false,
        }
    }
}

#[derive(Default)]
struct RenderCtx {
    blocks: Vec<MdBlock>,
    inline: Vec<Run>,
    style: InlineStyle,
    heading_level: Option<u8>,
    list_stack: Vec<ListState>,
    item_marker: Option<String>,
    in_code_block: bool,
    code_block_text: String,
    code_block_lang: Option<String>,
    in_blockquote: bool,
    quote_paragraphs: Vec<Vec<Run>>,
    table: Option<TableState>,
    in_image: bool,
    image_alt: String,
    image_url: String,
    /// Destination of the link currently being parsed.
    current_url: Option<String>,
    /// Label of the footnote definition whose first paragraph comes next.
    footnote_label: Option<String>,
}

fn parse_markdown(text: &str) -> Vec<MdBlock> {
    // Enable only the extensions the preview renderer implements.
    // `Options::all()` also enables `ENABLE_OLD_FOOTNOTES`, which overrides
    // GitHub-style footnotes (`[^1]`) — footnote definitions disappeared.
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    options.insert(Options::ENABLE_MATH);
    options.insert(Options::ENABLE_GFM);
    let mut ctx = RenderCtx::default();
    for event in Parser::new_ext(text, options) {
        ctx.push_event(event);
    }
    ctx.flush_inline();
    ctx.flush_code_block();
    ctx.blocks
}

impl RenderCtx {
    fn push_event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start_tag(tag),
            Event::End(tag_end) => self.end_tag(tag_end),
            Event::Text(t) => self.text(&t),
            Event::Code(t) => self.push_inline(
                &t,
                InlineStyle {
                    code: true,
                    ..self.style
                },
            ),
            Event::InlineHtml(t) => self.push_inline(&t, self.style),
            Event::Html(t) => {
                self.flush_inline();
                self.blocks
                    .push(MdBlock::Paragraph(vec![Run::plain(t.to_string())]));
            }
            Event::InlineMath(t) => self.push_inline(
                &format!("${t}$"),
                InlineStyle {
                    code: true,
                    ..self.style
                },
            ),
            Event::DisplayMath(t) => {
                self.flush_inline();
                self.blocks.push(MdBlock::CodeBlock {
                    lang: None,
                    text: t.to_string(),
                });
            }
            Event::SoftBreak => self.push_inline(" ", self.style),
            Event::HardBreak => self.push_inline("\n", self.style),
            Event::Rule => {
                self.flush_inline();
                self.blocks.push(MdBlock::Rule);
            }
            Event::TaskListMarker(checked) => {
                if let Some(marker) = &mut self.item_marker {
                    let box_mark = if checked { "[x] " } else { "[ ] " };
                    *marker = format!("{box_mark}{marker}");
                }
            }
            Event::FootnoteReference(name) => {
                self.push_inline(
                    &format!("[^{name}]"),
                    InlineStyle {
                        link: true,
                        ..self.style
                    },
                );
            }
        }
    }

    fn start_tag(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.flush_inline();
                if let Some(label) = self.footnote_label.take() {
                    self.push_inline(&format!("[^{label}]: "), self.style);
                }
            }
            Tag::Heading { level, .. } => {
                self.flush_inline();
                self.heading_level = Some(heading_level(level));
            }
            Tag::BlockQuote(_) => {
                self.flush_inline();
                self.in_blockquote = true;
            }
            Tag::List(start) => {
                self.flush_inline();
                self.list_stack.push(ListState {
                    ordered: start.is_some(),
                    next: start.unwrap_or(1),
                });
            }
            Tag::Item => {
                self.flush_inline();
                let marker = match self.list_stack.last_mut() {
                    Some(list) if list.ordered => {
                        let n = list.next;
                        list.next += 1;
                        format!("{n}.")
                    }
                    Some(_) => match self.list_stack.len() {
                        1 => "•".to_string(),
                        2 => "◦".to_string(),
                        _ => "▪".to_string(),
                    },
                    None => "•".to_string(),
                };
                self.item_marker = Some(marker);
            }
            Tag::CodeBlock(kind) => {
                self.flush_inline();
                self.in_code_block = true;
                self.code_block_text.clear();
                self.code_block_lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .map(str::to_string)
                        .filter(|s| !s.is_empty()),
                    CodeBlockKind::Indented => None,
                };
            }
            Tag::Table(_) => {
                self.flush_inline();
                self.table = Some(TableState::new());
            }
            Tag::TableHead => {
                if let Some(t) = &mut self.table {
                    t.header = true;
                    t.current_row.clear();
                }
            }
            Tag::TableRow => {
                if let Some(t) = &mut self.table {
                    t.current_row.clear();
                }
            }
            Tag::TableCell => {
                if let Some(t) = &mut self.table {
                    t.current_cell.clear();
                    t.in_cell = true;
                }
            }
            Tag::Emphasis => self.style.italic = true,
            Tag::Strong => self.style.bold = true,
            Tag::Strikethrough => self.style.strike = true,
            Tag::Link { dest_url, .. } => {
                self.style.link = true;
                self.current_url = Some(dest_url.to_string());
            }
            Tag::FootnoteDefinition(label) => {
                self.flush_inline();
                self.footnote_label = Some(label.to_string());
            }
            Tag::Image { dest_url, .. } => {
                self.in_image = true;
                self.image_alt.clear();
                self.image_url = dest_url.to_string();
            }
            _ => {}
        }
    }

    fn end_tag(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.flush_inline(),
            TagEnd::Heading(_) => {
                self.flush_inline();
                self.heading_level = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush_inline();
                self.in_blockquote = false;
                let paragraphs = std::mem::take(&mut self.quote_paragraphs);
                if !paragraphs.is_empty() {
                    self.blocks.push(MdBlock::Quote(paragraphs));
                }
            }
            TagEnd::List(_) => {
                self.list_stack.pop();
            }
            TagEnd::Item => {
                self.flush_inline();
                self.item_marker = None;
            }
            TagEnd::CodeBlock => self.flush_code_block(),
            TagEnd::TableHead => {
                self.flush_table_row();
                if let Some(t) = &mut self.table {
                    t.header = false;
                }
            }
            TagEnd::TableRow => self.flush_table_row(),
            TagEnd::TableCell => {
                self.flush_inline();
                if let Some(t) = &mut self.table {
                    let cell = std::mem::take(&mut t.current_cell);
                    t.current_row.push(cell);
                    t.in_cell = false;
                }
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take()
                    && !t.rows.is_empty()
                {
                    self.blocks.push(MdBlock::Table(t.rows));
                }
            }
            TagEnd::Emphasis => self.style.italic = false,
            TagEnd::Strong => self.style.bold = false,
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Link => {
                self.style.link = false;
                self.current_url = None;
            }
            TagEnd::FootnoteDefinition => {
                self.flush_inline();
                self.footnote_label = None;
            }
            TagEnd::Image => {
                self.in_image = false;
                let alt = self.image_alt.trim().to_string();
                let label = if alt.is_empty() {
                    "[image]".to_string()
                } else {
                    format!("[image: {alt}]")
                };
                self.inline.push(Run::styled(
                    label,
                    InlineStyle {
                        link: true,
                        ..InlineStyle::default()
                    },
                ));
                if !self.image_url.is_empty() {
                    self.inline.push(Run::plain(format!(" {}", self.image_url)));
                }
            }
            _ => {}
        }
    }

    fn flush_table_row(&mut self) {
        if let Some(t) = &mut self.table {
            let cells = std::mem::take(&mut t.current_row);
            if !cells.is_empty() {
                t.rows.push(TableRow {
                    header: t.header,
                    cells,
                });
            }
        }
    }

    fn text(&mut self, s: &str) {
        if self.in_image {
            self.image_alt.push_str(s);
        } else if self.in_code_block {
            self.code_block_text.push_str(s);
        } else {
            self.push_inline(s, self.style);
        }
    }

    fn push_inline(&mut self, text: &str, style: InlineStyle) {
        if text.is_empty() {
            return;
        }
        let url = if style.link {
            self.current_url.clone()
        } else {
            None
        };
        if let Some(last) = self.inline.last_mut()
            && last.style == style
            && last.url == url
        {
            last.text.push_str(text);
            return;
        }
        self.inline.push(Run {
            text: text.to_string(),
            style,
            url,
        });
    }

    fn flush_inline(&mut self) {
        let runs = std::mem::take(&mut self.inline);
        if runs.is_empty() {
            return;
        }
        if let Some(table) = &mut self.table
            && table.in_cell
        {
            table.current_cell = runs;
            return;
        }
        if let Some(level) = self.heading_level {
            self.blocks.push(MdBlock::Heading { level, runs });
            return;
        }
        if self.in_blockquote {
            self.quote_paragraphs.push(runs);
            return;
        }
        if let Some(marker) = self.item_marker.clone() {
            self.blocks.push(MdBlock::ListItem {
                depth: self.list_stack.len().saturating_sub(1),
                marker,
                runs,
            });
            return;
        }
        self.blocks.push(MdBlock::Paragraph(runs));
    }

    fn flush_code_block(&mut self) {
        if !self.in_code_block {
            return;
        }
        self.in_code_block = false;
        let text = std::mem::take(&mut self.code_block_text);
        let lang = self.code_block_lang.take();
        self.blocks.push(MdBlock::CodeBlock { lang, text });
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

fn render_block(block: &MdBlock, index: usize, family: &str, fallbacks: &FontFallbacks) -> Div {
    let fg = color(theme::text());
    let muted = color(theme::text_muted());
    match block {
        MdBlock::Heading { level, runs } => div()
            .mt(px(12.0))
            .mb(px(6.0))
            .text_size(heading_px(*level))
            .child(linkified_text(
                id_for(format!("md-{index}-heading")),
                runs,
                family,
                fallbacks,
                fg,
                true,
            )),
        MdBlock::Paragraph(runs) => div().mb(px(6.0)).text_size(px(14.0)).child(linkified_text(
            id_for(format!("md-{index}-paragraph")),
            runs,
            family,
            fallbacks,
            fg,
            false,
        )),
        MdBlock::CodeBlock { lang, text } => {
            let code = div()
                .px(px(12.0))
                .py(px(8.0))
                .bg(color(theme::panel_bg()))
                .text_size(px(13.0))
                .child(linkified_text(
                    id_for(format!("md-{index}-code")),
                    &[Run::styled(
                        text.trim_end(),
                        InlineStyle {
                            code: true,
                            ..InlineStyle::default()
                        },
                    )],
                    family,
                    fallbacks,
                    fg,
                    false,
                ));
            div()
                .flex()
                .flex_col()
                .my(px(6.0))
                .children(lang.iter().map(|name| {
                    div()
                        .px(px(12.0))
                        .py(px(2.0))
                        .bg(color(theme::gutter_bg()))
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(name.clone())
                }))
                .child(code)
        }
        MdBlock::ListItem {
            depth,
            marker,
            runs,
        } => div()
            .flex()
            .flex_row()
            .mb(px(2.0))
            .pl(px(8.0 + 16.0 * *depth as f32))
            .text_size(px(14.0))
            .child(
                div()
                    .w(px(22.0))
                    .flex_none()
                    .text_color(muted)
                    .child(marker.clone()),
            )
            .child(div().flex_1().min_w_0().child(linkified_text(
                id_for(format!("md-{index}-item")),
                runs,
                family,
                fallbacks,
                fg,
                false,
            ))),
        MdBlock::Quote(paragraphs) => div()
            .flex()
            .flex_row()
            .my(px(6.0))
            .child(
                div()
                    .w(px(3.0))
                    .mr(px(10.0))
                    .flex_none()
                    .bg(color(theme::chrome_border())),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.0))
                    .children(paragraphs.iter().enumerate().map(|(p, runs)| {
                        div().mb(px(2.0)).child(linkified_text(
                            id_for(format!("md-{index}-quote-{p}")),
                            runs,
                            family,
                            fallbacks,
                            muted,
                            false,
                        ))
                    })),
            ),
        MdBlock::Table(rows) => {
            let mut column = div().flex().flex_col().my(px(8.0)).text_size(px(13.0));
            for (r, row) in rows.iter().enumerate() {
                column = column.child(div().flex().flex_row().w_full().children(
                    row.cells.iter().enumerate().map(|(c, cell)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(8.0))
                            .py(px(4.0))
                            .child(linkified_text(
                                id_for(format!("md-{index}-cell-{r}-{c}")),
                                cell,
                                family,
                                fallbacks,
                                fg,
                                row.header,
                            ))
                    }),
                ));
                column = column.child(div().w_full().h(px(1.0)).bg(color(theme::chrome_border())));
            }
            column
        }
        MdBlock::Rule => div()
            .w_full()
            .h(px(1.0))
            .my(px(10.0))
            .bg(color(theme::chrome_border())),
    }
}

fn id_for(name: String) -> ElementId {
    ElementId::from(SharedString::from(name))
}

fn linkified_text(
    id: ElementId,
    runs: &[Run],
    family: &str,
    fallbacks: &FontFallbacks,
    color: Hsla,
    force_bold: bool,
) -> InteractiveText {
    let (styled, links) = build_styled_text(runs, family, fallbacks, color, force_bold);
    if links.is_empty() {
        InteractiveText::new(id, styled)
    } else {
        let ranges: Vec<Range<usize>> = links.iter().map(|(range, _)| range.clone()).collect();
        let urls: Vec<String> = links.into_iter().map(|(_, url)| url).collect();
        InteractiveText::new(id, styled).on_click(ranges, move |index, _window, cx| {
            if let Some(url) = urls.get(index)
                && is_safe_link_url(url)
            {
                cx.open_url(url);
            }
        })
    }
}

/// Whether a Markdown link target may be handed to the OS URL opener.
fn is_safe_link_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("ftp://")
}

fn build_styled_text(
    runs: &[Run],
    family: &str,
    fallbacks: &FontFallbacks,
    color: Hsla,
    force_bold: bool,
) -> (StyledText, Vec<(Range<usize>, String)>) {
    let mut text = String::new();
    let mut text_runs = Vec::new();
    let mut links = Vec::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        let family_name: SharedString = if run.style.code {
            crate::fonts::resolve_family("monospace")
        } else {
            family.to_string().into()
        };
        let weight = if run.style.bold || force_bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        let style = if run.style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        let run_color = if run.style.link {
            color_of(theme::accent())
        } else {
            color
        };
        text_runs.push(TextRun {
            len: run.text.len(),
            font: Font {
                family: family_name,
                features: Default::default(),
                fallbacks: Some(fallbacks.clone()),
                weight,
                style,
            },
            color: run_color,
            background_color: run.style.code.then(|| color_of(theme::panel_bg())),
            underline: run.style.link.then(|| UnderlineStyle {
                thickness: px(1.0),
                color: Some(color_of(theme::accent())),
                wavy: false,
            }),
            strikethrough: run.style.strike.then(|| StrikethroughStyle {
                thickness: px(1.0),
                color: Some(run_color),
            }),
        });
        let start = text.len();
        text.push_str(&run.text);
        if let Some(url) = &run.url
            && !url.is_empty()
        {
            links.push((start..text.len(), url.clone()));
        }
    }
    if text.is_empty() {
        text.push(' ');
        text_runs.push(TextRun {
            len: 1,
            font: Font {
                family: family.to_string().into(),
                features: Default::default(),
                fallbacks: Some(fallbacks.clone()),
                weight: FontWeight::NORMAL,
                style: FontStyle::Normal,
            },
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    (StyledText::new(text).with_runs(text_runs), links)
}

fn heading_px(level: u8) -> Pixels {
    px(match level {
        1 => 24.0,
        2 => 20.0,
        3 => 17.0,
        4 => 15.0,
        _ => 14.0,
    })
}

fn color(c: u32) -> Hsla {
    Hsla::from(rgb(c))
}

fn color_of(c: u32) -> Hsla {
    color(c)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn heading_level_of(block: &MdBlock) -> Option<(u8, String)> {
        match block {
            MdBlock::Heading { level, runs } => {
                Some((*level, runs.iter().map(|r| r.text.as_str()).collect()))
            }
            _ => None,
        }
    }

    #[test]
    fn parses_headings_and_paragraphs() {
        let blocks = parse_markdown("# Title\n\nHello world.\n");
        assert_eq!(blocks.len(), 2);
        assert_eq!(heading_level_of(&blocks[0]), Some((1, "Title".to_string())));
        match &blocks[1] {
            MdBlock::Paragraph(runs) => {
                let text: String = runs.iter().map(|r| r.text.as_str()).collect();
                assert_eq!(text, "Hello world.");
            }
            other => panic!("expected paragraph, got {other:?}"),
        }
    }

    #[test]
    fn marks_bold_italic_and_code_inline() {
        let blocks = parse_markdown("a **b** *c* `d` ~~e~~\n");
        let MdBlock::Paragraph(runs) = &blocks[0] else {
            panic!("expected paragraph");
        };
        let find = |needle: &str| {
            runs.iter()
                .find(|r| r.text.contains(needle))
                .unwrap_or_else(|| panic!("missing run {needle}"))
        };
        assert!(find("b").style.bold);
        assert!(find("c").style.italic);
        assert!(find("d").style.code);
        assert!(find("e").style.strike);
    }

    #[test]
    fn parses_fenced_code_block_with_language() {
        let blocks = parse_markdown("```rust\nfn main() {}\n```\n");
        match &blocks[0] {
            MdBlock::CodeBlock { lang, text } => {
                assert_eq!(lang.as_deref(), Some("rust"));
                assert_eq!(text.trim_end(), "fn main() {}");
            }
            other => panic!("expected code block, got {other:?}"),
        }
    }

    #[test]
    fn numbers_ordered_list_items() {
        let blocks = parse_markdown("1. one\n2. two\n3. three\n");
        let markers: Vec<String> = blocks
            .iter()
            .filter_map(|b| match b {
                MdBlock::ListItem { marker, .. } => Some(marker.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(markers, vec!["1.", "2.", "3."]);
    }

    #[test]
    fn parses_task_list_markers() {
        let blocks = parse_markdown("- [ ] todo\n- [x] done\n");
        let markers: Vec<String> = blocks
            .iter()
            .filter_map(|b| match b {
                MdBlock::ListItem { marker, .. } => Some(marker.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(markers, vec!["[ ] •", "[x] •"]);
    }

    #[test]
    fn groups_block_quote_paragraphs() {
        let blocks = parse_markdown("> first\n>\n> second\n");
        match &blocks[0] {
            MdBlock::Quote(paragraphs) => assert_eq!(paragraphs.len(), 2),
            other => panic!("expected quote, got {other:?}"),
        }
    }

    #[test]
    fn parses_links_and_images() {
        let blocks = parse_markdown("[site](https://example.com)\n\n![logo](img.png)\n");
        match &blocks[0] {
            MdBlock::Paragraph(runs) => {
                assert!(runs.iter().any(|r| r.text == "site" && r.style.link));
            }
            other => panic!("expected paragraph, got {other:?}"),
        }
        match &blocks[1] {
            MdBlock::Paragraph(runs) => {
                assert!(runs[0].text.contains("logo"));
                assert!(runs.iter().any(|r| r.text.contains("img.png")));
            }
            other => panic!("expected image paragraph, got {other:?}"),
        }
    }

    #[test]
    fn images_stay_inside_lists_tables_and_headings() {
        let blocks = parse_markdown("- ![logo](img.png)\n");
        match &blocks[0] {
            MdBlock::ListItem { runs, .. } => {
                assert!(runs.iter().any(|r| r.text.contains("logo")));
            }
            other => panic!("expected list item, got {other:?}"),
        }
        let blocks = parse_markdown("| ![a](b.png) |\n|---|\n| x |\n");
        match &blocks[0] {
            MdBlock::Table(rows) => {
                assert!(rows[0].cells[0].iter().any(|r| r.text.contains('a')));
            }
            other => panic!("expected table, got {other:?}"),
        }
        let blocks = parse_markdown("# ![h](i.png)\n");
        match &blocks[0] {
            MdBlock::Heading { runs, .. } => {
                assert!(runs.iter().any(|r| r.text.contains('h')));
            }
            other => panic!("expected heading, got {other:?}"),
        }
    }

    #[test]
    fn renders_github_footnotes() {
        let blocks = parse_markdown("Text[^1].\n\n[^1]: note here\n\nAfter.");
        assert!(matches!(
            &blocks[0],
            MdBlock::Paragraph(runs) if runs.iter().any(|r| r.text.contains("[^1]"))
        ));
        let has_note = blocks.iter().any(|b| match b {
            MdBlock::Paragraph(runs) => {
                let text: String = runs.iter().map(|r| r.text.as_str()).collect();
                text.contains("[^1]:") && text.contains("note here")
            }
            _ => false,
        });
        assert!(has_note, "{blocks:?}");
    }

    #[test]
    fn link_runs_keep_their_url_and_only_safe_urls_open() {
        let blocks = parse_markdown("[site](https://example.com)\n");
        match &blocks[0] {
            MdBlock::Paragraph(runs) => {
                let link = runs.iter().find(|r| r.style.link).unwrap();
                assert_eq!(link.text, "site");
                assert_eq!(link.url.as_deref(), Some("https://example.com"));
            }
            other => panic!("expected paragraph, got {other:?}"),
        }
        assert!(is_safe_link_url("https://example.com"));
        assert!(is_safe_link_url("mailto:a@b.example"));
        assert!(!is_safe_link_url("javascript:alert(1)"));
        assert!(!is_safe_link_url("file:///etc/passwd"));
    }

    #[test]
    fn parses_tables() {
        let blocks = parse_markdown("| A | B |\n|---|---|\n| 1 | 2 |\n");
        match &blocks[0] {
            MdBlock::Table(rows) => {
                assert_eq!(rows.len(), 2);
                assert!(rows[0].header);
                assert_eq!(rows[0].cells.len(), 2);
                assert!(!rows[1].header);
                let cell_text =
                    |cell: &[Run]| -> String { cell.iter().map(|r| r.text.as_str()).collect() };
                assert_eq!(cell_text(&rows[0].cells[0]), "A");
                assert_eq!(cell_text(&rows[1].cells[1]), "2");
            }
            other => panic!("expected table, got {other:?}"),
        }
    }

    #[test]
    fn parses_thematic_break() {
        let blocks = parse_markdown("a\n\n---\n\nb\n");
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Rule)));
    }
}
