//! Markdown preview renderer using `pulldown-cmark`.
//!
//! Converts a Markdown string into a GPUI element tree for a split-pane preview.

use gpui::{Div, Hsla, ParentElement, Pixels, Styled, div, px, rgb};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// Render a Markdown document into a GPUI element tree.
pub fn render_markdown(text: &str) -> Div {
    let mut options = Options::all();
    options.remove(pulldown_cmark::Options::ENABLE_TABLES);
    let parser = Parser::new_ext(text, options);

    let mut ctx = RenderCtx::new();

    for event in parser {
        ctx.push_event(event);
    }
    ctx.flush_code_block();
    ctx.flush_paragraph();

    let mut root = div().flex().flex_col().p(px(16.0));

    for el in ctx.elements {
        root = root.child(el.render());
    }
    root
}

// ---------------------------------------------------------------------------
// Internal element types
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum MdBlock {
    Heading { level: u8, content: String },
    Paragraph(String),
    CodeBlock { text: String },
    CodeInline(String),
    BulletItem { depth: usize, content: String },
    ThematicBreak,
    BlockQuote(String),
    Html(String),
}

impl MdBlock {
    fn render(&self) -> Div {
        let fg = hsl(0x1A1A1A);
        let bg = hsl(0xF0F0F0);
        match self {
            MdBlock::Heading { level, content } => {
                let sz = heading_px(*level);
                div()
                    .mt(px(8.0))
                    .mb(px(4.0))
                    .text_size(sz)
                    .text_color(fg)
                    .child(content.clone())
            }
            MdBlock::Paragraph(s) => div()
                .mb(px(4.0))
                .text_size(px(14.0))
                .text_color(fg)
                .child(s.clone()),
            MdBlock::CodeBlock { text } => div()
                .px(px(12.0))
                .py(px(8.0))
                .my(px(4.0))
                .font_family("monospace")
                .text_size(px(13.0))
                .text_color(fg)
                .bg(bg)
                .child(text.clone()),
            MdBlock::CodeInline(text) => div()
                .px(px(2.0))
                .font_family("monospace")
                .text_size(px(13.0))
                .bg(bg)
                .child(text.clone()),
            MdBlock::BulletItem { depth, content } => {
                let indent = px(16.0 + 12.0 * *depth as f32);
                div()
                    .flex()
                    .flex_row()
                    .child(div().w(indent).child("•"))
                    .child(div().flex_1().text_color(fg).child(content.clone()))
            }
            MdBlock::BlockQuote(s) => div()
                .flex()
                .flex_row()
                .child(div().w(px(4.0)).mr(px(8.0)).bg(hsl(0xCCCCCC)))
                .child(div().flex_1().text_color(hsl(0x555555)).child(s.clone())),
            MdBlock::ThematicBreak => div().w_full().h(px(1.0)).my(px(8.0)).bg(hsl(0xCCCCCC)),
            MdBlock::Html(text) => div()
                .px(px(8.0))
                .py(px(4.0))
                .font_family("monospace")
                .text_size(px(12.0))
                .text_color(hsl(0x888888))
                .child(text.clone()),
        }
    }
}

fn heading_px(level: u8) -> Pixels {
    px(match level {
        1 => 22.0,
        2 => 18.0,
        3 => 16.0,
        4 => 15.0,
        _ => 14.0,
    })
}

fn hsl(c: u32) -> Hsla {
    Hsla::from(rgb(c))
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

struct RenderCtx {
    elements: Vec<MdBlock>,
    list_depth: usize,
    in_code_block: bool,
    code_block_text: String,
    paragraph_buf: String,
    in_blockquote: bool,
}

impl RenderCtx {
    fn new() -> Self {
        Self {
            elements: Vec::new(),
            list_depth: 0,
            in_code_block: false,
            code_block_text: String::new(),
            paragraph_buf: String::new(),
            in_blockquote: false,
        }
    }

    fn push_event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start_tag(tag),
            Event::End(tag_end) => self.end_tag(tag_end),
            Event::Text(t) => self.text(&t),
            Event::Code(t) => {
                self.flush_paragraph();
                self.elements.push(MdBlock::CodeInline(t.to_string()));
            }
            Event::Html(t) => {
                self.flush_paragraph();
                self.elements.push(MdBlock::Html(t.to_string()));
            }
            Event::Rule => {
                self.flush_paragraph();
                self.elements.push(MdBlock::ThematicBreak);
            }
            _ => {}
        }
    }

    fn start_tag(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush_paragraph();
                let lvl = match level {
                    pulldown_cmark::HeadingLevel::H1 => 1,
                    pulldown_cmark::HeadingLevel::H2 => 2,
                    pulldown_cmark::HeadingLevel::H3 => 3,
                    pulldown_cmark::HeadingLevel::H4 => 4,
                    pulldown_cmark::HeadingLevel::H5 => 5,
                    pulldown_cmark::HeadingLevel::H6 => 6,
                };
                self.paragraph_buf = format!("H{} ", lvl);
            }
            Tag::Paragraph => {
                self.flush_paragraph();
            }
            Tag::List(_) => {
                self.flush_paragraph();
                self.list_depth += 1;
            }
            Tag::Item => {}
            Tag::CodeBlock(_kind) => {
                self.flush_paragraph();
                self.in_code_block = true;
                self.code_block_text.clear();
            }
            Tag::BlockQuote(_) => {
                self.flush_paragraph();
                self.in_blockquote = true;
            }
            _ => {}
        }
    }

    fn end_tag(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(_) => {
                let content = self.paragraph_buf.clone();
                self.paragraph_buf.clear();
                let level = if content.starts_with("H") {
                    content
                        .chars()
                        .nth(1)
                        .and_then(|c| c.to_digit(10))
                        .unwrap_or(1) as u8
                } else {
                    1
                };
                let text = content
                    .strip_prefix(&format!("H{} ", level))
                    .unwrap_or(&content)
                    .to_string();
                self.elements.push(MdBlock::Heading {
                    level,
                    content: text,
                });
            }
            TagEnd::Paragraph => {
                self.flush_paragraph();
            }
            TagEnd::List(_) => {
                if self.list_depth > 0 {
                    self.list_depth -= 1;
                }
            }
            TagEnd::CodeBlock => {
                self.flush_code_block();
            }
            TagEnd::BlockQuote(_) => {
                if self.in_blockquote {
                    let content = self.paragraph_buf.clone();
                    self.paragraph_buf.clear();
                    if !content.is_empty() {
                        self.elements.push(MdBlock::BlockQuote(content));
                    }
                    self.in_blockquote = false;
                }
            }
            TagEnd::Item if self.list_depth > 0 => {
                let content = self.paragraph_buf.clone();
                self.paragraph_buf.clear();
                if !content.is_empty() {
                    self.elements.push(MdBlock::BulletItem {
                        depth: self.list_depth,
                        content,
                    });
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, s: &str) {
        if self.in_code_block {
            self.code_block_text.push_str(s);
        } else {
            self.paragraph_buf.push_str(s);
        }
    }

    fn flush_paragraph(&mut self) {
        if !self.paragraph_buf.is_empty() {
            let s = self.paragraph_buf.trim().to_string();
            self.paragraph_buf.clear();
            if !s.is_empty() {
                if self.in_blockquote {
                    self.elements.push(MdBlock::BlockQuote(s));
                } else if self.list_depth > 0 {
                    self.elements.push(MdBlock::BulletItem {
                        depth: self.list_depth,
                        content: s,
                    });
                } else {
                    self.elements.push(MdBlock::Paragraph(s));
                }
            }
        }
    }

    fn flush_code_block(&mut self) {
        if !self.in_code_block {
            return;
        }
        self.in_code_block = false;
        let text = self.code_block_text.clone();
        self.code_block_text.clear();
        self.elements.push(MdBlock::CodeBlock { text });
    }
}
