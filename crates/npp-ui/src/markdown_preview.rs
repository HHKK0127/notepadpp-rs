//! Markdown preview renderer built on `pulldown-cmark`.
//!
//! Upstream reference: Mark Text (`marktext`) renders CommonMark/GFM documents
//! in a read-only pane beside the source. This module converts the parser's
//! event stream into a GPUI element tree for that split-pane preview.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_PAD_INDIFFERENT;
use gpui::{
    AnyElement, App, Div, ElementId, Font, FontFallbacks, FontStyle, FontWeight, Hsla, Image,
    ImageFormat, InteractiveElement, InteractiveText, IntoElement, ParentElement, Pixels,
    ScrollHandle, SharedString, StatefulInteractiveElement, StrikethroughStyle, Styled,
    StyledImage, StyledText, TextRun, UnderlineStyle, Window, WindowTextSystem, div, img, point,
    px, relative, rgb,
};
use npp_core::{
    Embedded, Language, LanguageTable, LexState, Lexer, StyleTable, TokenKind, UserStyles,
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::syntax::SyntaxStyles;
use crate::theme;

/// Callback invoked when a clickable preview image is activated.
pub type PreviewImageClickHandler = Arc<dyn Fn(ZoomedImage, &mut Window, &mut App) + 'static>;

/// Callback invoked when a document-internal anchor link is clicked.
///
/// The argument is the zero-based top-level block index of the target heading.
pub type PreviewAnchorClickHandler = Arc<dyn Fn(usize, &mut Window, &mut App) + 'static>;

/// Render a Markdown document into a GPUI element tree.
///
/// `font_family` is the editor's configured font, reused so the preview has the
/// same glyph coverage (including the CJK fallback chain). Relative images
/// resolve against `base_dir` (the current document's directory), and code
/// fences use the editor style table plus any user style overrides.
/// `on_image_click` receives clicks on local and `data:` URI images that are not
/// wrapped in a safe link, so the caller can toggle the enlarged image overlay.
/// `on_anchor_click` receives clicks on same-document `#heading` links with the
/// target heading's block index; external URLs still use the OS opener.
///
/// Each top-level block is added directly to the returned root element so a
/// `ScrollHandle` tracked on it can scroll to the heading block by index.
pub fn render_markdown(
    text: &str,
    font_family: &str,
    base_dir: Option<&Path>,
    user_styles: Option<&UserStyles>,
    loc: &npp_core::Localization,
    on_image_click: Option<PreviewImageClickHandler>,
    on_anchor_click: Option<PreviewAnchorClickHandler>,
) -> Div {
    render_markdown_with_metrics(
        text,
        font_family,
        base_dir,
        user_styles,
        loc,
        on_image_click,
        on_anchor_click,
        None,
    )
}

/// Render a Markdown document using GPUI's text system for inline baseline
/// measurements.
///
/// Shaping the rendered text runs gives the same line ascent/descent that
/// GPUI paints with, so mixed text/math/image rows share an exact baseline
/// instead of the approximate font ratios used when no text system is
/// attached.
#[allow(clippy::too_many_arguments)]
pub fn render_markdown_with_text_system(
    text: &str,
    font_family: &str,
    base_dir: Option<&Path>,
    user_styles: Option<&UserStyles>,
    loc: &npp_core::Localization,
    on_image_click: Option<PreviewImageClickHandler>,
    on_anchor_click: Option<PreviewAnchorClickHandler>,
    text_system: &WindowTextSystem,
) -> Div {
    render_markdown_with_metrics(
        text,
        font_family,
        base_dir,
        user_styles,
        loc,
        on_image_click,
        on_anchor_click,
        Some(text_system),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_markdown_with_metrics(
    text: &str,
    font_family: &str,
    base_dir: Option<&Path>,
    user_styles: Option<&UserStyles>,
    loc: &npp_core::Localization,
    on_image_click: Option<PreviewImageClickHandler>,
    on_anchor_click: Option<PreviewAnchorClickHandler>,
    text_system: Option<&WindowTextSystem>,
) -> Div {
    let blocks = parse_markdown(text);
    let anchors = Arc::new(build_anchor_map(&blocks));
    let family = crate::fonts::resolve_family(font_family).to_string();
    let fallbacks = crate::editor_view::fallback_fonts();
    let env = RenderEnv {
        family: &family,
        fallbacks: &fallbacks,
        base_dir,
        user_styles,
        loc,
        anchors,
        on_image_click,
        on_anchor_click,
        text_system,
    };

    let mut root = div().flex().flex_col().p(px(16.0));
    // Keep one direct child per top-level block: `MarkdownScrollState` maps a
    // heading's block index to this same child index in GPUI's ScrollHandle.
    for (index, block) in blocks.into_iter().enumerate() {
        root = root.child(render_block(&block, index, &env));
    }
    root
}

struct RenderEnv<'a> {
    family: &'a str,
    fallbacks: &'a FontFallbacks,
    base_dir: Option<&'a Path>,
    user_styles: Option<&'a UserStyles>,
    loc: &'a npp_core::Localization,
    anchors: Arc<HashMap<String, usize>>,
    on_image_click: Option<PreviewImageClickHandler>,
    on_anchor_click: Option<PreviewAnchorClickHandler>,
    /// GPUI text system used to measure text baselines; `None` falls back to
    /// the approximate ascent/descent ratios (headless/unit tests).
    text_system: Option<&'a WindowTextSystem>,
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

/// A parsed Markdown image reference.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ImageRef {
    src: String,
    alt: String,
}

/// A decoded `data:` URI preview image kept in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DataUriImage {
    /// Trimmed original data URI, used for toggle identity and fallbacks.
    source: String,
    /// Format and bytes handed to GPUI's in-memory image asset pipeline.
    image: Arc<Image>,
}

/// Where a rendered preview image comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PreviewImageSource {
    /// Canonical path verified to live under the document directory.
    File(PathBuf),
    /// In-memory image decoded from a `data:` URI.
    Data(Arc<DataUriImage>),
}

/// A preview image currently opened in the enlarged overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoomedImage {
    source: PreviewImageSource,
    /// Markdown alt text, used when the enlarged image fails to load.
    pub alt: String,
}

/// Identity of the rendered Markdown document owning an image overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DocumentKey {
    path: Option<PathBuf>,
    version: u64,
}

/// Scroll state and document identity for the Markdown preview pane.
///
/// The handle is tracked by the scrollable preview root, whose direct children
/// are the parsed top-level blocks. Document switches, explicit reloads and
/// preview toggles reset the scroll offset so a stale position never carries
/// over to another document, while edits in the same document keep it.
#[derive(Clone, Debug)]
pub struct MarkdownScrollState {
    scroll: ScrollHandle,
    document: Option<DocumentKey>,
}

impl Default for MarkdownScrollState {
    fn default() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            document: None,
        }
    }
}

/// Compute the vertical scroll offset that places `heading_top` at the top of
/// the viewport, clamped to the scrollable range `[-max_scroll, 0]`.
fn compute_anchor_scroll_offset(viewport_top: f32, heading_top: f32, max_scroll: f32) -> f32 {
    if !viewport_top.is_finite() || !heading_top.is_finite() || !max_scroll.is_finite() {
        return 0.0;
    }
    let max_scroll = max_scroll.max(0.0);
    (viewport_top - heading_top).clamp(-max_scroll, 0.0)
}

impl MarkdownScrollState {
    /// Scroll handle to pass to GPUI's `track_scroll` on the preview root.
    pub fn handle(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Current vertical scroll offset in pixels (non-positive when scrolled).
    pub fn offset_y(&self) -> f32 {
        self.scroll.offset().y.as_f32()
    }

    /// Synchronize with the rendered document.
    ///
    /// Scroll position resets only when the document path changes; buffer
    /// version bumps from editing keep the current offset so typing does not
    /// jump the preview back to the top.
    pub fn sync_document(&mut self, path: Option<&Path>, version: u64) -> bool {
        let path_changed = self
            .document
            .as_ref()
            .is_none_or(|previous| previous.path.as_deref() != path);
        if path_changed {
            self.document = Some(DocumentKey {
                path: path.map(Path::to_path_buf),
                version,
            });
            let changed = self.offset_y() != 0.0 || self.scroll.offset().x != px(0.0);
            self.scroll.set_offset(point(px(0.0), px(0.0)));
            return changed;
        }
        if let Some(document) = self.document.as_mut() {
            document.version = version;
        }
        false
    }

    /// Clear the document key and scroll position (hide, reload, reset).
    pub fn reset(&mut self) {
        self.document = None;
        self.scroll.set_offset(point(px(0.0), px(0.0)));
    }

    /// Scroll the top-level block at `block_index` to the top of the viewport.
    ///
    /// Returns `false` when the block has not been laid out yet.
    pub fn scroll_to_block(&mut self, block_index: usize) -> bool {
        let Some(item_bounds) = self.scroll.bounds_for_item(block_index) else {
            return false;
        };
        let viewport = self.scroll.bounds();
        let max_scroll = self.scroll.max_offset().y.as_f32().max(0.0);
        let offset = compute_anchor_scroll_offset(
            viewport.top().as_f32(),
            item_bounds.top().as_f32(),
            max_scroll,
        );
        self.scroll.set_offset(point(px(0.0), px(offset)));
        true
    }
}

/// Fraction of the overlay viewport used to fit the enlarged image at 1x zoom.
pub const IMAGE_VIEWER_FIT_FRACTION: f32 = 0.92;
/// Minimum zoom factor relative to the fitted size.
pub const IMAGE_VIEWER_MIN_ZOOM: f32 = 0.25;
/// Maximum zoom factor relative to the fitted size.
pub const IMAGE_VIEWER_MAX_ZOOM: f32 = 8.0;
/// Zoom factor applied per wheel notch.
const IMAGE_VIEWER_ZOOM_STEP: f32 = 1.1;
/// Pointer travel (in pixels) before a press is treated as a pan instead of a click.
const IMAGE_VIEWER_DRAG_THRESHOLD: f32 = 4.0;

/// A drag gesture in progress inside the enlarged-image overlay.
#[derive(Clone, Copy, Debug)]
struct PanDrag {
    last_x: f32,
    last_y: f32,
    start_pan_x: f32,
    start_pan_y: f32,
    total_dx: f32,
    total_dy: f32,
    panned: bool,
}

/// State for the Markdown preview's enlarged-image overlay.
///
/// The state is keyed to the current document path and buffer version so the
/// overlay closes when the document changes, reloads, or the preview is
/// re-rendered after an edit. It is held by the preview view rather than the
/// renderer because GPUI re-renders on every notification.
#[derive(Clone, Debug)]
pub struct ImageViewerState {
    zoomed: Option<ZoomedImage>,
    document: Option<DocumentKey>,
    zoom_factor: f32,
    pan_x: f32,
    pan_y: f32,
    natural_size: Option<(f32, f32)>,
    drag: Option<PanDrag>,
    suppress_click: bool,
}

impl Default for ImageViewerState {
    fn default() -> Self {
        Self {
            zoomed: None,
            document: None,
            zoom_factor: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            natural_size: None,
            drag: None,
            suppress_click: false,
        }
    }
}

/// Fit `natural` image dimensions into `viewport`, preserving aspect ratio and
/// never upscaling past 1:1 at the base zoom.
fn fit_image_size(natural: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
    if natural.0 <= 0.0 || natural.1 <= 0.0 {
        return (0.0, 0.0);
    }
    if viewport.0 <= 0.0 || viewport.1 <= 0.0 {
        return (natural.0, natural.1);
    }
    let avail_w = viewport.0 * IMAGE_VIEWER_FIT_FRACTION;
    let avail_h = viewport.1 * IMAGE_VIEWER_FIT_FRACTION;
    let scale = (avail_w / natural.0).min(avail_h / natural.1).min(1.0);
    (natural.0 * scale, natural.1 * scale)
}

/// Clamp a pan offset so the scaled image cannot leave a gap at its edges
/// while it is larger than the viewport, and stays centered otherwise.
fn clamp_image_pan(
    pan: (f32, f32),
    zoom: f32,
    natural: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    if viewport.0 <= 0.0 || viewport.1 <= 0.0 {
        return (0.0, 0.0);
    }
    let (base_w, base_h) = fit_image_size(natural, viewport);
    let max_x = ((base_w * zoom - viewport.0) / 2.0).max(0.0);
    let max_y = ((base_h * zoom - viewport.1) / 2.0).max(0.0);
    (pan.0.clamp(-max_x, max_x), pan.1.clamp(-max_y, max_y))
}

impl ZoomedImage {
    fn new(source: PreviewImageSource, alt: String) -> Self {
        Self { source, alt }
    }

    fn source_label(&self) -> String {
        match &self.source {
            PreviewImageSource::File(path) => path.to_string_lossy().into_owned(),
            PreviewImageSource::Data(data) => data_uri_display_label(&data.source),
        }
    }

    fn natural_size(&self) -> Option<(f32, f32)> {
        match &self.source {
            PreviewImageSource::File(path) => load_image_natural_size(path),
            PreviewImageSource::Data(data) => data_uri_natural_size(&data.image),
        }
    }
}

fn load_image_natural_size(path: &Path) -> Option<(f32, f32)> {
    if let Ok((width, height)) = image::image_dimensions(path) {
        let width = width as f32;
        let height = height as f32;
        if width > 0.0 && height > 0.0 {
            return Some((width, height));
        }
    }
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        return svg_natural_size(path);
    }
    None
}

fn svg_natural_size(path: &Path) -> Option<(f32, f32)> {
    use std::io::Read;

    let file = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 16 * 1024];
    let read = file.take(head.len() as u64).read(&mut head).ok()?;
    let text = String::from_utf8_lossy(&head[..read]);
    svg_dimensions_from_text(&text)
}

fn svg_dimensions_from_text(text: &str) -> Option<(f32, f32)> {
    let start = text.find("<svg")?;
    let tag_end = text[start..].find('>')? + start;
    let tag = &text[start..tag_end];
    let width = svg_attribute(tag, "width").and_then(|value| parse_svg_length(&value));
    let height = svg_attribute(tag, "height").and_then(|value| parse_svg_length(&value));
    if let (Some(width), Some(height)) = (width, height) {
        return Some((width, height));
    }
    let view_box = svg_attribute(tag, "viewBox")?;
    let numbers: Vec<f32> = view_box
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|part| part.parse::<f32>().ok())
        .collect();
    if numbers.len() == 4 && numbers[2] > 0.0 && numbers[3] > 0.0 {
        Some((numbers[2], numbers[3]))
    } else {
        None
    }
}

fn svg_attribute(tag: &str, name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut search_from = 0;
    while let Some(offset) = tag[search_from..].find(name) {
        let index = search_from + offset;
        let before_ok = index == 0 || bytes[index - 1].is_ascii_whitespace();
        let after = index + name.len();
        let after_ok =
            after < bytes.len() && (bytes[after] == b'=' || bytes[after].is_ascii_whitespace());
        if before_ok && after_ok {
            let rest = tag[after..].trim_start();
            if let Some(rest) = rest.strip_prefix('=') {
                let rest = rest.trim_start();
                let quote = rest.chars().next()?;
                if quote == '"' || quote == '\'' {
                    let value = &rest[quote.len_utf8()..];
                    let end = value.find(quote)?;
                    return Some(value[..end].to_string());
                }
            }
        }
        search_from = index + name.len();
    }
    None
}

fn parse_svg_length(value: &str) -> Option<f32> {
    let value = value.trim();
    let numeric = value.strip_suffix("px").unwrap_or(value).trim();
    let parsed = numeric.parse::<f32>().ok()?;
    (parsed.is_finite() && parsed > 0.0).then_some(parsed)
}

impl ImageViewerState {
    /// Currently enlarged image, if the overlay is open.
    pub fn zoomed(&self) -> Option<&ZoomedImage> {
        self.zoomed.as_ref()
    }

    /// Whether the enlarged-image overlay is open.
    pub fn is_open(&self) -> bool {
        self.zoomed.is_some()
    }

    /// Current zoom factor relative to the fitted image size.
    pub fn zoom(&self) -> f32 {
        self.zoom_factor
    }

    /// Current pan offset in viewport pixels from the centered position.
    pub fn pan(&self) -> (f32, f32) {
        (self.pan_x, self.pan_y)
    }

    /// Natural pixel size of the opened image, when it could be read.
    pub fn natural_size(&self) -> Option<(f32, f32)> {
        self.natural_size
    }

    /// Synchronize with the rendered document.
    ///
    /// Returns `true` when the overlay was closed because the document path or
    /// buffer version changed. Calling this on every render keeps ordinary
    /// re-renders from closing an open overlay.
    pub fn sync_document(&mut self, path: Option<&Path>, version: u64) -> bool {
        let key = DocumentKey {
            path: path.map(Path::to_path_buf),
            version,
        };
        if self.document.as_ref() != Some(&key) {
            self.document = Some(key);
            return self.close();
        }
        false
    }

    /// Open the overlay for `image`, or close it when the same image is clicked
    /// again.
    pub fn toggle_image(&mut self, image: ZoomedImage) {
        if self.zoomed.as_ref() == Some(&image) {
            self.close();
        } else {
            self.natural_size = image.natural_size();
            self.zoomed = Some(image);
            self.reset_view();
        }
    }

    /// Close the overlay (click without dragging, re-click, or Escape).
    pub fn close(&mut self) -> bool {
        let closed = self.zoomed.take().is_some();
        self.natural_size = None;
        self.reset_view();
        closed
    }

    /// Clear both the overlay and the document key (hide, reload, reset).
    pub fn reset(&mut self) {
        self.document = None;
        self.close();
    }

    /// Reset zoom and pan to the fitted, centered view (Ctrl+0 reset).
    pub fn reset_view(&mut self) -> bool {
        let changed = self.zoom_factor != 1.0
            || self.pan_x != 0.0
            || self.pan_y != 0.0
            || self.drag.is_some()
            || self.suppress_click;
        self.zoom_factor = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag = None;
        self.suppress_click = false;
        changed
    }

    /// Clamp the pan offset to the current viewport size (window resize).
    pub fn clamp_to_viewport(&mut self, viewport: (f32, f32)) {
        if let Some(natural) = self.natural_size {
            let pan = clamp_image_pan(
                (self.pan_x, self.pan_y),
                self.zoom_factor,
                natural,
                viewport,
            );
            self.pan_x = pan.0;
            self.pan_y = pan.1;
        } else {
            self.pan_x = 0.0;
            self.pan_y = 0.0;
        }
    }

    fn set_zoom(&mut self, target: f32, cursor: Option<(f32, f32)>, viewport: (f32, f32)) -> bool {
        if !target.is_finite() {
            return false;
        }
        let old = self.zoom_factor;
        let new = target.clamp(IMAGE_VIEWER_MIN_ZOOM, IMAGE_VIEWER_MAX_ZOOM);
        if (new - old).abs() <= f32::EPSILON {
            return false;
        }
        let ratio = new / old;
        let (center_x, center_y) = match cursor {
            Some((x, y)) => (x - viewport.0 / 2.0, y - viewport.1 / 2.0),
            None => (0.0, 0.0),
        };
        self.pan_x = center_x - (center_x - self.pan_x) * ratio;
        self.pan_y = center_y - (center_y - self.pan_y) * ratio;
        self.zoom_factor = new;
        if let Some(natural) = self.natural_size {
            let pan = clamp_image_pan((self.pan_x, self.pan_y), new, natural, viewport);
            self.pan_x = pan.0;
            self.pan_y = pan.1;
        }
        true
    }

    /// Zoom by `steps` wheel notches, anchoring at `cursor` (viewport-local
    /// pixels) or at the viewport center when `cursor` is `None`.
    pub fn apply_scroll_zoom(
        &mut self,
        steps: f32,
        cursor: Option<(f32, f32)>,
        viewport: (f32, f32),
    ) -> bool {
        if !steps.is_finite() || steps == 0.0 {
            return false;
        }
        let target = self.zoom_factor * IMAGE_VIEWER_ZOOM_STEP.powf(steps.clamp(-20.0, 20.0));
        self.set_zoom(target, cursor, viewport)
    }

    /// Begin a potential pan gesture at a viewport-local point.
    pub fn begin_pan(&mut self, x: f32, y: f32) {
        self.suppress_click = false;
        self.drag = Some(PanDrag {
            last_x: x,
            last_y: y,
            start_pan_x: self.pan_x,
            start_pan_y: self.pan_y,
            total_dx: 0.0,
            total_dy: 0.0,
            panned: false,
        });
    }

    /// Update the active pan gesture. Returns `true` when the displayed pan
    /// offset changed and a repaint is needed.
    pub fn drag_pan(&mut self, x: f32, y: f32, viewport: (f32, f32)) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        let dx = x - drag.last_x;
        let dy = y - drag.last_y;
        drag.last_x = x;
        drag.last_y = y;
        drag.total_dx += dx;
        drag.total_dy += dy;
        if !drag.panned && drag.total_dx.hypot(drag.total_dy) > IMAGE_VIEWER_DRAG_THRESHOLD {
            drag.panned = true;
        }
        let panned = drag.panned;
        let (start_x, start_y, total_dx, total_dy) = (
            drag.start_pan_x,
            drag.start_pan_y,
            drag.total_dx,
            drag.total_dy,
        );
        if !panned {
            return false;
        }
        let pan = if let Some(natural) = self.natural_size {
            clamp_image_pan(
                (start_x + total_dx, start_y + total_dy),
                self.zoom_factor,
                natural,
                viewport,
            )
        } else {
            (0.0, 0.0)
        };
        let changed =
            (pan.0 - self.pan_x).abs() > f32::EPSILON || (pan.1 - self.pan_y).abs() > f32::EPSILON;
        self.pan_x = pan.0;
        self.pan_y = pan.1;
        changed
    }

    /// Finish the active pan gesture, remembering whether it moved enough to
    /// suppress the trailing click-to-close.
    pub fn end_pan(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.suppress_click = drag.panned;
        }
    }

    /// Consume the click that follows a pan gesture. Returns `true` when the
    /// click belongs to a drag and must not close the overlay.
    pub fn consume_click_after_pan(&mut self) -> bool {
        let drag_panned = self.drag.take().is_some_and(|drag| drag.panned);
        let click_suppressed = std::mem::take(&mut self.suppress_click);
        drag_panned || click_suppressed
    }
}

/// What a click on a rendered preview image should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImageClickAction {
    OpenLink,
    Anchor(usize),
    AnchorMissing,
    Zoom,
}

/// Linked images keep following internal anchors or opening safe URLs;
/// unlinked images (and images with relative/unsafe link targets) toggle the
/// enlarged overlay instead.
fn image_click_action(url: Option<&str>, anchors: &HashMap<String, usize>) -> ImageClickAction {
    match url {
        Some(url) => match classify_link_target(url, anchors) {
            LinkAction::External => ImageClickAction::OpenLink,
            LinkAction::Anchor(index) => ImageClickAction::Anchor(index),
            LinkAction::AnchorMissing => ImageClickAction::AnchorMissing,
            LinkAction::Ignore => ImageClickAction::Zoom,
        },
        None => ImageClickAction::Zoom,
    }
}

/// A parsed math expression (`$...$` or `$$...$$`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct MathExpr {
    latex: String,
    display: bool,
}

/// A contiguous run of text sharing one inline style, or an inline image /
/// math atom.
#[derive(Clone, Debug)]
struct Run {
    text: String,
    style: InlineStyle,
    /// Destination URL when this run is a clickable link.
    url: Option<String>,
    image: Option<ImageRef>,
    math: Option<MathExpr>,
}

impl Run {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: InlineStyle::default(),
            url: None,
            image: None,
            math: None,
        }
    }

    fn styled(text: impl Into<String>, style: InlineStyle) -> Self {
        Self {
            text: text.into(),
            style,
            url: None,
            image: None,
            math: None,
        }
    }

    fn image(src: String, alt: String, url: Option<String>) -> Self {
        Self {
            text: String::new(),
            style: InlineStyle {
                link: url.is_some(),
                ..InlineStyle::default()
            },
            url,
            image: Some(ImageRef { src, alt }),
            math: None,
        }
    }

    fn math(latex: String, display: bool, style: InlineStyle, url: Option<String>) -> Self {
        Self {
            text: String::new(),
            style,
            url,
            image: None,
            math: Some(MathExpr { latex, display }),
        }
    }
}

/// A block-level element produced from the Markdown event stream.
#[derive(Clone, Debug)]
enum MdBlock {
    Heading {
        level: u8,
        runs: Vec<Run>,
        /// Explicit trailing `{#id}` attribute (trimmed), when present.
        explicit_id: Option<String>,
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
    Math {
        latex: String,
    },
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
    /// Explicit `{#id}` attribute of the heading currently being parsed.
    heading_id: Option<String>,
    list_stack: Vec<ListState>,
    item_marker: Option<String>,
    in_code_block: bool,
    code_block_text: String,
    code_block_lang: Option<String>,
    in_blockquote: bool,
    in_paragraph: bool,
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
    let mut blocks = ctx.blocks;
    expand_document_math_macros(&mut blocks);
    blocks
}

impl RenderCtx {
    fn push_event(&mut self, event: Event<'_>) {
        // Image alt text may contain inline markup; capture those events as
        // plain alt text and ignore nested tags so the outer link/style state
        // is not corrupted.
        if self.in_image {
            match event {
                Event::End(TagEnd::Image) => self.end_tag(TagEnd::Image),
                Event::Start(_) | Event::End(_) => {}
                Event::Text(t)
                | Event::Html(t)
                | Event::Code(t)
                | Event::InlineHtml(t)
                | Event::InlineMath(t)
                | Event::DisplayMath(t) => self.image_alt.push_str(&t),
                Event::SoftBreak => self.image_alt.push(' '),
                Event::HardBreak => self.image_alt.push('\n'),
                Event::FootnoteReference(name) => {
                    self.image_alt.push_str(&format!("[^{name}]"));
                }
                Event::Rule | Event::TaskListMarker(_) => {}
            }
            return;
        }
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
            Event::InlineMath(t) => {
                let url = if self.style.link {
                    self.current_url.clone()
                } else {
                    None
                };
                self.inline
                    .push(Run::math(t.to_string(), false, self.style, url));
            }
            Event::DisplayMath(t) => {
                let in_container = self.in_blockquote
                    || self.in_paragraph
                    || self.item_marker.is_some()
                    || self.heading_level.is_some()
                    || self.table.as_ref().is_some_and(|table| table.in_cell);
                if in_container || !self.inline.is_empty() {
                    let url = if self.style.link {
                        self.current_url.clone()
                    } else {
                        None
                    };
                    self.inline
                        .push(Run::math(t.to_string(), true, self.style, url));
                } else {
                    self.blocks.push(MdBlock::Math {
                        latex: t.to_string(),
                    });
                }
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
                self.in_paragraph = true;
                if let Some(label) = self.footnote_label.take() {
                    self.push_inline(&format!("[^{label}]: "), self.style);
                }
            }
            Tag::Heading { level, id, .. } => {
                self.flush_inline();
                self.heading_level = Some(heading_level(level));
                self.heading_id = id.as_deref().and_then(normalize_explicit_heading_id);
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
            TagEnd::Paragraph => {
                self.flush_inline();
                self.in_paragraph = false;
            }
            TagEnd::Heading(_) => {
                self.flush_inline();
                self.heading_level = None;
                self.heading_id = None;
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
                let src = self.image_url.clone();
                let url = if self.style.link {
                    self.current_url.clone()
                } else {
                    None
                };
                self.inline.push(Run::image(src, alt, url));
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
            && last.image.is_none()
            && last.math.is_none()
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
            image: None,
            math: None,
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
            let mut runs = runs;
            trim_heading_runs(&mut runs);
            self.blocks.push(MdBlock::Heading {
                level,
                runs,
                explicit_id: self.heading_id.take(),
            });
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
        if runs.len() == 1
            && runs[0].url.is_none()
            && let Some(math) = &runs[0].math
            && math.display
        {
            self.blocks.push(MdBlock::Math {
                latex: math.latex.clone(),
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
// Heading anchors
// ---------------------------------------------------------------------------

/// Validate an explicit `{#id}` heading attribute.
///
/// The parser strips the attribute block from the displayed heading text and
/// hands us its raw ID. Empty or control-character-only IDs are rejected so
/// malformed markers like `{#}` or `{# }` fall back to the auto-generated slug.
fn normalize_explicit_heading_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.to_string())
}

/// Drop trailing whitespace left behind when a trailing `{#id}` attribute is
/// separated from the heading text by spaces.
fn trim_heading_runs(runs: &mut Vec<Run>) {
    while let Some(last) = runs.last_mut() {
        if last.image.is_some() || last.math.is_some() {
            break;
        }
        let trimmed_len = last.text.trim_end().len();
        if trimmed_len != last.text.len() {
            last.text.truncate(trimmed_len);
        }
        if last.text.is_empty() && last.url.is_none() {
            runs.pop();
        } else {
            break;
        }
    }
}

/// Plain text of a heading's inline runs, used for slug generation.
fn heading_plain_text(runs: &[Run]) -> String {
    let mut text = String::new();
    for run in runs {
        if let Some(image) = &run.image {
            text.push_str(&image.alt);
        } else if let Some(math) = &run.math {
            text.push_str(&math.latex);
        } else {
            text.push_str(&run.text);
        }
    }
    text
}

/// Generate a GitHub-like heading slug.
///
/// Unicode letters and numbers, `_` and `-` are kept, whitespace becomes `-`,
/// and punctuation/symbols are dropped after lowercasing and trimming.
fn slugify_heading(text: &str) -> String {
    let mut slug = String::new();
    for ch in text.trim().to_lowercase().chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            slug.push(ch);
        } else if ch.is_whitespace() {
            slug.push('-');
        }
    }
    slug
}

/// Make `base` unique among previously emitted heading slugs, appending
/// `-1`, `-2`, ... like GitHub's slugger.
fn unique_heading_slug(base: String, occurrences: &mut HashMap<String, usize>) -> String {
    let is_new = match occurrences.entry(base.clone()) {
        std::collections::hash_map::Entry::Vacant(entry) => {
            entry.insert(0);
            true
        }
        std::collections::hash_map::Entry::Occupied(_) => false,
    };
    if is_new {
        return base;
    }
    loop {
        let count = {
            let entry = occurrences.entry(base.clone()).or_insert(0);
            *entry += 1;
            *entry
        };
        let candidate = format!("{base}-{count}");
        if let std::collections::hash_map::Entry::Vacant(entry) =
            occurrences.entry(candidate.clone())
        {
            entry.insert(0);
            return candidate;
        }
    }
}

/// Map every heading's anchor key to its top-level block index.
///
/// Explicit `{#id}` attributes are normalized the same way as link fragments
/// (percent-decode, trim, lowercase, whitespace to `-`) and reserved first so
/// auto-generated slugs never steal them. The first heading claiming an
/// explicit ID wins even if a later heading requests the same ID; duplicate
/// explicit IDs fall back to the heading's auto-generated slug. Auto slugs are
/// deduplicated against both earlier auto slugs and reserved explicit IDs.
fn build_anchor_map(blocks: &[MdBlock]) -> HashMap<String, usize> {
    let mut occurrences = HashMap::new();
    let mut claimed: Vec<Option<String>> = vec![None; blocks.len()];
    for (index, block) in blocks.iter().enumerate() {
        let MdBlock::Heading {
            explicit_id: Some(raw),
            ..
        } = block
        else {
            continue;
        };
        let key = normalize_anchor_target(raw);
        if key.is_empty() {
            continue;
        }
        match occurrences.entry(key.clone()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(0);
                claimed[index] = Some(key);
            }
            std::collections::hash_map::Entry::Occupied(_) => {}
        }
    }
    let mut anchors = HashMap::new();
    for (index, block) in blocks.iter().enumerate() {
        let MdBlock::Heading { runs, .. } = block else {
            continue;
        };
        if let Some(key) = claimed[index].as_ref() {
            anchors.insert(key.clone(), index);
            continue;
        }
        let base = slugify_heading(&heading_plain_text(runs));
        if base.is_empty() {
            continue;
        }
        let slug = unique_heading_slug(base, &mut occurrences);
        anchors.insert(slug, index);
    }
    anchors
}

/// Text after the leading `#` of a same-document anchor URL.
fn anchor_fragment(url: &str) -> Option<&str> {
    url.trim().strip_prefix('#')
}

/// Normalize an anchor fragment for lookup: percent-decode, trim, lowercase,
/// and turn whitespace into `-` to mirror `slugify_heading`.
fn normalize_anchor_target(fragment: &str) -> String {
    let decoded = percent_decode_path(fragment);
    let mut target = String::new();
    for ch in decoded.trim().to_lowercase().chars() {
        if ch.is_whitespace() {
            target.push('-');
        } else {
            target.push(ch);
        }
    }
    target
}

/// Resolve a same-document `#anchor` URL to its heading block index.
///
/// Relative links without `#` are not document anchors and return `None`.
fn resolve_anchor_url(url: &str, anchors: &HashMap<String, usize>) -> Option<usize> {
    let fragment = anchor_fragment(url)?;
    let target = normalize_anchor_target(fragment);
    if target.is_empty() {
        return None;
    }
    anchors.get(&target).copied()
}

/// Classification of a Markdown link target.
#[derive(Clone, Debug, PartialEq, Eq)]
enum LinkAction {
    /// Same-document anchor resolved to a top-level heading block index.
    Anchor(usize),
    /// Same-document anchor with no matching heading (must not open externally).
    AnchorMissing,
    /// Safe external URL that may be handed to the OS opener.
    External,
    /// Relative or unsafe URL; ignored for text links.
    Ignore,
}

fn classify_link_target(url: &str, anchors: &HashMap<String, usize>) -> LinkAction {
    if anchor_fragment(url).is_some() {
        return match resolve_anchor_url(url, anchors) {
            Some(index) => LinkAction::Anchor(index),
            None => LinkAction::AnchorMissing,
        };
    }
    if is_safe_link_url(url) {
        LinkAction::External
    } else {
        LinkAction::Ignore
    }
}

// ---------------------------------------------------------------------------
// Inline baseline layout
// ---------------------------------------------------------------------------

/// Fallback font ascent as a fraction of the text size.
///
/// `render_markdown_with_text_system` measures the shaped line ascent and
/// descent through GPUI's text system. This ratio is only used when no text
/// system is attached (unit tests/headless callers) or the text cannot be
/// represented as a single shaped line.
const TEXT_ASCENT_RATIO: f32 = 0.9;
/// Fallback font descent as a fraction of the text size.
const TEXT_DESCENT_RATIO: f32 = 0.25;
/// Preview line height for body text (20px at the 14px body size, matching
/// the editor's line height).
const MARKDOWN_LINE_HEIGHT_RATIO: f32 = 20.0 / 14.0;
/// Vertical padding above and below inline preview images so they do not touch
/// neighbouring lines while still participating in baseline alignment.
const INLINE_IMAGE_VERTICAL_PADDING: f32 = 4.0;
/// Maximum height of an inline preview image, matching `img().max_h(520px)`.
const MAX_INLINE_IMAGE_HEIGHT: f32 = 520.0;

fn finite_nonnegative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Line height in pixels for Markdown preview text at `font_px`.
fn markdown_line_height_px(font_px: f32) -> f32 {
    let font_px = finite_nonnegative(font_px);
    if font_px <= 0.0 {
        return 0.0;
    }
    (font_px * MARKDOWN_LINE_HEIGHT_RATIO).round().max(font_px)
}

/// Distance from the top of a line box to its baseline, matching GPUI's
/// `paint_line` centering of the shaped line ascent/descent in `line_height`.
fn baseline_offset_from_metrics(ascent_px: f32, descent_px: f32, line_height_px: f32) -> f32 {
    let line_height = finite_nonnegative(line_height_px);
    if line_height <= 0.0 {
        return 0.0;
    }
    let ascent = if ascent_px.is_finite() {
        ascent_px
    } else {
        0.0
    };
    let descent = if descent_px.is_finite() {
        descent_px
    } else {
        0.0
    };
    let padding_top = (line_height - ascent - descent) / 2.0;
    (padding_top + ascent).clamp(0.0, line_height)
}

/// Approximate distance from the top of a text line box to its baseline.
fn text_baseline_offset(font_px: f32, line_height_px: f32) -> f32 {
    let font_px = finite_nonnegative(font_px);
    baseline_offset_from_metrics(
        font_px * TEXT_ASCENT_RATIO,
        font_px * TEXT_DESCENT_RATIO,
        line_height_px,
    )
}

/// Measure the shaped vertical metrics of rendered text using GPUI's text
/// system.
///
/// GPUI paints each line with `(line_height - ascent - descent) / 2 + ascent`
/// where `ascent`/`descent` come from shaping the rendered runs, so shaping
/// the same text and runs here produces the exact painted baseline. Explicit
/// newlines are split into lines with `TextSystem::shape_text` (the same
/// path GPUI's text element uses), each line box contributes its height, and
/// the final baseline is the preceding line heights plus the shaped baseline
/// of the last line. Returns `None` when no text system is attached; callers
/// then fall back to [`InlineVerticalMetrics::text`].
fn measured_text_vertical_metrics(
    env: &RenderEnv<'_>,
    text: &str,
    runs: &[TextRun],
    font_px: f32,
    line_height_px: f32,
) -> Option<InlineVerticalMetrics> {
    let font_px = finite_nonnegative(font_px);
    if font_px <= 0.0 || text.is_empty() || runs.is_empty() {
        return None;
    }
    let text_system = env.text_system?;
    let height = finite_nonnegative(line_height_px);

    if !text.contains('\n') {
        let layout = text_system.layout_line(text, px(font_px), runs, None);
        let ascent = layout.ascent.as_f32();
        let descent = layout.descent.as_f32();
        return measured_line_vertical_metrics(text_system, runs, font_px, height, ascent, descent);
    }

    // Hard breaks split the chunk into separate shaped lines. Shape them with
    // GPUI's own newline handling so styled runs spanning line boundaries are
    // sliced exactly as the text element slices them.
    let lines = text_system
        .shape_text(SharedString::from(text), px(font_px), runs, None, None)
        .ok()?;
    let last_line = lines.last()?;
    let last_ascent = last_line.ascent().as_f32();
    let last_descent = last_line.descent().as_f32();
    if !last_ascent.is_finite() || !last_descent.is_finite() {
        return None;
    }
    if height <= 0.0 {
        return Some(InlineVerticalMetrics {
            height,
            baseline: 0.0,
        });
    }
    let (last_ascent, last_descent) =
        resolved_line_ascent_descent(text_system, runs, font_px, last_ascent, last_descent)?;
    let last_index = lines.len() - 1;
    let mut total_height = 0.0;
    let mut baseline_from_top = 0.0;
    for (index, line) in lines.iter().enumerate() {
        let line_box_height = finite_nonnegative(line.size(px(height)).height.as_f32());
        total_height += line_box_height;
        if index < last_index {
            baseline_from_top += line_box_height;
        }
    }
    baseline_from_top += baseline_offset_from_metrics(last_ascent, last_descent, height);
    Some(InlineVerticalMetrics {
        height: total_height,
        baseline: baseline_from_top.min(total_height),
    })
}

/// Build measured metrics for one line box, using the resolved font metrics
/// when shaping leaves a line with zero extents.
fn measured_line_vertical_metrics(
    text_system: &WindowTextSystem,
    runs: &[TextRun],
    font_px: f32,
    height: f32,
    ascent: f32,
    descent: f32,
) -> Option<InlineVerticalMetrics> {
    if !ascent.is_finite() || !descent.is_finite() {
        return None;
    }
    if height <= 0.0 {
        return Some(InlineVerticalMetrics {
            height,
            baseline: 0.0,
        });
    }
    let (ascent, descent) =
        resolved_line_ascent_descent(text_system, runs, font_px, ascent, descent)?;
    Some(InlineVerticalMetrics {
        height,
        baseline: baseline_offset_from_metrics(ascent, descent, height),
    })
}

/// Fall back to the resolved font's metrics when shaping yields zero extents
/// (e.g. a test text system returning empty shape extents).
fn resolved_line_ascent_descent(
    text_system: &WindowTextSystem,
    runs: &[TextRun],
    font_px: f32,
    ascent: f32,
    descent: f32,
) -> Option<(f32, f32)> {
    if ascent > 0.0 || descent > 0.0 {
        return Some((ascent, descent));
    }
    let font = &runs.iter().find(|run| run.len > 0)?.font;
    let font_id = text_system.resolve_font(font);
    let font_ascent = text_system.ascent(font_id, px(font_px)).as_f32();
    let font_descent = text_system.descent(font_id, px(font_px)).as_f32();
    if !font_ascent.is_finite()
        || !font_descent.is_finite()
        || (font_ascent <= 0.0 && font_descent <= 0.0)
    {
        return None;
    }
    Some((font_ascent, font_descent))
}

/// Measured vertical metrics for prepared styled text parts, falling back to
/// approximate metrics when no GPUI text system is available.
fn text_metrics_for_styled_parts(
    env: &RenderEnv<'_>,
    text: &str,
    runs: &[TextRun],
    font_px: f32,
    line_height_px: f32,
) -> InlineVerticalMetrics {
    measured_text_vertical_metrics(env, text, runs, font_px, line_height_px)
        .unwrap_or_else(|| InlineVerticalMetrics::text(font_px, line_height_px))
}

/// Measured vertical metrics for Markdown inline runs.
fn text_metrics_for_runs(
    env: &RenderEnv<'_>,
    runs: &[Run],
    color: Hsla,
    force_bold: bool,
    font_px: f32,
    line_height_px: f32,
) -> InlineVerticalMetrics {
    let (text, text_runs, _) =
        build_styled_text_parts(runs, env.family, env.fallbacks, color, force_bold);
    text_metrics_for_styled_parts(env, &text, &text_runs, font_px, line_height_px)
}

/// Vertical metrics of one item in an inline Markdown row.
#[derive(Clone, Copy, Debug, PartialEq)]
struct InlineVerticalMetrics {
    /// Total height of the item's layout box in pixels.
    height: f32,
    /// Distance from the top of the box to its last text or math baseline.
    baseline: f32,
}

impl InlineVerticalMetrics {
    fn text(font_px: f32, line_height_px: f32) -> Self {
        let height = finite_nonnegative(line_height_px);
        Self {
            height,
            baseline: text_baseline_offset(font_px, height),
        }
    }

    fn math(height_px: f32, baseline_px: f32) -> Self {
        let height = finite_nonnegative(height_px);
        Self {
            height,
            baseline: finite_nonnegative(baseline_px).min(height),
        }
    }

    /// Image boxes use their bottom edge as the baseline by default.
    fn image(height_px: f32) -> Self {
        let height = finite_nonnegative(height_px);
        Self {
            height,
            baseline: height,
        }
    }

    /// Add equal top and bottom padding around the item box.
    fn with_vertical_padding(self, padding_px: f32) -> Self {
        let padding = finite_nonnegative(padding_px);
        Self {
            height: self.height + 2.0 * padding,
            baseline: self.baseline + padding,
        }
    }

    /// Distance from the last baseline to the bottom edge of the box.
    fn descent(&self) -> f32 {
        let height = finite_nonnegative(self.height);
        let baseline = finite_nonnegative(self.baseline).min(height);
        (height - baseline).max(0.0)
    }
}

/// Result of aligning inline items on a shared baseline.
#[derive(Clone, Debug, PartialEq)]
struct InlineBaselineLayout {
    /// Distance from the top of the tallest item to the shared baseline.
    baseline_from_top: f32,
    /// Height of the tallest item plus the deepest descent below the baseline.
    line_height: f32,
    /// Bottom margins that align each item's baseline when the row uses
    /// `items_end()`.
    bottom_margins: Vec<f32>,
}

/// Compute the bottom margins that align `descents` on a common baseline.
///
/// Flex rows place each item's margin box bottom at the line bottom. Giving
/// item `i` a bottom margin of `max_descent - descent[i]` moves its content
/// bottom up so that every item's last baseline lands on the same line, while
/// the auto line height still reserves room for the deepest descender.
fn inline_baseline_bottom_margins(descents: &[f32]) -> Vec<f32> {
    let max_descent = descents
        .iter()
        .map(|descent| finite_nonnegative(*descent))
        .fold(0.0, f32::max);
    descents
        .iter()
        .map(|descent| (max_descent - finite_nonnegative(*descent)).max(0.0))
        .collect()
}

/// Align a set of inline items (text, inline math, image) on one baseline.
fn layout_inline_baseline(items: &[InlineVerticalMetrics]) -> InlineBaselineLayout {
    if items.is_empty() {
        return InlineBaselineLayout {
            baseline_from_top: 0.0,
            line_height: 0.0,
            bottom_margins: Vec::new(),
        };
    }
    let baseline_from_top = items
        .iter()
        .map(|item| {
            let height = finite_nonnegative(item.height);
            finite_nonnegative(item.baseline).min(height)
        })
        .fold(0.0, f32::max);
    let descents: Vec<f32> = items.iter().map(InlineVerticalMetrics::descent).collect();
    let max_descent = descents.iter().copied().fold(0.0, f32::max);
    InlineBaselineLayout {
        baseline_from_top,
        line_height: baseline_from_top + max_descent,
        bottom_margins: inline_baseline_bottom_margins(&descents),
    }
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

fn render_block(block: &MdBlock, index: usize, env: &RenderEnv<'_>) -> Div {
    let fg = color(theme::text());
    let muted = color(theme::text_muted());
    match block {
        MdBlock::Heading { level, runs, .. } => {
            let font_px = heading_px_value(*level) as f32;
            div()
                .mt(px(12.0))
                .mb(px(6.0))
                .text_size(heading_px(*level))
                .line_height(px(markdown_line_height_px(font_px)))
                .child(render_inline(
                    env,
                    format!("md-{index}-heading"),
                    runs,
                    fg,
                    true,
                    Some(*level),
                    font_px,
                ))
        }
        MdBlock::Paragraph(runs) => div()
            .mb(px(6.0))
            .text_size(px(14.0))
            .line_height(px(markdown_line_height_px(14.0)))
            .child(render_inline(
                env,
                format!("md-{index}-paragraph"),
                runs,
                fg,
                false,
                None,
                14.0,
            )),
        MdBlock::CodeBlock { lang, text } => render_code_block(env, lang.as_deref(), text, index),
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
            .line_height(px(markdown_line_height_px(14.0)))
            .child(
                div()
                    .w(px(22.0))
                    .flex_none()
                    .text_color(muted)
                    .child(marker.clone()),
            )
            .child(div().flex_1().min_w_0().child(render_inline(
                env,
                format!("md-{index}-item"),
                runs,
                fg,
                false,
                None,
                14.0,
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
                    .line_height(px(markdown_line_height_px(14.0)))
                    .children(paragraphs.iter().enumerate().map(|(p, runs)| {
                        div().mb(px(2.0)).child(render_inline(
                            env,
                            format!("md-{index}-quote-{p}"),
                            runs,
                            muted,
                            false,
                            None,
                            14.0,
                        ))
                    })),
            ),
        MdBlock::Table(rows) => {
            let mut column = div()
                .flex()
                .flex_col()
                .my(px(8.0))
                .text_size(px(13.0))
                .line_height(px(markdown_line_height_px(13.0)));
            for (r, row) in rows.iter().enumerate() {
                column = column.child(div().flex().flex_row().w_full().children(
                    row.cells.iter().enumerate().map(|(c, cell)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(8.0))
                            .py(px(4.0))
                            .child(render_inline(
                                env,
                                format!("md-{index}-cell-{r}-{c}"),
                                cell,
                                fg,
                                row.header,
                                None,
                                13.0,
                            ))
                    }),
                ));
                column = column.child(div().w_full().h(px(1.0)).bg(color(theme::chrome_border())));
            }
            column
        }
        MdBlock::Math { latex } => render_display_math(env, latex, index),
        MdBlock::Rule => div()
            .w_full()
            .h(px(1.0))
            .my(px(10.0))
            .bg(color(theme::chrome_border())),
    }
}

fn render_inline(
    env: &RenderEnv<'_>,
    id_base: String,
    runs: &[Run],
    color: Hsla,
    force_bold: bool,
    heading_level: Option<u8>,
    font_px: f32,
) -> Div {
    let line_height_px = markdown_line_height_px(font_px);
    if !runs
        .iter()
        .any(|run| run.image.is_some() || run.math.is_some())
    {
        return div().line_height(px(line_height_px)).child(linkified_text(
            env,
            id_for(id_base),
            runs,
            color,
            force_bold,
        ));
    }
    let mut children: Vec<InlineRenderedChild> = Vec::new();
    let mut chunk: Vec<Run> = Vec::new();
    let mut chunk_index = 0usize;
    let mut item_index = 0usize;
    let placeholder_metrics = text_metrics_for_runs(
        env,
        &[Run::styled(
            "M",
            InlineStyle {
                code: true,
                ..InlineStyle::default()
            },
        )],
        color,
        false,
        font_px,
        line_height_px,
    );
    for run in runs {
        if let Some(image) = &run.image {
            flush_text_chunk(
                env,
                &id_base,
                &mut chunk_index,
                &mut chunk,
                color,
                force_bold,
                font_px,
                line_height_px,
                &mut children,
            );
            let (element, metrics) = render_image(
                env,
                image,
                run.url.as_deref(),
                format!("{id_base}-i{item_index}"),
                color,
                placeholder_metrics,
            );
            children.push(InlineRenderedChild {
                element: element.into_any_element(),
                metrics,
            });
            item_index += 1;
        } else if let Some(math) = &run.math {
            flush_text_chunk(
                env,
                &id_base,
                &mut chunk_index,
                &mut chunk,
                color,
                force_bold,
                font_px,
                line_height_px,
                &mut children,
            );
            let (element, metrics) = render_inline_math(
                env,
                math,
                run.style,
                run.url.as_deref(),
                format!("{id_base}-m{item_index}"),
                color,
                force_bold,
                heading_level,
            );
            children.push(InlineRenderedChild {
                element: element.into_any_element(),
                metrics,
            });
            item_index += 1;
        } else {
            chunk.push(run.clone());
        }
    }
    flush_text_chunk(
        env,
        &id_base,
        &mut chunk_index,
        &mut chunk,
        color,
        force_bold,
        font_px,
        line_height_px,
        &mut children,
    );
    let metrics: Vec<InlineVerticalMetrics> = children.iter().map(|child| child.metrics).collect();
    let layout = layout_inline_baseline(&metrics);
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_end()
        .line_height(px(line_height_px))
        .children(
            children
                .into_iter()
                .zip(layout.bottom_margins)
                .map(|(child, margin)| {
                    div().mb(px(margin)).child(child.element).into_any_element()
                }),
        )
}

struct InlineRenderedChild {
    element: AnyElement,
    metrics: InlineVerticalMetrics,
}

#[allow(clippy::too_many_arguments)]
fn flush_text_chunk(
    env: &RenderEnv<'_>,
    id_base: &str,
    chunk_index: &mut usize,
    chunk: &mut Vec<Run>,
    color: Hsla,
    force_bold: bool,
    font_px: f32,
    line_height_px: f32,
    children: &mut Vec<InlineRenderedChild>,
) {
    if chunk.is_empty() {
        return;
    }
    let id = id_for(format!("{id_base}-t{}", *chunk_index));
    *chunk_index += 1;
    let runs = std::mem::take(chunk);
    let (text, text_runs, links) =
        build_styled_text_parts(&runs, env.family, env.fallbacks, color, force_bold);
    let metrics = text_metrics_for_styled_parts(env, &text, &text_runs, font_px, line_height_px);
    let styled = StyledText::new(text).with_runs(text_runs);
    let element = div()
        .min_w_0()
        .max_w(relative(1.0))
        .line_height(px(line_height_px))
        .child(interactive_text(env, id, styled, links))
        .into_any_element();
    children.push(InlineRenderedChild { element, metrics });
}

// ---- images ---------------------------------------------------------------

const IMAGE_EXTENSIONS: &[&str] = &[
    "avif", "jpg", "jpeg", "png", "gif", "webp", "tif", "tiff", "tga", "dds", "bmp", "ico", "hdr",
    "exr", "pbm", "pam", "ppm", "pgm", "ff", "farbfeld", "qoi", "svg",
];

/// Maximum decoded size of an in-memory `data:` URI preview image.
///
/// Payloads that decode to more than 8 MiB, or whose encoded form would exceed
/// the equivalent base64 length, are rejected before decoding and fall back to
/// the `[image: alt] src` placeholder so a document cannot force unbounded
/// allocations in the preview.
pub const MAX_DATA_URI_IMAGE_BYTES: usize = 8 * 1024 * 1024;

fn is_data_uri(src: &str) -> bool {
    src.get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Percent-decode `input` into bytes, rejecting malformed escapes and output
/// larger than `limit`.
fn percent_decode_bytes_bounded(input: &str, limit: usize) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len().min(limit));
    let mut i = 0;
    while i < bytes.len() {
        let value = if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_value(bytes[i + 1])?;
            let lo = hex_value(bytes[i + 2])?;
            i += 3;
            hi * 16 + lo
        } else {
            let value = bytes[i];
            i += 1;
            value
        };
        if out.len() >= limit {
            return None;
        }
        out.push(value);
    }
    Some(out)
}

fn decode_data_uri_base64(payload: &str, max_decoded_bytes: usize) -> Option<Vec<u8>> {
    let groups = max_decoded_bytes / 3 + usize::from(max_decoded_bytes % 3 != 0);
    let max_encoded = groups.checked_mul(4)?;
    // Base64 in the wild may be percent-escaped (`%2B` / `%2F`) and wrapped
    // with arbitrary whitespace, so decode escapes and strip whitespace while
    // enforcing the limit on the cleaned length (not on the raw payload).
    let bytes = payload.as_bytes();
    let mut cleaned = Vec::with_capacity(bytes.len().min(max_encoded));
    let mut index = 0;
    while index < bytes.len() {
        let value = if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_value(bytes[index + 1])?;
            let lo = hex_value(bytes[index + 2])?;
            index += 3;
            hi * 16 + lo
        } else {
            let value = bytes[index];
            index += 1;
            value
        };
        if value.is_ascii_whitespace() {
            continue;
        }
        if cleaned.len() >= max_encoded {
            return None;
        }
        cleaned.push(value);
    }
    if cleaned.is_empty() {
        return None;
    }
    let decoded = STANDARD_PAD_INDIFFERENT.decode(&cleaned).ok()?;
    if decoded.is_empty() || decoded.len() > max_decoded_bytes {
        return None;
    }
    Some(decoded)
}

/// Short display label for a `data:` URI so fallback text and overlays never
/// embed the whole (potentially megabyte-scale) URI.
fn data_uri_display_label(src: &str) -> String {
    let trimmed = src.trim();
    let (metadata, payload) = trimmed.split_once(',').unwrap_or((trimmed, ""));
    let head: String = metadata.chars().take(64).collect();
    let ellipsis = if metadata.chars().count() > 64 {
        "…"
    } else {
        ""
    };
    format!("{head}{ellipsis} ({} chars)", payload.chars().count())
}

/// Decode a `data:` URI image into memory, or return `None` for malformed
/// URIs, non-image/unsupported MIME types, empty or oversized payloads, and
/// invalid base64/percent escapes.
fn data_uri_image_format(mime: &str) -> Option<ImageFormat> {
    match mime {
        // GPUI calls ICO `image/ico`; accept the standard IANA aliases too.
        "image/x-icon" | "image/vnd.microsoft.icon" => Some(ImageFormat::Ico),
        _ => ImageFormat::from_mime_type(mime),
    }
}

fn parse_data_uri_image_with_limit(src: &str, max_bytes: usize) -> Option<DataUriImage> {
    let src = src.trim();
    if !is_data_uri(src) {
        return None;
    }
    let rest = &src[5..];
    let (metadata, payload) = rest.split_once(',')?;
    let mut parts = metadata.split(';');
    let mime = parts.next()?.trim().to_ascii_lowercase();
    if !mime.starts_with("image/") {
        return None;
    }
    let format = data_uri_image_format(&mime)?;
    let is_base64 = parts.any(|part| part.trim().eq_ignore_ascii_case("base64"));
    let bytes = if is_base64 {
        decode_data_uri_base64(payload, max_bytes)?
    } else {
        percent_decode_bytes_bounded(payload, max_bytes)?
    };
    if bytes.is_empty() || bytes.len() > max_bytes {
        return None;
    }
    Some(DataUriImage {
        source: src.to_string(),
        image: Arc::new(Image::from_bytes(format, bytes)),
    })
}

#[derive(Default)]
struct DataUriCache {
    entries: HashMap<String, Arc<DataUriImage>>,
    bytes: usize,
}

const DATA_URI_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;
static DATA_URI_CACHE: OnceLock<Mutex<DataUriCache>> = OnceLock::new();
#[cfg(test)]
static DATA_URI_TEST_LOCK: Mutex<()> = Mutex::new(());

fn parse_data_uri_image(src: &str) -> Option<Arc<DataUriImage>> {
    // The cache is process-global; serialize cache-mutating tests so one
    // test's eviction cannot race another test's cache-reuse assertion.
    #[cfg(test)]
    let _test_guard = DATA_URI_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let trimmed = src.trim();
    let cache = DATA_URI_CACHE.get_or_init(|| Mutex::new(DataUriCache::default()));
    if let Some(cached) = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entries
        .get(trimmed)
    {
        return Some(cached.clone());
    }
    let decoded = Arc::new(parse_data_uri_image_with_limit(
        trimmed,
        MAX_DATA_URI_IMAGE_BYTES,
    )?);
    // Account for the duplicated URI strings (map key + DataUriImage.source)
    // and the decoded image bytes when enforcing the cache memory budget.
    let cost = trimmed
        .len()
        .saturating_mul(2)
        .saturating_add(decoded.image.bytes.len());
    let mut cache = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cost <= DATA_URI_CACHE_MAX_BYTES {
        if cache.bytes + cost > DATA_URI_CACHE_MAX_BYTES {
            cache.entries.clear();
            cache.bytes = 0;
        }
        cache.bytes += cost;
        cache.entries.insert(trimmed.to_string(), decoded.clone());
    }
    Some(decoded)
}

/// Resolve a Markdown image source to an in-memory data image or a canonical
/// local file under `base_dir`. Other URI schemes and remote URLs stay
/// rejected (the preview performs no network requests).
fn resolve_preview_image(src: &str, base_dir: Option<&Path>) -> Option<PreviewImageSource> {
    let src = src.trim();
    if is_data_uri(src) {
        parse_data_uri_image(src).map(PreviewImageSource::Data)
    } else {
        resolve_image_path(src, base_dir).map(PreviewImageSource::File)
    }
}

fn data_uri_crate_format(format: ImageFormat) -> Option<image::ImageFormat> {
    match format {
        ImageFormat::Png => Some(image::ImageFormat::Png),
        ImageFormat::Jpeg => Some(image::ImageFormat::Jpeg),
        ImageFormat::Webp => Some(image::ImageFormat::WebP),
        ImageFormat::Gif => Some(image::ImageFormat::Gif),
        ImageFormat::Bmp => Some(image::ImageFormat::Bmp),
        ImageFormat::Tiff => Some(image::ImageFormat::Tiff),
        ImageFormat::Ico => Some(image::ImageFormat::Ico),
        ImageFormat::Pnm => Some(image::ImageFormat::Pnm),
        ImageFormat::Svg => None,
    }
}

fn data_uri_natural_size(image: &Image) -> Option<(f32, f32)> {
    if image.format == ImageFormat::Svg {
        let head = &image.bytes[..image.bytes.len().min(16 * 1024)];
        let text = String::from_utf8_lossy(head);
        return svg_dimensions_from_text(&text);
    }
    let format = data_uri_crate_format(image.format)?;
    let reader =
        image::ImageReader::with_format(std::io::Cursor::new(image.bytes.as_slice()), format);
    let (width, height) = reader.into_dimensions().ok()?;
    if width > 0 && height > 0 {
        Some((width as f32, height as f32))
    } else {
        None
    }
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn normalize_base_dir(base_dir: Option<&Path>) -> Option<&Path> {
    let base = base_dir?;
    Some(if base.as_os_str().is_empty() {
        Path::new(".")
    } else {
        base
    })
}

/// Lexically resolve `.` / `..` without touching the filesystem.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => {
                out.push(component.as_os_str());
            }
        }
    }
    out
}

/// Resolve a local Markdown image path to a canonical file under `base_dir`.
///
/// Remote URLs and other URI schemes are rejected (the preview intentionally
/// performs no network requests), and absolute, UNC, or `..` paths that
/// escape the document directory are refused before canonicalization.
fn resolve_image_path(src: &str, base_dir: Option<&Path>) -> Option<PathBuf> {
    let src = src.trim();
    if src.is_empty() {
        return None;
    }
    // Reject UNC network paths and URI schemes (`http:`, `file:`, `data:`,
    // `javascript:`, …) while still allowing a Windows drive prefix such as
    // `C:\dir\img.png`.
    if src.starts_with("//") || src.starts_with(r"\\") {
        return None;
    }
    if let Some(colon) = src.find(':') {
        let scheme = &src[..colon];
        let is_drive = colon == 1
            && matches!(src.as_bytes().get(2), Some(b'/' | b'\\'))
            && scheme.chars().all(|c| c.is_ascii_alphabetic());
        if !is_drive
            && !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return None;
        }
    }
    let clean = src.split(['?', '#']).next().unwrap_or(src);
    let decoded = percent_decode_path(clean);
    let raw_path = Path::new(&decoded);
    let base_input = normalize_base_dir(base_dir)?;
    let base_abs = std::path::absolute(base_input).ok()?;
    let base_lexical = normalize_lexical(&base_abs);
    let candidate_lexical = if raw_path.is_absolute() {
        normalize_lexical(raw_path)
    } else {
        normalize_lexical(&base_lexical.join(raw_path))
    };
    if !candidate_lexical.starts_with(&base_lexical) {
        return None;
    }
    let base = std::fs::canonicalize(&base_lexical).ok()?;
    let canonical = std::fs::canonicalize(&candidate_lexical).ok()?;
    if !canonical.starts_with(&base) || !canonical.is_file() {
        return None;
    }
    let ext = canonical
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())?;
    if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    Some(canonical)
}

fn image_placeholder(
    env: &RenderEnv<'_>,
    id: String,
    label: &str,
    fallback_color: Hsla,
    url: Option<&str>,
) -> Div {
    let run = Run {
        text: label.to_string(),
        style: InlineStyle {
            code: true,
            link: url.is_some(),
            ..InlineStyle::default()
        },
        url: url.map(str::to_string),
        image: None,
        math: None,
    };
    div().max_w(relative(1.0)).child(linkified_text(
        env,
        id_for(id),
        &[run],
        fallback_color,
        false,
    ))
}

fn preview_image_natural_height(source: &PreviewImageSource) -> Option<f32> {
    match source {
        PreviewImageSource::File(path) => load_image_natural_size(path).map(|(_, height)| height),
        PreviewImageSource::Data(data) => {
            data_uri_natural_size(&data.image).map(|(_, height)| height)
        }
    }
}

fn render_image(
    env: &RenderEnv<'_>,
    image: &ImageRef,
    url: Option<&str>,
    id: String,
    color: Hsla,
    placeholder_metrics: InlineVerticalMetrics,
) -> (Div, InlineVerticalMetrics) {
    let alt = image.alt.trim();
    let source_label = if is_data_uri(image.src.trim()) {
        data_uri_display_label(&image.src)
    } else {
        image.src.clone()
    };
    let label = if alt.is_empty() {
        crate::app::loc_format(env.loc.get("markdown.image_placeholder"), &[&source_label])
    } else {
        crate::app::loc_format(
            env.loc.get("markdown.image_placeholder_alt"),
            &[alt, &source_label],
        )
    };
    let Some(source) = resolve_preview_image(&image.src, env.base_dir) else {
        return (
            image_placeholder(env, id, &label, color, url),
            placeholder_metrics,
        );
    };
    let natural_height = preview_image_natural_height(&source)
        .map(finite_nonnegative)
        .unwrap_or(0.0)
        .min(MAX_INLINE_IMAGE_HEIGHT);
    let fallback_color = color;
    let fallback_label = label;
    let img_el = match &source {
        PreviewImageSource::File(path) => img(path.clone()),
        PreviewImageSource::Data(data) => img(data.image.clone()),
    }
    .max_w(relative(1.0))
    .max_h(px(MAX_INLINE_IMAGE_HEIGHT))
    .with_fallback(move || {
        div()
            .text_size(px(13.0))
            .text_color(fallback_color)
            .child(fallback_label.clone())
            .into_any_element()
    })
    .id(id_for(format!("{id}-img")));
    let image_el: AnyElement = match image_click_action(url, &env.anchors) {
        ImageClickAction::OpenLink => {
            let url = url.unwrap_or_default().to_string();
            img_el
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
        }
        ImageClickAction::Anchor(block_index) => {
            if let Some(handler) = env.on_anchor_click.clone() {
                img_el
                    .on_click(move |_, window, cx| handler(block_index, window, cx))
                    .into_any_element()
            } else {
                img_el.into_any_element()
            }
        }
        ImageClickAction::AnchorMissing => img_el.into_any_element(),
        ImageClickAction::Zoom => {
            if let Some(handler) = env.on_image_click.clone() {
                let zoomed = ZoomedImage::new(source.clone(), image.alt.clone());
                img_el
                    .on_click(move |_, window, cx| handler(zoomed.clone(), window, cx))
                    .into_any_element()
            } else {
                img_el.into_any_element()
            }
        }
    };
    let element = div()
        .py(px(INLINE_IMAGE_VERTICAL_PADDING))
        .min_w_0()
        .max_w(relative(1.0))
        .child(image_el);
    // The image bottom sits on the text baseline; the wrapper's bottom
    // padding stays below it so alignment preserves the vertical padding.
    let metrics = InlineVerticalMetrics::image(natural_height)
        .with_vertical_padding(INLINE_IMAGE_VERTICAL_PADDING);
    (element, metrics)
}

/// Render the enlarged view of a local or in-memory preview image inside its
/// modal overlay.
///
/// The caller supplies the occluding backdrop, viewport size, zoom/pan state
/// and handlers; this only builds the pannable/zoomable image with a fallback
/// label for undecodable content. When the natural size is unknown (for example
/// an unsupported header or a non-raster SVG), it falls back to the centered
/// fit at 1x.
pub fn render_zoomed_image(
    zoomed: &ZoomedImage,
    loc: &npp_core::Localization,
    viewport: (f32, f32),
    zoom: f32,
    pan: (f32, f32),
    natural_size: Option<(f32, f32)>,
) -> Div {
    let source_label = zoomed.source_label();
    let alt = zoomed.alt.trim();
    let label = if alt.is_empty() {
        crate::app::loc_format(loc.get("markdown.image_placeholder"), &[&source_label])
    } else {
        crate::app::loc_format(
            loc.get("markdown.image_placeholder_alt"),
            &[alt, &source_label],
        )
    };
    let fallback_color = color(theme::text());
    if let Some((natural_w, natural_h)) = natural_size
        && natural_w > 0.0
        && natural_h > 0.0
        && viewport.0 > 0.0
        && viewport.1 > 0.0
    {
        let (base_w, base_h) = fit_image_size((natural_w, natural_h), viewport);
        let display_w = (base_w * zoom).max(1.0);
        let display_h = (base_h * zoom).max(1.0);
        let left = (viewport.0 - display_w) / 2.0 + pan.0;
        let top = (viewport.1 - display_h) / 2.0 + pan.1;
        let fallback_label = label.clone();
        let img_el = match &zoomed.source {
            PreviewImageSource::File(path) => img(path.clone()),
            PreviewImageSource::Data(data) => img(data.image.clone()),
        }
        .size_full()
        .with_fallback(move || {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size_full()
                .text_size(px(14.0))
                .text_color(fallback_color)
                .child(fallback_label.clone())
                .into_any_element()
        })
        .id(id_for("markdown-image-zoom-img".to_string()));
        return div().relative().size_full().overflow_hidden().child(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(display_w))
                .h(px(display_h))
                .child(img_el),
        );
    }
    let img_el = match &zoomed.source {
        PreviewImageSource::File(path) => img(path.clone()),
        PreviewImageSource::Data(data) => img(data.image.clone()),
    }
    .max_w(relative(IMAGE_VIEWER_FIT_FRACTION))
    .max_h(relative(IMAGE_VIEWER_FIT_FRACTION))
    .with_fallback(move || {
        div()
            .flex()
            .items_center()
            .justify_center()
            .size_full()
            .text_size(px(14.0))
            .text_color(fallback_color)
            .child(label.clone())
            .into_any_element()
    })
    .id(id_for("markdown-image-zoom-img".to_string()));
    div()
        .flex()
        .items_center()
        .justify_center()
        .size_full()
        .child(img_el)
}

// ---- math -----------------------------------------------------------------

/// Rendered inline math SVG and the vertical metrics of its layout box.
#[derive(Clone, Debug)]
struct RenderedMath {
    image: Arc<Image>,
    metrics: MathMetrics,
}

/// Pixel metrics of a rendered math SVG box.
#[derive(Clone, Copy, Debug, PartialEq)]
struct MathMetrics {
    /// Total SVG height in CSS pixels (`pt * 96/72`).
    height_px: f32,
    /// Distance from the SVG top to the math baseline in CSS pixels.
    baseline_px: f32,
}

#[derive(Default)]
struct MathCache {
    font: Option<latex_rust::MathFont>,
    images: HashMap<MathCacheKey, Option<Arc<RenderedMath>>>,
}

/// Em size of a rendered math SVG, kept as an exact rational so the cache key
/// can separate body text from heading-scaled expressions without float noise.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct MathFontSize {
    numerator: i64,
    denominator: i64,
}

impl MathFontSize {
    fn new(numerator: i64, denominator: i64) -> Self {
        let (mut n, mut d) = (numerator, denominator);
        if d < 0 {
            n = -n;
            d = -d;
        }
        let mut a = n.unsigned_abs();
        let mut b = d.unsigned_abs();
        while b != 0 {
            let remainder = a % b;
            a = b;
            b = remainder;
        }
        let divisor = a.max(1) as i64;
        Self {
            numerator: n / divisor,
            denominator: d / divisor,
        }
    }

    fn to_dim(self) -> latex_rust::Dim {
        latex_rust::Dim::ratio(self.numerator, self.denominator)
    }
}

/// Math font size for a display/inline expression. Inline math in a heading
/// scales with the heading's pixel size relative to the 14px body text.
fn math_font_size(display: bool, heading_level: Option<u8>) -> MathFontSize {
    if display {
        return MathFontSize::new(15, 1);
    }
    match heading_level {
        Some(level @ 1..=6) => MathFontSize::new(10 * heading_px_value(level), 14),
        _ => MathFontSize::new(10, 1),
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct MathCacheKey {
    latex: String,
    display: bool,
    color: u32,
    font_size: MathFontSize,
}

static MATH_CACHE: OnceLock<Mutex<MathCache>> = OnceLock::new();

fn math_svg_options(
    display: bool,
    color_rgb: u32,
    font_size: MathFontSize,
) -> latex_rust::SvgOptions {
    latex_rust::SvgOptions {
        font_size_pt: font_size.to_dim(),
        color: latex_rust::Color::rgb(
            ((color_rgb >> 16) & 0xff) as u8,
            ((color_rgb >> 8) & 0xff) as u8,
            (color_rgb & 0xff) as u8,
        ),
        display,
    }
}

fn dim_to_f32(dim: &latex_rust::Dim) -> Option<f32> {
    let (numerator, denominator) = dim.as_ratio()?;
    if denominator == 0 {
        return None;
    }
    let value = numerator as f64 / denominator as f64;
    value.is_finite().then_some(value as f32)
}

/// Convert the math layout dimensions (em units at `font_size` pt) to the
/// pixel box that GPUI rasterizes (`1pt = 96/72px`).
fn math_metrics_from_box(
    tree: &latex_rust::MathBox,
    font_size: MathFontSize,
) -> Option<MathMetrics> {
    let em_pt = font_size.numerator as f32 / font_size.denominator as f32;
    let px_per_em = em_pt * 96.0 / 72.0;
    let ascent_em = dim_to_f32(&tree.height)?;
    let depth_em = dim_to_f32(&tree.depth)?;
    let ascent_em = finite_nonnegative(ascent_em);
    let depth_em = finite_nonnegative(depth_em);
    Some(MathMetrics {
        height_px: (ascent_em + depth_em) * px_per_em,
        baseline_px: ascent_em * px_per_em,
    })
}

/// Deepest recursion when normalizing macro arguments that contain LaTeX.
const MAX_MATH_NORMALIZE_DEPTH: usize = 16;

/// A simple user macro definition such as `\newcommand{\R}{\mathbb{R}}` or
/// `\def\pair#1,#2{#1+#2}`. `prefix_delimiter` is the literal text required
/// directly after the macro name before the first parameter.
/// `param_delimiters[i]` is the literal delimiter that terminates parameter
/// `i + 1`; an empty string means an undelimited brace-group or single-token
/// argument.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MathMacroDef {
    prefix_delimiter: String,
    param_delimiters: Vec<String>,
    optional_default: Option<String>,
    body: String,
}

/// A simple environment definition such as
/// `\newenvironment{boxed}[1]{#1}{\ldots}`. Arguments are parsed from the
/// `\begin{name}` invocation with the same rules as [`MathMacroDef`].
#[derive(Clone, Debug, PartialEq, Eq)]
struct MathEnvironmentDef {
    param_delimiters: Vec<String>,
    optional_default: Option<String>,
    begin: String,
    end: String,
}

/// User macros and environments collected from math expressions.
#[derive(Clone, Debug, Default)]
struct MathMacroTable {
    defs: HashMap<String, MathMacroDef>,
    envs: HashMap<String, MathEnvironmentDef>,
}

/// Safety limits for macro expansion; exceeding any limit falls back to code.
const MAX_MATH_MACRO_DEPTH: usize = 16;
const MAX_MATH_MACRO_EXPANSIONS: usize = 512;
const MAX_MATH_MACRO_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_MATH_MACRO_ARG_BYTES: usize = 16 * 1024;
const MAX_MATH_MACRO_TOTAL_ARG_BYTES: usize = 64 * 1024;
const MAX_MATH_ENVIRONMENT_NAME_BYTES: usize = 64;

struct MathMacroBudget {
    expansions: usize,
}

/// Expand simple TeX macro definitions in a standalone math expression.
fn expand_math_macros(input: &str) -> Option<String> {
    let mut table = MathMacroTable::default();
    expand_math_with_table(input, &mut table)
}

/// Sequential document-level expansion so definitions can be shared between
/// inline and display math expressions in the same Markdown document.
fn expand_document_math_macros(blocks: &mut [MdBlock]) {
    let mut table = MathMacroTable::default();
    for block in blocks {
        expand_block_math_macros(block, &mut table);
    }
}

fn expand_block_math_macros(block: &mut MdBlock, table: &mut MathMacroTable) {
    match block {
        MdBlock::Heading { runs, .. }
        | MdBlock::Paragraph(runs)
        | MdBlock::ListItem { runs, .. } => expand_runs_math_macros(runs, table),
        MdBlock::Quote(paragraphs) => {
            for runs in paragraphs {
                expand_runs_math_macros(runs, table);
            }
        }
        MdBlock::Table(rows) => {
            for row in rows {
                for cell in &mut row.cells {
                    expand_runs_math_macros(cell, table);
                }
            }
        }
        MdBlock::Math { latex } => expand_latex_with_table(latex, table),
        MdBlock::CodeBlock { .. } | MdBlock::Rule => {}
    }
}

fn expand_runs_math_macros(runs: &mut [Run], table: &mut MathMacroTable) {
    for run in runs {
        if let Some(math) = &mut run.math {
            expand_latex_with_table(&mut math.latex, table);
        }
    }
}

/// Cheap conservative check for any command that can mutate the macro table.
fn may_define_math_macros(input: &str) -> bool {
    [
        "\\newcommand",
        "\\renewcommand",
        "\\providecommand",
        "\\def",
        "\\gdef",
        "\\edef",
        "\\xdef",
        "\\let",
        "\\newenvironment",
        "\\renewenvironment",
    ]
    .iter()
    .any(|keyword| input.contains(keyword))
}

fn expand_latex_with_table(latex: &mut String, table: &mut MathMacroTable) {
    // Check the comment-stripped text so a definition split by `%` cannot
    // bypass the fast path and mutate `table` before failing.
    let cleaned = strip_math_comments(latex);
    if !may_define_math_macros(&cleaned) {
        // Without a definition command `parse_math_macro_definitions` never
        // mutates the table, so expansion can run without cloning it.
        if let Some(expanded) = expand_cleaned_math_with_table(&cleaned, table) {
            *latex = expanded;
        }
        return;
    }
    // Work on a copy so malformed/unsupported definitions never leave partial
    // macros behind for later expressions.
    let mut trial = table.clone();
    if let Some(expanded) = expand_cleaned_math_with_table(&cleaned, &mut trial) {
        *table = trial;
        *latex = expanded;
    }
}

fn expand_math_with_table(input: &str, table: &mut MathMacroTable) -> Option<String> {
    let cleaned = strip_math_comments(input);
    expand_cleaned_math_with_table(&cleaned, table)
}

fn expand_cleaned_math_with_table(cleaned: &str, table: &mut MathMacroTable) -> Option<String> {
    let body = parse_math_macro_definitions(cleaned, table)?;
    let mut out = String::with_capacity(body.len());
    let mut budget = MathMacroBudget { expansions: 0 };
    expand_math_segment(&body, table, 0, &mut out, &mut budget)?;
    Some(out)
}

/// Remove TeX `%` comments while preserving escaped `\%` and `\\`.
fn strip_math_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        if ch == '\\' {
            out.push('\\');
            i += 1;
            if i < input.len() {
                let Some(next) = input[i..].chars().next() else {
                    break;
                };
                out.push(next);
                i += next.len_utf8();
            }
            continue;
        }
        if ch == '%' {
            while i < input.len() && input.as_bytes()[i] != b'\n' {
                i += 1;
            }
            if i < input.len() {
                i += 1;
            }
            continue;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn math_control_word_end(input: &str, start: usize) -> usize {
    let mut end = start + 1;
    let bytes = input.as_bytes();
    while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
        end += 1;
    }
    end
}

fn parse_math_macro_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let name = trimmed.strip_prefix('\\')?;
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    Some(name.to_string())
}

fn validate_math_macro_body(body: &str, params: usize) -> bool {
    let mut i = 0;
    while i < body.len() {
        let Some(ch) = body[i..].chars().next() else {
            return false;
        };
        if ch == '\\' {
            i += 1;
            if i < body.len() {
                let Some(next) = body[i..].chars().next() else {
                    return false;
                };
                i += next.len_utf8();
            }
            continue;
        }
        if ch == '#' {
            i += 1;
            let Some(next) = body[i..].chars().next() else {
                return false;
            };
            if next == '#' {
                i += 1;
                continue;
            }
            let Some(digit) = next.to_digit(10) else {
                return false;
            };
            if digit == 0 || digit as usize > params {
                return false;
            }
            i += next.len_utf8();
            continue;
        }
        i += ch.len_utf8();
    }
    true
}

fn parse_math_macro_definitions(input: &str, table: &mut MathMacroTable) -> Option<String> {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        if ch != '\\' {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if i + 1 >= input.len() {
            out.push('\\');
            i += 1;
            continue;
        }
        let Some(next) = input[i + 1..].chars().next() else {
            break;
        };
        if !next.is_ascii_alphabetic() {
            out.push('\\');
            out.push(next);
            i += 1 + next.len_utf8();
            continue;
        }
        let end = math_control_word_end(input, i);
        let name = &input[i + 1..end];
        match name {
            "newcommand" | "renewcommand" | "providecommand" => {
                i = parse_math_command_definition(input, end, name, table)?;
            }
            "def" | "gdef" => {
                i = parse_math_def_definition(input, end, table, false)?;
            }
            "edef" | "xdef" => {
                // `\edef`/`\xdef` expand the replacement text immediately
                // with the macros known at this point; unsupported or
                // recursive expansion falls back to code display.
                i = parse_math_def_definition(input, end, table, true)?;
            }
            "let" => {
                i = parse_math_let_definition(input, end, table)?;
            }
            "newenvironment" | "renewenvironment" => {
                i = parse_math_environment_definition(input, end, table)?;
            }
            _ => {
                out.push_str(&input[i..end]);
                i = end;
            }
        }
    }
    Some(out)
}

fn parse_math_command_definition(
    input: &str,
    after_command: usize,
    command: &str,
    table: &mut MathMacroTable,
) -> Option<usize> {
    let mut j = skip_ascii_whitespace(input, after_command);
    if input[j..].starts_with('*') {
        j = skip_ascii_whitespace(input, j + 1);
    }
    let (name, j) = if input[j..].starts_with('{') {
        let close = find_matching_math_group(input, j)?;
        let name = parse_math_macro_name(&input[j + 1..close])?;
        (name, close + 1)
    } else if input[j..].starts_with('\\') {
        let next = input[j + 1..].chars().next()?;
        if !next.is_ascii_alphabetic() {
            return None;
        }
        let end = math_control_word_end(input, j);
        (input[j + 1..end].to_string(), end)
    } else {
        return None;
    };
    let (params, optional_default, j) = parse_math_definition_arg_spec(input, j)?;
    if !input[j..].starts_with('{') {
        return None;
    }
    let close = find_matching_math_group(input, j)?;
    let body = input[j + 1..close].to_string();
    if !validate_math_macro_body(&body, params) {
        return None;
    }
    let def = MathMacroDef {
        prefix_delimiter: String::new(),
        param_delimiters: vec![String::new(); params],
        optional_default,
        body,
    };
    if command == "providecommand" {
        table.defs.entry(name).or_insert(def);
    } else {
        table.defs.insert(name, def);
    }
    Some(close + 1)
}

/// Parse the optional `[n]` / `[n][default]` argument specification shared by
/// `\newcommand`-family commands and `\newenvironment`.
fn parse_math_definition_arg_spec(input: &str, j: usize) -> Option<(usize, Option<String>, usize)> {
    let mut j = skip_ascii_whitespace(input, j);
    let mut params = 0usize;
    if input[j..].starts_with('[') {
        let close_rel = input[j + 1..].find(']')?;
        let close = j + 1 + close_rel;
        let raw = input[j + 1..close].trim();
        if raw.is_empty() || raw.len() > 1 || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        params = raw.parse().ok()?;
        j = skip_ascii_whitespace(input, close + 1);
    }
    let mut optional_default = None;
    if input[j..].starts_with('[') {
        // A default is only valid after a positive parameter count.
        if params == 0 {
            return None;
        }
        let close = find_closing_math_bracket(input, j)?;
        let default = input[j + 1..close].to_string();
        if default.len() > MAX_MATH_MACRO_ARG_BYTES {
            return None;
        }
        optional_default = Some(default);
        j = skip_ascii_whitespace(input, close + 1);
    }
    Some((params, optional_default, skip_ascii_whitespace(input, j)))
}

/// Parse a control word (`\name`) starting at `start`.
fn parse_math_control_word_at(input: &str, start: usize) -> Option<(String, usize)> {
    if !input[start..].starts_with('\\') {
        return None;
    }
    let first = input[start + 1..].chars().next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let end = math_control_word_end(input, start);
    Some((input[start + 1..end].to_string(), end))
}

/// Parse `\let\alias=\target` / `\let\alias\target`. A control-word target
/// copies its definition when defined, otherwise the alias expands to the
/// target command name (unknown macros stay untouched later). A control
/// symbol target (`\%`, `\\`, ...) or a single-character target after `=`
/// (`\let\plus=+`) becomes a literal alias; anything else falls back.
fn parse_math_let_definition(
    input: &str,
    after_command: usize,
    table: &mut MathMacroTable,
) -> Option<usize> {
    let mut j = skip_ascii_whitespace(input, after_command);
    let (alias, alias_end) = parse_math_control_word_at(input, j)?;
    j = skip_ascii_whitespace(input, alias_end);
    let has_equals = input[j..].starts_with('=');
    if has_equals {
        j = skip_ascii_whitespace(input, j + 1);
    }
    let literal_def = |body: String| MathMacroDef {
        prefix_delimiter: String::new(),
        param_delimiters: Vec::new(),
        optional_default: None,
        body,
    };
    let (def, target_end) = if let Some((target, target_end)) = parse_math_control_word_at(input, j)
    {
        let def = match table.defs.get(&target) {
            Some(existing) => existing.clone(),
            None => literal_def(format!("\\{target}")),
        };
        (def, target_end)
    } else if input[j..].starts_with('\\') {
        let symbol = input[j + 1..].chars().next()?;
        if symbol.is_ascii_alphabetic() || symbol.is_whitespace() {
            return None;
        }
        let target_end = j + 1 + symbol.len_utf8();
        (literal_def(input[j..target_end].to_string()), target_end)
    } else if has_equals {
        let target = input[j..].chars().next()?;
        if target.is_whitespace() || matches!(target, '{' | '}' | '#' | '&' | '=' | '\\') {
            return None;
        }
        let target_end = j + target.len_utf8();
        (literal_def(target.to_string()), target_end)
    } else {
        return None;
    };
    table.defs.insert(alias, def);
    Some(skip_ascii_whitespace(input, target_end))
}

fn parse_math_environment_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.len() > MAX_MATH_ENVIRONMENT_NAME_BYTES
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'*' | b'-' | b'_' | b'.' | b':'))
    {
        return None;
    }
    Some(name.to_string())
}

/// Parse `\newenvironment{name}[n][default]{begin}{end}` and its
/// `\renewenvironment` form (which overwrites an existing environment, or
/// defines it when absent). Arguments are accepted from `\begin{name}` like
/// `\newcommand`; the end body takes no parameters (LaTeX also forbids using
/// them there).
fn parse_math_environment_definition(
    input: &str,
    after_command: usize,
    table: &mut MathMacroTable,
) -> Option<usize> {
    let j = skip_ascii_whitespace(input, after_command);
    if !input[j..].starts_with('{') {
        return None;
    }
    let close = find_matching_math_group(input, j)?;
    let name = parse_math_environment_name(&input[j + 1..close])?;
    let (params, optional_default, mut j) = parse_math_definition_arg_spec(input, close + 1)?;
    if !input[j..].starts_with('{') {
        return None;
    }
    let begin_close = find_matching_math_group(input, j)?;
    let begin = input[j + 1..begin_close].to_string();
    if !validate_math_macro_body(&begin, params) {
        return None;
    }
    j = skip_ascii_whitespace(input, begin_close + 1);
    if !input[j..].starts_with('{') {
        return None;
    }
    let end_close = find_matching_math_group(input, j)?;
    let end = input[j + 1..end_close].to_string();
    if !validate_math_macro_body(&end, 0) {
        return None;
    }
    table.envs.insert(
        name,
        MathEnvironmentDef {
            param_delimiters: vec![String::new(); params],
            optional_default,
            begin,
            end,
        },
    );
    Some(end_close + 1)
}

/// Delimiters may contain plain characters and control symbols such as `\,`;
/// brace characters, parameter markers, control words, and blank control
/// symbols are rejected so the caller falls back to code.
fn validate_math_macro_delimiter(delimiter: &str) -> bool {
    if delimiter.len() > MAX_MATH_MACRO_ARG_BYTES {
        return false;
    }
    let mut chars = delimiter.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let Some(symbol) = chars.next() else {
                    return false;
                };
                if symbol.is_ascii_alphabetic() || symbol.is_whitespace() {
                    return false;
                }
            }
            '{' | '}' | '#' => return false,
            _ => {}
        }
    }
    true
}

fn parse_math_def_definition(
    input: &str,
    after_command: usize,
    table: &mut MathMacroTable,
    expand_body: bool,
) -> Option<usize> {
    let j = skip_ascii_whitespace(input, after_command);
    if !input[j..].starts_with('\\') {
        return None;
    }
    let first = input[j + 1..].chars().next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let name_end = math_control_word_end(input, j);
    let name = input[j + 1..name_end].to_string();
    // TeX ignores spaces after the control word before the parameter text.
    let mut cursor = skip_ascii_whitespace(input, name_end);
    let mut prefix_delimiter = String::new();
    let mut param_delimiters: Vec<String> = Vec::new();
    let mut delimiter = String::new();
    let body_start = loop {
        let ch = input[cursor..].chars().next()?;
        match ch {
            '{' => {
                if let Some(last) = param_delimiters.last_mut() {
                    *last = delimiter;
                } else {
                    prefix_delimiter = delimiter;
                }
                break cursor;
            }
            '}' => return None,
            '#' => {
                let digit_ch = input[cursor + 1..].chars().next()?;
                let digit = digit_ch.to_digit(10)?;
                if digit == 0 || digit as usize != param_delimiters.len() + 1 {
                    return None;
                }
                if let Some(previous) = param_delimiters.last_mut() {
                    *previous = delimiter;
                } else {
                    prefix_delimiter = delimiter;
                }
                delimiter = String::new();
                param_delimiters.push(String::new());
                cursor += 1 + digit_ch.len_utf8();
            }
            '\\' => {
                // Only a control symbol (`\,`, `\{`, ...) may appear in
                // parameter text; control words fall back to code.
                let symbol = input[cursor + 1..].chars().next()?;
                if symbol.is_ascii_alphabetic() || symbol.is_whitespace() {
                    return None;
                }
                if delimiter.len().saturating_add(1 + symbol.len_utf8()) > MAX_MATH_MACRO_ARG_BYTES
                {
                    return None;
                }
                delimiter.push('\\');
                delimiter.push(symbol);
                cursor += 1 + symbol.len_utf8();
            }
            _ => {
                if delimiter.len().saturating_add(ch.len_utf8()) > MAX_MATH_MACRO_ARG_BYTES {
                    return None;
                }
                delimiter.push(ch);
                cursor += ch.len_utf8();
            }
        }
    };
    if !validate_math_macro_delimiter(&prefix_delimiter)
        || !param_delimiters
            .iter()
            .all(|delimiter| validate_math_macro_delimiter(delimiter))
    {
        return None;
    }
    let close = find_matching_math_group(input, body_start)?;
    let mut body = input[body_start + 1..close].to_string();
    if !validate_math_macro_body(&body, param_delimiters.len()) {
        return None;
    }
    if expand_body {
        let mut expanded = String::with_capacity(body.len());
        let mut budget = MathMacroBudget { expansions: 0 };
        expand_math_segment(&body, table, 0, &mut expanded, &mut budget)?;
        if !validate_math_macro_body(&expanded, param_delimiters.len()) {
            return None;
        }
        body = expanded;
    }
    table.defs.insert(
        name,
        MathMacroDef {
            prefix_delimiter,
            param_delimiters,
            optional_default: None,
            body,
        },
    );
    Some(close + 1)
}

/// Scan a delimited macro argument starting at `start`. The argument ends at
/// the first literal `delimiter` outside brace groups, and the delimiter is
/// consumed. Escaped tokens and nested brace groups are skipped as units.
/// Unterminated arguments, unbalanced closing braces, and oversized arguments
/// are rejected.
fn scan_delimited_math_arg(input: &str, start: usize, delimiter: &str) -> Option<(usize, usize)> {
    let mut cursor = start;
    let mut depth = 0usize;
    while cursor < input.len() {
        if depth == 0 && input[cursor..].starts_with(delimiter) {
            return Some((cursor, cursor + delimiter.len()));
        }
        if cursor.saturating_sub(start) > MAX_MATH_MACRO_ARG_BYTES {
            return None;
        }
        let ch = input[cursor..].chars().next()?;
        match ch {
            '\\' => {
                let token_start = cursor;
                cursor += 1;
                if let Some(next) = input[cursor..].chars().next() {
                    if next.is_ascii_alphabetic() {
                        cursor = math_control_word_end(input, token_start);
                    } else {
                        cursor += next.len_utf8();
                    }
                }
            }
            '{' => {
                depth += 1;
                cursor += 1;
            }
            '}' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                cursor += 1;
            }
            _ => cursor += ch.len_utf8(),
        }
    }
    None
}

fn expand_math_segment(
    input: &str,
    table: &MathMacroTable,
    depth: usize,
    out: &mut String,
    budget: &mut MathMacroBudget,
) -> Option<()> {
    if depth >= MAX_MATH_MACRO_DEPTH {
        return None;
    }
    let mut i = 0;
    while i < input.len() {
        let ch = input[i..].chars().next()?;
        if ch != '\\' {
            macro_push(out, ch.encode_utf8(&mut [0u8; 4]))?;
            i += ch.len_utf8();
            continue;
        }
        if i + 1 >= input.len() {
            macro_push(out, "\\")?;
            i += 1;
            continue;
        }
        let next = input[i + 1..].chars().next()?;
        if !next.is_ascii_alphabetic() {
            let end = i + 1 + next.len_utf8();
            macro_push(out, &input[i..end])?;
            i = end;
            continue;
        }
        let end = math_control_word_end(input, i);
        let name = &input[i + 1..end];
        if name == "begin" {
            match expand_math_environment(input, end, table, depth, out, budget) {
                Ok(Some(next_index)) => {
                    i = next_index;
                    continue;
                }
                Ok(None) => {}
                Err(()) => return None,
            }
        }
        if name == "end"
            && let Some((env_name, _)) = parse_math_environment_name_group(input, end)
            && table.envs.contains_key(env_name)
        {
            // A registered environment end without its begin is malformed.
            return None;
        }
        let Some(def) = table.defs.get(name) else {
            macro_push(out, &input[i..end])?;
            i = end;
            continue;
        };
        budget.expansions += 1;
        if budget.expansions > MAX_MATH_MACRO_EXPANSIONS {
            return None;
        }
        let (args, cursor) = parse_math_macro_args(
            input,
            end,
            &def.prefix_delimiter,
            &def.param_delimiters,
            def.optional_default.as_deref(),
        )?;
        let substituted =
            substitute_math_macro_body(&def.body, &args, MAX_MATH_MACRO_OUTPUT_BYTES)?;
        expand_math_segment(&substituted, table, depth + 1, out, budget)?;
        i = cursor;
    }
    Some(())
}

/// Parse arguments for a macro or environment invocation starting at `cursor`.
/// Returns the collected arguments and the index after the consumed input.
fn parse_math_macro_args(
    input: &str,
    mut cursor: usize,
    prefix_delimiter: &str,
    param_delimiters: &[String],
    optional_default: Option<&str>,
) -> Option<(Vec<String>, usize)> {
    if !prefix_delimiter.is_empty() {
        let prefix_start = skip_ascii_whitespace(input, cursor);
        if !input[prefix_start..].starts_with(prefix_delimiter) {
            return None;
        }
        cursor = prefix_start + prefix_delimiter.len();
    }
    let mut args = Vec::with_capacity(param_delimiters.len());
    let mut total_arg_bytes = 0usize;
    let first_mandatory = if let Some(default) = optional_default {
        let opt_start = skip_ascii_whitespace(input, cursor);
        let arg = if input[opt_start..].starts_with('[') {
            let close = find_closing_math_bracket(input, opt_start)?;
            cursor = close + 1;
            &input[opt_start + 1..close]
        } else {
            default
        };
        if arg.len() > MAX_MATH_MACRO_ARG_BYTES {
            return None;
        }
        total_arg_bytes = total_arg_bytes.saturating_add(arg.len());
        if total_arg_bytes > MAX_MATH_MACRO_TOTAL_ARG_BYTES {
            return None;
        }
        args.push(arg.to_string());
        1
    } else {
        0
    };
    for delimiter in param_delimiters.iter().skip(first_mandatory) {
        cursor = skip_ascii_whitespace(input, cursor);
        if cursor >= input.len() {
            return None;
        }
        let (arg_start, arg_end, next_cursor) = if delimiter.is_empty() {
            let byte = input.as_bytes()[cursor];
            if byte == b'{' {
                let close = find_matching_math_group(input, cursor)?;
                (cursor + 1, close, close + 1)
            } else if byte == b'\\' {
                let next = input[cursor + 1..].chars().next()?;
                if next.is_ascii_alphabetic() {
                    let token_end = math_control_word_end(input, cursor);
                    (cursor, token_end, token_end)
                } else {
                    let token_end = cursor + 1 + next.len_utf8();
                    (cursor, token_end, token_end)
                }
            } else {
                let arg = input[cursor..].chars().next()?;
                if arg == '}' || arg.is_whitespace() {
                    return None;
                }
                let token_end = cursor + arg.len_utf8();
                (cursor, token_end, token_end)
            }
        } else {
            let (arg_end, next_cursor) = scan_delimited_math_arg(input, cursor, delimiter)?;
            (cursor, arg_end, next_cursor)
        };
        let arg = &input[arg_start..arg_end];
        if arg.len() > MAX_MATH_MACRO_ARG_BYTES {
            return None;
        }
        total_arg_bytes = total_arg_bytes.saturating_add(arg.len());
        if total_arg_bytes > MAX_MATH_MACRO_TOTAL_ARG_BYTES {
            return None;
        }
        args.push(arg.to_string());
        cursor = next_cursor;
    }
    Some((args, cursor))
}

/// Expand `\begin{name}...\end{name}` for a registered environment. Returns
/// `Ok(None)` when the environment is not defined (normal command handling),
/// `Err(())` for malformed or unterminated environments so the caller falls
/// back to code.
fn expand_math_environment(
    input: &str,
    after_begin: usize,
    table: &MathMacroTable,
    depth: usize,
    out: &mut String,
    budget: &mut MathMacroBudget,
) -> Result<Option<usize>, ()> {
    let brace = skip_ascii_whitespace(input, after_begin);
    if !input[brace..].starts_with('{') {
        return Ok(None);
    }
    let Some(close) = find_matching_math_group(input, brace) else {
        return Ok(None);
    };
    let env_name = input[brace + 1..close].trim();
    let Some(env) = table.envs.get(env_name) else {
        return Ok(None);
    };
    budget.expansions += 1;
    if budget.expansions > MAX_MATH_MACRO_EXPANSIONS {
        return Err(());
    }
    let (args, cursor) = parse_math_macro_args(
        input,
        close + 1,
        "",
        &env.param_delimiters,
        env.optional_default.as_deref(),
    )
    .ok_or(())?;
    let (content_end, next_index) =
        find_matching_math_environment_end(input, cursor, env_name).ok_or(())?;
    let begin =
        substitute_math_macro_body(&env.begin, &args, MAX_MATH_MACRO_OUTPUT_BYTES).ok_or(())?;
    expand_math_segment(&begin, table, depth + 1, out, budget).ok_or(())?;
    expand_math_segment(&input[cursor..content_end], table, depth, out, budget).ok_or(())?;
    let end = substitute_math_macro_body(&env.end, &[], MAX_MATH_MACRO_OUTPUT_BYTES).ok_or(())?;
    expand_math_segment(&end, table, depth + 1, out, budget).ok_or(())?;
    Ok(Some(next_index))
}

/// Parse `{name}` after `\begin` / `\end`, returning the trimmed name and the
/// index after the closing brace.
fn parse_math_environment_name_group(input: &str, after_command: usize) -> Option<(&str, usize)> {
    let brace = skip_ascii_whitespace(input, after_command);
    if !input[brace..].starts_with('{') {
        return None;
    }
    let close = find_matching_math_group(input, brace)?;
    Some((input[brace + 1..close].trim(), close + 1))
}

/// Find the matching `\end{name}` for a `\begin{name}` whose content starts at
/// `start`. Nested environments with the same name are tracked; other
/// environments are ignored. Returns the offset of the matching `\end` and
/// the index after its `{name}` group.
fn find_matching_math_environment_end(
    input: &str,
    start: usize,
    name: &str,
) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut i = start;
    while i < input.len() {
        let ch = input[i..].chars().next()?;
        if ch != '\\' {
            i += ch.len_utf8();
            continue;
        }
        if i + 1 >= input.len() {
            return None;
        }
        let next = input[i + 1..].chars().next()?;
        if !next.is_ascii_alphabetic() {
            i += 1 + next.len_utf8();
            continue;
        }
        let end = math_control_word_end(input, i);
        let command = &input[i + 1..end];
        if (command == "begin" || command == "end")
            && let Some((env_name, after_group)) = parse_math_environment_name_group(input, end)
            && env_name == name
        {
            if command == "begin" {
                depth += 1;
            } else if depth == 0 {
                return Some((i, after_group));
            } else {
                depth -= 1;
            }
            i = after_group;
            continue;
        }
        i = end;
    }
    None
}

fn substitute_math_macro_body(body: &str, args: &[String], max_bytes: usize) -> Option<String> {
    let mut out = String::with_capacity(body.len().min(max_bytes));
    let mut i = 0;
    while i < body.len() {
        let ch = body[i..].chars().next()?;
        if ch == '\\' {
            let start = i;
            i += 1;
            if i < body.len() {
                let next = body[i..].chars().next()?;
                i += next.len_utf8();
            }
            macro_push_limited(&mut out, &body[start..i], max_bytes)?;
            continue;
        }
        if ch == '#' {
            i += 1;
            let next = body[i..].chars().next()?;
            if next == '#' {
                macro_push_limited(&mut out, "#", max_bytes)?;
                i += 1;
                continue;
            }
            let digit = next.to_digit(10)?;
            if digit == 0 || digit as usize > args.len() {
                return None;
            }
            macro_push_limited(&mut out, &args[digit as usize - 1], max_bytes)?;
            i += next.len_utf8();
            continue;
        }
        macro_push_limited(&mut out, ch.encode_utf8(&mut [0u8; 4]), max_bytes)?;
        i += ch.len_utf8();
    }
    Some(out)
}

fn macro_push(out: &mut String, text: &str) -> Option<()> {
    macro_push_limited(out, text, MAX_MATH_MACRO_OUTPUT_BYTES)
}

fn macro_push_limited(out: &mut String, text: &str, max_bytes: usize) -> Option<()> {
    if out.len().saturating_add(text.len()) > max_bytes {
        return None;
    }
    out.push_str(text);
    Some(())
}

/// Normalize common TeX/KaTeX constructs that `latex-rust` does not parse.
///
/// Rewrites are limited to aliases and syntax that preserve mathematical
/// meaning; commands `latex-rust` already supports are left untouched. Unknown
/// or malformed input is passed through so the caller can fall back to code.
fn normalize_math_latex(latex: &str) -> String {
    normalize_math_latex_with_depth(latex, 0)
}

fn normalize_math_latex_with_depth(input: &str, depth: usize) -> String {
    if depth >= MAX_MATH_NORMALIZE_DEPTH {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < input.len() {
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        if ch == '\\' {
            if i + 1 >= bytes.len() {
                out.push('\\');
                i += 1;
                continue;
            }
            let Some(next) = input[i + 1..].chars().next() else {
                break;
            };
            if next.is_ascii_alphabetic() {
                let mut end = i + 1 + next.len_utf8();
                while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                    end += 1;
                }
                let name = &input[i + 1..end];
                match name {
                    "begin" | "end" => {
                        if let Some((rewritten, next_index)) =
                            rewrite_math_environment(input, name, end)
                        {
                            out.push_str(&rewritten);
                            i = next_index;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                    "operatorname" => {
                        let mut j = end;
                        let after_command = skip_ascii_whitespace(input, j);
                        if input[after_command..].starts_with('*') {
                            out.push_str(&input[j..after_command]);
                            j = after_command + 1;
                        }
                        out.push_str("\\operatorname");
                        let arg_start = skip_ascii_whitespace(input, j);
                        if input[arg_start..].starts_with('{')
                            && let Some(close) = find_matching_math_group(input, arg_start)
                        {
                            out.push_str(&input[j..arg_start]);
                            out.push('{');
                            out.push_str(&normalize_operator_name(&input[arg_start + 1..close]));
                            out.push('}');
                            i = close + 1;
                        } else {
                            i = j;
                        }
                    }
                    "pmod" | "pod" => {
                        if let Some((rewritten, next_index)) =
                            rewrite_math_mod_reference(input, end, name, depth)
                        {
                            out.push_str(&rewritten);
                            i = next_index;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                    "textcolor" | "color" => {
                        if let Some((rewritten, next_index)) =
                            rewrite_math_css_color(input, end, name)
                        {
                            out.push_str(&rewritten);
                            i = next_index;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                    "textnormal" | "textup" | "textmd" => {
                        out.push_str("\\text");
                        i = push_raw_math_group_if_follows(input, end, &mut out).unwrap_or(end);
                    }
                    "href" => {
                        if let Some((rewritten, next_index)) = rewrite_math_href(input, end, depth)
                        {
                            out.push_str(&rewritten);
                            i = next_index;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                    "url" => {
                        let group_start = skip_ascii_whitespace(input, end);
                        if input[group_start..].starts_with('{')
                            && let Some(close) = find_matching_math_group(input, group_start)
                            && !input[group_start + 1..close].trim().is_empty()
                        {
                            out.push_str("\\text{");
                            out.push_str(&escape_math_text_identifier(
                                &input[group_start + 1..close],
                            ));
                            out.push('}');
                            i = close + 1;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                    "eqref" => {
                        let group_start = skip_ascii_whitespace(input, end);
                        if input[group_start..].starts_with('{')
                            && let Some(close) = find_matching_math_group(input, group_start)
                            && !input[group_start + 1..close].trim().is_empty()
                        {
                            out.push_str("(\\text{");
                            out.push_str(&escape_math_text_identifier(
                                &input[group_start + 1..close],
                            ));
                            out.push_str("})");
                            i = close + 1;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                    "overparen" | "wideparen" | "underparen" => {
                        let group_start = skip_ascii_whitespace(input, end);
                        if input[group_start..].starts_with('{')
                            && let Some(close) = find_matching_math_group(input, group_start)
                        {
                            let inner = normalize_math_latex_with_depth(
                                &input[group_start + 1..close],
                                depth + 1,
                            );
                            if name == "underparen" {
                                out.push_str("\\underset{\\smile}{");
                            } else {
                                out.push_str("\\overset{\\frown}{");
                            }
                            out.push_str(&inner);
                            out.push('}');
                            i = close + 1;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                    "overbracket" | "underbracket" => {
                        let mut j = end;
                        for _ in 0..2 {
                            let opt_start = skip_ascii_whitespace(input, j);
                            if input[opt_start..].starts_with('[')
                                && let Some(close) = find_closing_math_bracket(input, opt_start)
                            {
                                j = close + 1;
                            } else {
                                break;
                            }
                        }
                        let group_start = skip_ascii_whitespace(input, j);
                        if input[group_start..].starts_with('{')
                            && let Some(close) = find_matching_math_group(input, group_start)
                        {
                            let inner = normalize_math_latex_with_depth(
                                &input[group_start + 1..close],
                                depth + 1,
                            );
                            if name == "underbracket" {
                                out.push_str("\\underbrace{");
                            } else {
                                out.push_str("\\overbrace{");
                            }
                            out.push_str(&inner);
                            out.push('}');
                            i = close + 1;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                    "smash" => {
                        let mut j = end;
                        if input[j..].starts_with('[')
                            && let Some(close) = input[j + 1..].find(']').map(|k| j + 1 + k)
                        {
                            let option = &input[j + 1..close];
                            if !option.is_empty()
                                && option.len() <= 2
                                && option.chars().all(|c| c.is_ascii_alphabetic())
                            {
                                j = close + 1;
                            }
                        }
                        i = j;
                    }
                    "text" => {
                        if let Some((rewritten, next_index)) =
                            rewrite_math_text_group(input, end, depth)
                        {
                            out.push_str(&rewritten);
                            i = next_index;
                        } else {
                            // Groups without top-level `$...$` are copied raw.
                            // Nested normalization commands (for example
                            // `\textcolor{teal}{x}` or `\pmod n` inside
                            // `\text{...}`) are intentionally left untouched.
                            out.push_str(&input[i..end]);
                            i = push_raw_math_group_if_follows(input, end, &mut out).unwrap_or(end);
                        }
                    }
                    "mbox" | "label" | "ref" | "tag" | "intertext" | "hspace" | "rule" => {
                        out.push_str(&input[i..end]);
                        i = push_raw_math_group_if_follows(input, end, &mut out).unwrap_or(end);
                    }
                    _ => {
                        if let Some(base) = math_xarrow_base(name) {
                            if let Some((rewritten, next_index)) =
                                rewrite_math_xarrow(input, end, base, depth)
                            {
                                out.push_str(&rewritten);
                                i = next_index;
                            } else {
                                out.push_str(&input[i..end]);
                                i = end;
                            }
                        } else if let Some(replacement) = simple_math_command_replacement(name) {
                            out.push_str(replacement);
                            i = end;
                        } else {
                            out.push_str(&input[i..end]);
                            i = end;
                        }
                    }
                }
                continue;
            }
            let next_end = i + 1 + next.len_utf8();
            if next == '\\' {
                out.push_str("\\\\");
                i = next_end;
                if input[i..].starts_with('*') {
                    i += 1;
                }
                if input[i..].starts_with('[')
                    && let Some(next_index) = math_dimension_bracket_end(input, i)
                {
                    i = next_index;
                }
            } else {
                out.push('\\');
                out.push(next);
                i = next_end;
            }
            continue;
        }
        if ch == '~' {
            out.push_str("\\ ");
            i += 1;
            continue;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Rewrite `\pmod`/`\pod` arguments that are either a `{...}` group or a
/// single unbraced TeX token (for example `\pmod n` or `\pmod \alpha`).
/// Missing, empty, malformed, or unterminated arguments return `None` so the
/// original input is left to the renderer and falls back to code display.
fn rewrite_math_mod_reference(
    input: &str,
    after_command: usize,
    name: &str,
    depth: usize,
) -> Option<(String, usize)> {
    let arg_start = skip_ascii_whitespace(input, after_command);
    let (raw_arg, next_index) = if input[arg_start..].starts_with('{') {
        let close = find_matching_math_group(input, arg_start)?;
        (&input[arg_start + 1..close], close + 1)
    } else {
        let arg_end = single_math_token_end(input, arg_start)?;
        (&input[arg_start..arg_end], arg_end)
    };
    if raw_arg.trim().is_empty() {
        return None;
    }
    let inner = normalize_math_latex_with_depth(raw_arg, depth + 1);
    let mut out = String::new();
    if name == "pmod" {
        out.push_str("\\quad(\\operatorname{mod}\\ {");
    } else {
        out.push_str("\\quad({");
    }
    out.push_str(&inner);
    out.push_str("})");
    Some((out, next_index))
}

/// End of one unbraced TeX argument token: a control sequence or a single
/// alphanumeric character. Structural tokens are rejected so malformed input
/// falls back instead of consuming surrounding syntax.
fn single_math_token_end(input: &str, start: usize) -> Option<usize> {
    let ch = input[start..].chars().next()?;
    if ch == '\\' {
        let next = input[start + 1..].chars().next()?;
        if next.is_ascii_alphabetic() {
            let bytes = input.as_bytes();
            let mut end = start + 1 + next.len_utf8();
            while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                end += 1;
            }
            return Some(end);
        }
        if next.is_ascii_whitespace() || matches!(next, '\\' | '{' | '}') {
            return None;
        }
        return Some(start + 1 + next.len_utf8());
    }
    ch.is_alphanumeric().then_some(start + ch.len_utf8())
}

/// Rewrite inline `$...$` inside a `\text{...}` group into adjacent
/// `\text{...}` and math groups. Nested or unbalanced forms return `None` so
/// the original group stays untouched for the safe fallback path. Text parts
/// are kept raw; commands inside `\text{...}` (for example `\textcolor` or
/// `\pmod`) are not normalized.
fn rewrite_math_text_group(
    input: &str,
    after_command: usize,
    depth: usize,
) -> Option<(String, usize)> {
    let group_start = skip_ascii_whitespace(input, after_command);
    if !input[group_start..].starts_with('{') {
        return None;
    }
    let close = find_matching_math_group(input, group_start)?;
    let content = &input[group_start + 1..close];
    let parts = split_math_text_inline_math(content)?;
    let mut out = String::new();
    for (is_math, part) in parts {
        if is_math {
            let normalized = normalize_math_latex_with_depth(part, depth + 1);
            if normalized.trim().is_empty() {
                return None;
            }
            out.push('{');
            out.push_str(&normalized);
            out.push('}');
        } else {
            out.push_str("\\text{");
            out.push_str(part);
            out.push('}');
        }
    }
    Some((out, close + 1))
}

fn split_math_text_inline_math(content: &str) -> Option<Vec<(bool, &str)>> {
    let mut parts = Vec::new();
    let mut text_start = 0usize;
    let mut i = 0usize;
    let mut brace_depth = 0usize;
    let mut changed = false;
    while i < content.len() {
        let ch = content[i..].chars().next()?;
        if ch == '\\' {
            i += 1;
            if i < content.len() {
                let next = content[i..].chars().next()?;
                i += next.len_utf8();
            }
            continue;
        }
        match ch {
            '{' => {
                brace_depth += 1;
                i += 1;
            }
            '}' => {
                brace_depth = brace_depth.checked_sub(1)?;
                i += 1;
            }
            '$' if brace_depth == 0 => {
                if content[i + 1..].starts_with('$') {
                    return None;
                }
                let math_start = i + 1;
                let math_end = find_math_text_math_close(content, math_start)?;
                let text = &content[text_start..i];
                if !text.is_empty() {
                    parts.push((false, text));
                }
                let math = &content[math_start..math_end];
                if math.trim().is_empty() {
                    return None;
                }
                parts.push((true, math));
                i = math_end + 1;
                text_start = i;
                changed = true;
                if content[i..].starts_with('$') {
                    return None;
                }
            }
            '$' => return None,
            _ => i += ch.len_utf8(),
        }
    }
    if !changed {
        return None;
    }
    if text_start < content.len() {
        parts.push((false, &content[text_start..]));
    }
    Some(parts)
}

fn find_math_text_math_close(content: &str, start: usize) -> Option<usize> {
    let mut i = start;
    while i < content.len() {
        let ch = content[i..].chars().next()?;
        if ch == '\\' {
            i += 1;
            if i < content.len() {
                let next = content[i..].chars().next()?;
                i += next.len_utf8();
            }
            continue;
        }
        if ch == '$' {
            if content[i + 1..].starts_with('$') {
                return None;
            }
            return Some(i);
        }
        i += ch.len_utf8();
    }
    None
}

/// Rewrite a CSS named color in `\textcolor{...}` / `\color{...}` into the
/// `[HTML]` model understood by `latex-rust`. Built-in LaTeX base colors and
/// dvipsnames are resolved first with their case-sensitive names, so existing
/// meanings are never changed; only then are CSS names matched
/// ASCII-case-insensitively.
fn rewrite_math_css_color(
    input: &str,
    after_command: usize,
    command: &str,
) -> Option<(String, usize)> {
    let mut j = after_command;
    let option_start = skip_ascii_whitespace(input, j);
    if input[option_start..].starts_with('[') {
        let option_close = find_closing_math_bracket(input, option_start)?;
        if input[option_start + 1..option_close].trim() != "named" {
            return None;
        }
        j = option_close + 1;
    }
    let group_start = skip_ascii_whitespace(input, j);
    if !input[group_start..].starts_with('{') {
        return None;
    }
    let group_close = find_matching_math_group(input, group_start)?;
    let name = input[group_start + 1..group_close].trim();
    if name.is_empty() || latex_rust::named_color(name).is_ok() {
        return None;
    }
    let rgb = css_named_color(name)?;
    Some((format!("\\{command}[HTML]{{{rgb:06x}}}"), group_close + 1))
}

const CSS_NAMED_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];
fn css_named_color(name: &str) -> Option<u32> {
    if !name.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    CSS_NAMED_COLORS
        .binary_search_by_key(&lower.as_str(), |&(candidate, _)| candidate)
        .ok()
        .map(|index| CSS_NAMED_COLORS[index].1)
}

fn simple_math_command_replacement(name: &str) -> Option<&'static str> {
    match name {
        "bm" => Some("\\boldsymbol"),
        "lbrace" => Some("\\{"),
        "rbrace" => Some("\\}"),
        "lbrack" => Some("["),
        "rbrack" => Some("]"),
        "lparen" => Some("("),
        "rparen" => Some(")"),
        "mathnormal" | "mathord" | "mathbin" | "mathrel" | "mathop" | "mathopen" | "mathclose"
        | "mathpunct" | "mathinner" | "mathclap" | "mathllap" | "mathrlap" | "rlap" | "llap"
        | "middle" => Some(""),
        "thinspace" => Some("\\,"),
        "medspace" => Some("\\:"),
        "thickspace" => Some("\\;"),
        "negthinspace" => Some("\\!"),
        "negmedspace" => Some("\\hspace{-0.2222em}"),
        "negthickspace" => Some("\\hspace{-0.2778em}"),
        "enspace" => Some("\\hspace{0.5em}"),
        "space" | "nobreakspace" => Some("\\ "),
        "degree" => Some("^{\\circ}"),
        "argmax" => Some("\\operatorname{argmax}"),
        "argmin" => Some("\\operatorname{argmin}"),
        "bmod" | "mod" => Some("\\operatorname{mod}"),
        _ => None,
    }
}

fn math_xarrow_base(name: &str) -> Option<&'static str> {
    match name {
        "xRightarrow" => Some("\\Longrightarrow"),
        "xLeftarrow" => Some("\\Longleftarrow"),
        "xleftrightarrow" => Some("\\longleftrightarrow"),
        "xLeftrightarrow" => Some("\\Longleftrightarrow"),
        "xmapsto" => Some("\\longmapsto"),
        "xhookrightarrow" => Some("\\hookrightarrow"),
        "xhookleftarrow" => Some("\\hookleftarrow"),
        "xlongequal" => Some("="),
        "xrightharpoonup" => Some("\\rightharpoonup"),
        "xrightharpoondown" => Some("\\rightharpoondown"),
        "xleftharpoonup" => Some("\\leftharpoonup"),
        "xleftharpoondown" => Some("\\leftharpoondown"),
        "xrightleftharpoons" => Some("\\rightleftharpoons"),
        "xleftrightharpoons" => Some("\\leftrightharpoons"),
        _ => None,
    }
}

/// Rewrite an extended arrow such as `\xRightarrow[below]{above}` into
/// `\underset{below}{\overset{above}{\Longrightarrow}}`.
fn rewrite_math_xarrow(
    input: &str,
    after_command: usize,
    base: &str,
    depth: usize,
) -> Option<(String, usize)> {
    let mut j = skip_ascii_whitespace(input, after_command);
    let under = if input[j..].starts_with('[') {
        let close = find_closing_math_bracket(input, j)?;
        let inner = normalize_math_latex_with_depth(&input[j + 1..close], depth + 1);
        j = close + 1;
        Some(inner)
    } else {
        None
    };
    let over_start = skip_ascii_whitespace(input, j);
    if !input[over_start..].starts_with('{') {
        return None;
    }
    let over_close = find_matching_math_group(input, over_start)?;
    let over = normalize_math_latex_with_depth(&input[over_start + 1..over_close], depth + 1);
    let mut out = String::new();
    if let Some(under) = under {
        out.push_str("\\underset{");
        out.push_str(&under);
        out.push_str("}{\\overset{");
        out.push_str(&over);
        out.push_str("}{");
        out.push_str(base);
        out.push_str("}}");
    } else {
        out.push_str("\\overset{");
        out.push_str(&over);
        out.push_str("}{");
        out.push_str(base);
        out.push('}');
    }
    Some((out, over_close + 1))
}

/// Escape characters that `latex-rust` tokenizes specially even inside text
/// mode so URLs and labels can be emitted inside a `\text{...}` group.
///
/// A literal backslash is escaped as `\\` so it cannot start a control
/// sequence or leave a trailing backslash that fails tokenization.
fn escape_math_text_identifier(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    for ch in content.chars() {
        if matches!(ch, '_' | '^' | '&' | '$' | '%' | '#' | '~' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn rewrite_math_href(input: &str, after_command: usize, depth: usize) -> Option<(String, usize)> {
    let url_start = skip_ascii_whitespace(input, after_command);
    if !input[url_start..].starts_with('{') {
        return None;
    }
    let url_close = find_matching_math_group(input, url_start)?;
    let text_start = skip_ascii_whitespace(input, url_close + 1);
    if !input[text_start..].starts_with('{') {
        return None;
    }
    let text_close = find_matching_math_group(input, text_start)?;
    let inner = &input[text_start + 1..text_close];
    if inner.trim().is_empty() {
        return None;
    }
    let normalized = normalize_math_latex_with_depth(inner, depth + 1);
    Some((format!("{{{normalized}}}"), text_close + 1))
}

/// Consume an optional `[t]`/`[b]`/`[c]` vertical-alignment option placed
/// directly after an environment name group. Returns the index after the
/// removed option and whether one was present. Malformed or unsupported
/// options return `None` so the caller keeps the original input for code
/// fallback.
fn consume_math_environment_position(input: &str, after_name: usize) -> Option<(usize, bool)> {
    let start = skip_ascii_whitespace(input, after_name);
    if !input[start..].starts_with('[') {
        return Some((after_name, false));
    }
    let close = find_closing_math_bracket(input, start)?;
    let position = input[start + 1..close].trim();
    if !matches!(position, "t" | "b" | "c") {
        return None;
    }
    Some((close + 1, true))
}

fn rewrite_math_environment(
    input: &str,
    command: &str,
    after_command: usize,
) -> Option<(String, usize)> {
    let brace = skip_ascii_whitespace(input, after_command);
    if !input[brace..].starts_with('{') {
        return None;
    }
    let close = find_matching_math_group(input, brace)?;
    let name = &input[brace + 1..close];
    let position_supported = command == "begin"
        && matches!(
            name,
            "array"
                | "aligned"
                | "aligned*"
                | "alignedat"
                | "alignedat*"
                | "gathered"
                | "gathered*"
        );
    let (after_position, position_removed) = if position_supported {
        consume_math_environment_position(input, close + 1)?
    } else {
        (close + 1, false)
    };
    if matches!(name, "eqnarray" | "eqnarray*") {
        let rewritten = if command == "begin" {
            "\\begin{array}{rcl}".to_string()
        } else {
            "\\end{array}".to_string()
        };
        return Some((rewritten, close + 1));
    }
    if name == "array" {
        if command != "begin" {
            return None;
        }
        let preamble_start = skip_ascii_whitespace(input, after_position);
        if !input[preamble_start..].starts_with('{') {
            return None;
        }
        let preamble_close = find_matching_math_group(input, preamble_start)?;
        let rewritten = normalize_math_array_preamble(
            &input[preamble_start + 1..preamble_close],
            position_removed,
        )?;
        return Some((
            format!("\\begin{{array}}{{{rewritten}}}"),
            preamble_close + 1,
        ));
    }
    if let Some(mapped) = match name {
        "alignat" | "alignat*" => Some("align"),
        "alignedat" | "alignedat*" => Some("aligned"),
        _ => None,
    } {
        if command == "begin" {
            let arg_start = skip_ascii_whitespace(input, after_position);
            if !input[arg_start..].starts_with('{') {
                return None;
            }
            let arg_close = find_matching_math_group(input, arg_start)?;
            return Some((format!("\\begin{{{mapped}}}"), arg_close + 1));
        }
        return Some((format!("\\end{{{mapped}}}"), close + 1));
    }
    let mapped = match name {
        "align*" => "align",
        "aligned" if position_removed => "aligned",
        "aligned*" => "aligned",
        "gather*" | "gathered" | "gathered*" => "gather",
        "multline*" => "multline",
        "equation*" | "displaymath" => "equation",
        "cases*" | "dcases" | "dcases*" => "cases",
        "rcases" | "rcases*" | "drcases" | "drcases*" => "cases",
        "smallmatrix" => "matrix",
        "psmallmatrix" => "pmatrix",
        "bsmallmatrix" => "bmatrix",
        "Bsmallmatrix" => "Bmatrix",
        "vsmallmatrix" => "vmatrix",
        "Vsmallmatrix" => "Vmatrix",
        _ => return None,
    };
    Some((format!("\\{command}{{{mapped}}}"), after_position))
}

/// Maximum expanded size of a normalized `array` column preamble.
const MAX_MATH_ARRAY_PREAMBLE_BYTES: usize = 256;
/// Maximum repetition count accepted in `*{n}{spec}` column specifications.
const MAX_MATH_ARRAY_PREAMBLE_REPEAT: usize = 64;

/// Convert an `array` column preamble to the `l`/`c`/`r`/`|` subset that
/// `latex-rust` parses. Returns `None` when the preamble is already supported
/// (unless `force` asks for the unchanged preamble, e.g. to drop a `[t]`
/// position option) or cannot be converted safely.
fn normalize_math_array_preamble(preamble: &str, force: bool) -> Option<String> {
    let mut out = String::new();
    let mut changed = false;
    append_normalized_array_preamble(preamble, 0, &mut out, &mut changed)?;
    if (!changed && !force) || out.is_empty() || out.len() > MAX_MATH_ARRAY_PREAMBLE_BYTES {
        return None;
    }
    Some(out)
}

fn append_normalized_array_preamble(
    input: &str,
    depth: usize,
    out: &mut String,
    changed: &mut bool,
) -> Option<()> {
    if depth >= MAX_MATH_NORMALIZE_DEPTH {
        return None;
    }
    let mut i = 0;
    while i < input.len() {
        let ch = input[i..].chars().next()?;
        match ch {
            ' ' | '\t' | '\n' | '\r' => {
                i += ch.len_utf8();
            }
            'l' | 'c' | 'r' | '|' => {
                if out.len() >= MAX_MATH_ARRAY_PREAMBLE_BYTES {
                    return None;
                }
                out.push(ch);
                i += ch.len_utf8();
            }
            '@' | '!' | '>' | '<' => {
                let group_start = skip_ascii_whitespace(input, i + 1);
                if !input[group_start..].starts_with('{') {
                    return None;
                }
                let close = find_matching_math_group(input, group_start)?;
                *changed = true;
                i = close + 1;
            }
            'p' | 'm' | 'b' => {
                let group_start = skip_ascii_whitespace(input, i + 1);
                if !input[group_start..].starts_with('{') {
                    return None;
                }
                let close = find_matching_math_group(input, group_start)?;
                if out.len() >= MAX_MATH_ARRAY_PREAMBLE_BYTES {
                    return None;
                }
                out.push(if ch == 'm' { 'c' } else { 'l' });
                *changed = true;
                i = close + 1;
            }
            '*' => {
                let count_start = skip_ascii_whitespace(input, i + 1);
                if !input[count_start..].starts_with('{') {
                    return None;
                }
                let count_close = find_matching_math_group(input, count_start)?;
                let raw_count = input[count_start + 1..count_close].trim();
                if raw_count.is_empty() || !raw_count.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let count: usize = raw_count.parse().ok()?;
                if count == 0 || count > MAX_MATH_ARRAY_PREAMBLE_REPEAT {
                    return None;
                }
                let spec_start = skip_ascii_whitespace(input, count_close + 1);
                if !input[spec_start..].starts_with('{') {
                    return None;
                }
                let spec_close = find_matching_math_group(input, spec_start)?;
                let mut piece = String::new();
                let mut piece_changed = false;
                append_normalized_array_preamble(
                    &input[spec_start + 1..spec_close],
                    depth + 1,
                    &mut piece,
                    &mut piece_changed,
                )?;
                if piece.is_empty() {
                    return None;
                }
                if out.len() + piece.len() * count > MAX_MATH_ARRAY_PREAMBLE_BYTES {
                    return None;
                }
                for _ in 0..count {
                    out.push_str(&piece);
                }
                *changed = true;
                i = spec_close + 1;
            }
            _ => return None,
        }
    }
    Some(())
}

fn normalize_operator_name(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut i = 0;
    while i < content.len() {
        if content.as_bytes()[i] == b'\\' {
            let rest = &content[i + 1..];
            if let Some(next) = rest.chars().next() {
                match next {
                    ',' | ':' | ';' | ' ' => {
                        out.push(' ');
                        i += 1 + next.len_utf8();
                        continue;
                    }
                    '!' => {
                        i += 1 + next.len_utf8();
                        continue;
                    }
                    _ => {}
                }
                if let Some(after) = rest.strip_prefix("qquad")
                    && !after
                        .bytes()
                        .next()
                        .is_some_and(|b| b.is_ascii_alphabetic())
                {
                    out.push_str("    ");
                    i += 1 + "qquad".len();
                    continue;
                }
                if let Some(after) = rest.strip_prefix("quad")
                    && !after
                        .bytes()
                        .next()
                        .is_some_and(|b| b.is_ascii_alphabetic())
                {
                    out.push_str("  ");
                    i += 1 + "quad".len();
                    continue;
                }
            }
        }
        let Some(ch) = content[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn skip_ascii_whitespace(input: &str, mut index: usize) -> usize {
    let bytes = input.as_bytes();
    while index < bytes.len() && matches!(bytes[index], b' ' | b'\t' | b'\n' | b'\r') {
        index += 1;
    }
    index
}

/// Find the closing brace matching `input[open]` (`{`). Escaped braces such as
/// `\{` do not affect nesting.
fn find_matching_math_group(input: &str, open: usize) -> Option<usize> {
    if input.as_bytes().get(open) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open;
    while i < input.len() {
        let ch = input[i..].chars().next()?;
        match ch {
            '\\' => {
                i += 1;
                if i < input.len() {
                    let next = input[i..].chars().next()?;
                    i += next.len_utf8();
                }
                continue;
            }
            '{' => depth += 1,
            '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += ch.len_utf8();
    }
    None
}

/// Find the unescaped `]` closing an optional argument whose braces and
/// brackets may nest.
fn find_closing_math_bracket(input: &str, open: usize) -> Option<usize> {
    if input.as_bytes().get(open) != Some(&b'[') {
        return None;
    }
    let mut brace_depth = 0usize;
    let mut bracket_depth = 1usize;
    let mut i = open + 1;
    while i < input.len() {
        let ch = input[i..].chars().next()?;
        match ch {
            '\\' => {
                i += 1;
                if i < input.len() {
                    let next = input[i..].chars().next()?;
                    i += next.len_utf8();
                }
                continue;
            }
            '{' => brace_depth += 1,
            '}' => {
                brace_depth = brace_depth.checked_sub(1)?;
            }
            '[' if brace_depth == 0 => bracket_depth += 1,
            ']' if brace_depth == 0 => {
                bracket_depth = bracket_depth.checked_sub(1)?;
                if bracket_depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += ch.len_utf8();
    }
    None
}

fn push_raw_math_group_if_follows(
    input: &str,
    after_command: usize,
    out: &mut String,
) -> Option<usize> {
    let group_start = skip_ascii_whitespace(input, after_command);
    if !input[group_start..].starts_with('{') {
        return None;
    }
    let close = find_matching_math_group(input, group_start)?;
    out.push_str(&input[after_command..=close]);
    Some(close + 1)
}

/// Return the index after a valid `[<dimension>]` line-spacing argument that
/// follows `\\`, or `None` when the bracket is ordinary content.
fn math_dimension_bracket_end(input: &str, open: usize) -> Option<usize> {
    if input.as_bytes().get(open) != Some(&b'[') {
        return None;
    }
    let close_rel = input[open + 1..].find(']')?;
    let close = open + 1 + close_rel;
    let content = &input[open + 1..close];
    if content.len() > 32
        || content
            .chars()
            .any(|c| matches!(c, '\n' | '\r' | '{' | '}' | '\\'))
    {
        return None;
    }
    let content = content.trim();
    if content.is_empty() {
        return None;
    }
    let bytes = content.as_bytes();
    let mut i = 0;
    if matches!(bytes[0], b'+' | b'-') {
        i = 1;
    }
    let number_start = i;
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        i += 1;
    }
    if i == number_start || !content[number_start..i].chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let unit = content[i..].trim();
    matches!(
        unit,
        "em" | "ex" | "pt" | "bp" | "mu" | "cm" | "mm" | "in" | "pc" | "dd" | "cc" | "sp"
    )
    .then_some(close + 1)
}

fn layout_math_tree(
    font: &latex_rust::MathFont,
    latex: &str,
    display: bool,
    font_size: MathFontSize,
) -> Option<latex_rust::MathBox> {
    let expanded = expand_math_macros(latex)?;
    let normalized = normalize_math_latex(&expanded);
    if normalized.trim().is_empty() {
        return None;
    }
    let ast = latex_rust::parse(&normalized).ok()?;
    let style = if display {
        latex_rust::MathStyle::Display
    } else {
        latex_rust::MathStyle::Text
    };
    latex_rust::layout_with_em_size_pt(&ast, font, style, &font_size.to_dim()).ok()
}

fn render_math_svg_tree(
    tree: &latex_rust::MathBox,
    font: &latex_rust::MathFont,
    display: bool,
    color_rgb: u32,
    font_size: MathFontSize,
) -> Option<String> {
    let options = math_svg_options(display, color_rgb, font_size);
    latex_rust::render_svg(tree, font, &options).ok()
}

#[cfg(test)]
fn render_math_svg(
    font: &latex_rust::MathFont,
    latex: &str,
    display: bool,
    color_rgb: u32,
    font_size: MathFontSize,
) -> Option<String> {
    let tree = layout_math_tree(font, latex, display, font_size)?;
    render_math_svg_tree(&tree, font, display, color_rgb, font_size)
}

fn render_math_image(
    font: &latex_rust::MathFont,
    latex: &str,
    display: bool,
    color_rgb: u32,
    font_size: MathFontSize,
) -> Option<RenderedMath> {
    let tree = layout_math_tree(font, latex, display, font_size)?;
    let metrics = math_metrics_from_box(&tree, font_size)?;
    let svg = render_math_svg_tree(&tree, font, display, color_rgb, font_size)?;
    Some(RenderedMath {
        image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())),
        metrics,
    })
}

fn math_render(
    latex: &str,
    display: bool,
    color_rgb: u32,
    font_size: MathFontSize,
) -> Option<Arc<RenderedMath>> {
    let key = MathCacheKey {
        latex: latex.to_string(),
        display,
        color: color_rgb,
        font_size,
    };
    let mut cache = MATH_CACHE
        .get_or_init(|| Mutex::new(MathCache::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(cached) = cache.images.get(&key) {
        return cached.clone();
    }
    if cache.font.is_none() {
        cache.font = latex_rust::MathFont::stix_two_math().ok();
    }
    let rendered = cache
        .font
        .as_ref()
        .and_then(|font| render_math_image(font, latex, display, color_rgb, font_size))
        .map(Arc::new);
    if cache.images.len() >= 512 {
        cache.images.clear();
    }
    cache.images.insert(key, rendered.clone());
    rendered
}

fn math_image(
    latex: &str,
    display: bool,
    color_rgb: u32,
    font_size: MathFontSize,
) -> Option<Arc<Image>> {
    math_render(latex, display, color_rgb, font_size).map(|rendered| rendered.image.clone())
}

fn hsla_to_rgb_u32(color: Hsla) -> u32 {
    let rgba = color.to_rgb();
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(rgba.r) << 16) | (channel(rgba.g) << 8) | channel(rgba.b)
}

#[allow(clippy::too_many_arguments)]
fn render_inline_math(
    env: &RenderEnv<'_>,
    math: &MathExpr,
    run_style: InlineStyle,
    url: Option<&str>,
    id: String,
    color: Hsla,
    force_bold: bool,
    heading_level: Option<u8>,
) -> (Div, InlineVerticalMetrics) {
    let color_rgb = hsla_to_rgb_u32(color);
    let font_size = math_font_size(math.display, heading_level);
    if let Some(rendered) = math_render(&math.latex, math.display, color_rgb, font_size) {
        let math_metrics = rendered.metrics;
        let image = rendered.image.clone();
        let label = if math.display {
            format!("$${}$$", math.latex)
        } else {
            format!("${}$", math.latex)
        };
        let fallback_text_size = heading_level.map(heading_px).unwrap_or(px(13.0));
        let fallback_color = color;
        let img_el = img(image)
            .max_w(relative(1.0))
            .with_fallback(move || {
                div()
                    .text_size(fallback_text_size)
                    .text_color(fallback_color)
                    .child(label.clone())
                    .into_any_element()
            })
            .id(id_for(format!("{id}-svg")));
        let image_el: AnyElement = if let Some(url) = url {
            match classify_link_target(url, &env.anchors) {
                LinkAction::External => {
                    let url = url.to_string();
                    img_el
                        .on_click(move |_, _, cx| cx.open_url(&url))
                        .into_any_element()
                }
                LinkAction::Anchor(block_index) => {
                    if let Some(handler) = env.on_anchor_click.clone() {
                        img_el
                            .on_click(move |_, window, cx| handler(block_index, window, cx))
                            .into_any_element()
                    } else {
                        img_el.into_any_element()
                    }
                }
                LinkAction::AnchorMissing | LinkAction::Ignore => img_el.into_any_element(),
            }
        } else {
            img_el.into_any_element()
        };
        const DISPLAY_MATH_VERTICAL_PADDING: f32 = 6.0;
        let (container, metrics) = if math.display {
            (
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .py(px(DISPLAY_MATH_VERTICAL_PADDING)),
                InlineVerticalMetrics {
                    height: math_metrics.height_px + 2.0 * DISPLAY_MATH_VERTICAL_PADDING,
                    baseline: math_metrics.baseline_px + DISPLAY_MATH_VERTICAL_PADDING,
                },
            )
        } else {
            (
                div().mx(px(2.0)).flex().min_w_0().max_w(relative(1.0)),
                InlineVerticalMetrics::math(math_metrics.height_px, math_metrics.baseline_px),
            )
        };
        return (container.child(image_el), metrics);
    }
    let fallback = if math.display {
        format!("$${}$$", math.latex)
    } else {
        format!("${}$", math.latex)
    };
    let run = Run {
        text: fallback,
        style: InlineStyle {
            code: true,
            link: url.is_some() && run_style.link,
            bold: run_style.bold,
            italic: run_style.italic,
            strike: run_style.strike,
        },
        url: url.map(str::to_string),
        image: None,
        math: None,
    };
    let fallback_font_px = heading_level
        .map(|level| heading_px_value(level) as f32)
        .unwrap_or(13.0);
    let metrics = text_metrics_for_runs(
        env,
        std::slice::from_ref(&run),
        color,
        force_bold,
        fallback_font_px,
        markdown_line_height_px(fallback_font_px),
    );
    (
        div().min_w_0().max_w(relative(1.0)).child(linkified_text(
            env,
            id_for(id),
            &[run],
            color,
            force_bold,
        )),
        metrics,
    )
}

fn render_display_math(env: &RenderEnv<'_>, latex: &str, index: usize) -> Div {
    if let Some(image) = math_image(latex, true, theme::text(), math_font_size(true, None)) {
        let label = format!("$${latex}$$");
        let fallback_color = color(theme::text());
        let img_el = img(image)
            .max_w(relative(1.0))
            .with_fallback(move || {
                div()
                    .text_size(px(13.0))
                    .text_color(fallback_color)
                    .child(label.clone())
                    .into_any_element()
            })
            .id(id_for(format!("md-{index}-math-svg")));
        return div()
            .w_full()
            .flex()
            .justify_center()
            .min_w_0()
            .my(px(8.0))
            .child(img_el);
    }
    let fallback = format!("$${latex}$$");
    let run = Run::styled(
        fallback,
        InlineStyle {
            code: true,
            ..InlineStyle::default()
        },
    );
    div().my(px(6.0)).child(linkified_text(
        env,
        id_for(format!("md-{index}-math")),
        &[run],
        color(theme::text()),
        false,
    ))
}

// ---- code blocks ----------------------------------------------------------

fn language_for_fence(info: &str) -> Option<Language> {
    let raw = info.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    let alias: &str = match lower.as_str() {
        "js" | "jsx" | "mjs" | "cjs" => "javascript.js",
        "ts" | "tsx" => "typescript",
        "py" | "py3" => "python",
        "sh" | "shell" | "zsh" | "console" | "shellscript" => "bash",
        "c++" | "cc" | "cxx" | "hpp" | "hxx" => "cpp",
        "c#" | "csharp" => "cs",
        "rb" => "ruby",
        "rs" => "rust",
        "yml" => "yaml",
        "md" | "mdown" => "markdown",
        "ps1" | "pwsh" => "powershell",
        "golang" => "go",
        "htm" => "html",
        "jsonc" => "json",
        "text" | "txt" | "plain" | "plaintext" | "none" => return None,
        _ => lower.as_str(),
    };
    let table = LanguageTable::embedded();
    let def = table
        .by_name(alias)
        .or_else(|| table.by_ext(alias.trim_start_matches('.')))?;
    if def.name == "normal" {
        return None;
    }
    Some(Language::from_name(&def.name))
}

/// Style-table lexer name used for a fenced code block.
fn code_fence_style_lexer(language: Language) -> &'static str {
    if language.name() == "php" {
        "php"
    } else {
        match language.lexer() {
            // Upstream's `_lexerID` for markup is `hypertext`, while the
            // embedded style table names the lexer `html`.
            "hypertext" => "html",
            lexer => lexer,
        }
    }
}

/// Lexer used for a fenced code block. PHP fences contain raw PHP code
/// without `<?php` tags, so they use the PHP code lexer directly.
fn code_fence_lexer(language: Language) -> Option<Lexer> {
    if language.name() == "php" {
        Lexer::for_php_code()
    } else {
        Lexer::for_language(language)
    }
}

fn highlight_code_segments(
    lang: Option<&str>,
    text: &str,
) -> Vec<(usize, usize, TokenKind, Embedded)> {
    let Some(language) = lang.and_then(language_for_fence) else {
        return Vec::new();
    };
    let Some(lexer) = code_fence_lexer(language) else {
        return Vec::new();
    };
    let mut state = LexState::default();
    let mut offset = 0usize;
    let mut out = Vec::new();
    let lines: Vec<&str> = text.split('\n').collect();
    for (index, line) in lines.iter().enumerate() {
        let lex_line = line.strip_suffix('\r').unwrap_or(line);
        let (tokens, next) = lexer.tokenize_line_with_lookahead(lex_line, state, |offset| {
            lines
                .get(index + 1 + offset)
                .map(|next| next.strip_suffix('\r').unwrap_or(next).to_string())
        });
        state = next;
        for token in tokens {
            out.push((
                token.start + offset,
                token.end + offset,
                token.kind,
                token.embedded,
            ));
        }
        offset += line.chars().count();
        if index + 1 < lines.len() {
            offset += 1;
        }
    }
    out
}

/// Built-in token colors for languages without an entry in
/// `stylers.model.xml` (for example Markdown fences).
pub(crate) fn fallback_token_color(kind: TokenKind, default_rgb: u32) -> u32 {
    match kind {
        TokenKind::Keyword | TokenKind::Keyword2 => 0x0000FF,
        TokenKind::Type
        | TokenKind::Type2
        | TokenKind::Type3
        | TokenKind::Type4
        | TokenKind::Type5
        | TokenKind::Type6
        | TokenKind::Type7
        | TokenKind::Type8 => 0x8000FF,
        TokenKind::Preprocessor => 0x804000,
        TokenKind::Preprocessor2 => 0x804000,
        TokenKind::HaskellPreprocessor => 0x804000,
        TokenKind::Number => 0xFF8000,
        TokenKind::HexNumber => 0xFF8000,
        TokenKind::String
        | TokenKind::LiteralString
        | TokenKind::String2
        | TokenKind::DoubleQuoteString
        | TokenKind::Char
        | TokenKind::Regex
        | TokenKind::MultiLineString
        | TokenKind::VerboseRegex
        | TokenKind::TripleSingle
        | TokenKind::TripleDouble
        | TokenKind::FStringSingle
        | TokenKind::FStringDouble
        | TokenKind::FTripleSingle
        | TokenKind::FTripleDouble
        | TokenKind::TemplateString
        | TokenKind::StringVariable
        | TokenKind::ComplexVariable => 0x808080,
        TokenKind::PropertyName => 0x8000FF,
        TokenKind::EscapeSequence | TokenKind::Uri | TokenKind::CompactIri => 0x0000FF,
        TokenKind::EscapeChar => 0x8080FF,
        TokenKind::StringEol => 0x808080,
        TokenKind::Inactive => 0x808080,
        TokenKind::PortInput | TokenKind::PortOutput | TokenKind::PortInout => 0x0000FF,
        TokenKind::Error => 0xCC0000,
        TokenKind::Table => 0x804000,
        TokenKind::Key => 0x0000FF,
        TokenKind::Section => 0x8000FF,
        TokenKind::Assignment | TokenKind::DefVal => 0xFF0000,
        TokenKind::Datetime => 0xFF8040,
        TokenKind::Date => 0x00FF00,
        TokenKind::ClassName | TokenKind::DefName | TokenKind::Decorator => 0x95004A,
        TokenKind::Operator => 0x000080,
        TokenKind::Asm => 0x000000,
        TokenKind::Delimiter(_) => 0x808080,
        TokenKind::QOperator => 0x808080,
        TokenKind::SqlPlus => 0x0000FF,
        TokenKind::SqlPlusPrompt => 0x808080,
        TokenKind::SqlPlusComment => 0x008000,
        TokenKind::Operator2 => 0x808080,
        TokenKind::Continuation => 0x008000,
        TokenKind::Comment | TokenKind::CommentLine | TokenKind::CommentDoc => 0x008000,
        TokenKind::CommentLineDoc => 0x008080,
        TokenKind::CommentLineBang => 0x008080,
        TokenKind::Function => 0x95004A,
        TokenKind::Tag | TokenKind::TagEnd => 0x0000FF,
        TokenKind::TagName => 0x8080C0,
        TokenKind::Attribute | TokenKind::Important => 0xFF0000,
        TokenKind::Value
        | TokenKind::Pseudo
        | TokenKind::PseudoElement
        | TokenKind::LegacyPseudoElement
        | TokenKind::CData => 0xFF8000,
        TokenKind::Class => 0xFF0000,
        TokenKind::Id | TokenKind::Directive | TokenKind::Media => 0x0080FF,
        TokenKind::Variable => 0xDD9900,
        TokenKind::Identifier | TokenKind::QuotedIdentifier | TokenKind::PortConnect => 0x8080C0,
        TokenKind::UnknownIdentifier | TokenKind::UnknownPseudo | TokenKind::Entity => default_rgb,
        TokenKind::QuestionMark => 0xFF0000,
        TokenKind::Substyle(_) => 0x3333FF,
        TokenKind::RawStringDouble | TokenKind::RawStringSingle | TokenKind::Backtick => 0x808080,
        TokenKind::Param => 0x008080,
        TokenKind::Scalar => 0xFF8040,
        TokenKind::HereDelim => 0x000000,
        TokenKind::HereQ => 0xFF0000,
        TokenKind::Infix | TokenKind::InfixEol => 0x804000,
        TokenKind::ModuleName => 0x804000,
        TokenKind::Global => 0x000080,
        TokenKind::InstanceVar | TokenKind::ClassVar | TokenKind::Symbol => default_rgb,
        TokenKind::Lifetime => 0x007F7F,
        TokenKind::Macro => 0x7F7F00,
        TokenKind::RustString
        | TokenKind::RustByteString
        | TokenKind::RustCString
        | TokenKind::RustByteCharacter => 0x7F007F,
        TokenKind::RustRawString | TokenKind::RustRawByteString | TokenKind::RustRawCString => {
            0xB090B0
        }
        TokenKind::RustLexError => 0xCC0000,
        TokenKind::PerlScalar => 0xFF8000,
        TokenKind::PerlArray => 0xCF34CF,
        TokenKind::PerlHash => 0x8080C0,
        TokenKind::PerlSymbolTable => 0xFF0000,
        TokenKind::PerlDataSection => 0x808080,
        TokenKind::Document => 0x0000FF,
        TokenKind::Reference => 0x804000,
        TokenKind::Text => 0x808080,
        TokenKind::PerlVarInString => 0x808080,
        TokenKind::PerlVarInBackticks => 0xFFFF00,
        TokenKind::PerlVarInHeredocDoubleQuote => 0x7F007F,
        TokenKind::PerlVarInHeredocBacktick => 0x8000FF,
        TokenKind::PerlVarInStringQq => 0x804080,
        TokenKind::PerlVarInStringQx => 0x8000FF,
        TokenKind::PerlVarInStringQr => 0x8080FF,
        TokenKind::PerlVarInRegex => 0x8080FF,
        TokenKind::PerlVarInRegexSubstitution => 0x8080C0,
        TokenKind::Label => 0xFF0000,
        TokenKind::LineNum => 0x808080,
        TokenKind::HideSymbol => 0xFF00FF,
        TokenKind::Command => 0x0080FF,
        TokenKind::AfterLabel => 0x008000,
        TokenKind::Target => 0xFF0000,
        TokenKind::Ideol => 0x000000,
        TokenKind::Parameter => 0x8000FF,
        TokenKind::UserDefined => 0x000080,
        TokenKind::WhileDef => 0x0080FF,
        TokenKind::ForeachDef => 0x008080,
        TokenKind::IfDef => 0x8000FF,
        TokenKind::MacroDef => 0xFF0000,
        TokenKind::StringD | TokenKind::StringL | TokenKind::StringR => 0x808080,
        TokenKind::CommentStream | TokenKind::CommentDocKeyword => 0x008000,
        TokenKind::CommentDocKeywordError => 0xCC0000,
        TokenKind::HereString | TokenKind::HereCharacter => 0x808080,
        TokenKind::Header => 0x8000FF,
        TokenKind::Position => 0xFF8000,
        TokenKind::Deleted => 0x808040,
        TokenKind::Added => 0x0080FF,
        TokenKind::TagOpening | TokenKind::TagClosing => 0x880088,
        TokenKind::MathInline | TokenKind::MathBlock => 0x0000FF,
        TokenKind::CommentBlock => 0x008000,
        TokenKind::VerboseRegexComment => 0x008080,
        TokenKind::VerbatimSegment => 0x666666,
        TokenKind::ShortCommand => 0xAA6600,
        TokenKind::SpecialChar => 0xAAAA00,
        TokenKind::CommandOptionalArgument => 0xFF9900,
        TokenKind::CommentFunction | TokenKind::CommentModule => 0x3F5FBF,
        TokenKind::Atom => 0x7F7F00,
        TokenKind::AtomQuoted => 0x7F7F00,
        TokenKind::Record => 0x7F7F00,
        TokenKind::RecordQuoted => 0x7F7F00,
        TokenKind::NodeName => 0x007F7F,
        TokenKind::NodeNameQuoted => 0x007F7F,
        TokenKind::FunctionName => 0x00007F,
        TokenKind::MacroQuoted => 0x7F007F,
        TokenKind::CommentBox => 0x008080,
        TokenKind::Substitution | TokenKind::SubBrace | TokenKind::InQuote => 0x808080,
        TokenKind::Modifier => 0x804000,
        TokenKind::MarkdownCodeBlock => 0x008080,
        TokenKind::MarkdownFenceInfo => 0x804000,
        TokenKind::MarkdownQuote => 0x008000,
        TokenKind::MarkdownUlistMarker | TokenKind::MarkdownOlistMarker => 0xFF8000,
        TokenKind::MarkdownHrule => 0x808080,
        TokenKind::MarkdownLink => 0x0080FF,
        TokenKind::MarkdownStrikeout => 0x880000,
        TokenKind::MarkdownEscape => 0xAA6600,
        TokenKind::Capital => 0x000080,
        TokenKind::CommentBlock2 | TokenKind::CommentBlock3 => 0x008000,
        TokenKind::Pragma => 0x008000,
        TokenKind::ReservedOperator => 0x000080,
        TokenKind::Default => default_rgb,
    }
}

pub(crate) fn fallback_token_weight(kind: TokenKind) -> (FontWeight, FontStyle) {
    match kind {
        TokenKind::Keyword | TokenKind::Operator => (FontWeight::BOLD, FontStyle::Normal),
        _ => (FontWeight::NORMAL, FontStyle::Normal),
    }
}

fn code_token_style(
    kind: Option<TokenKind>,
    embedded: Embedded,
    styles: &SyntaxStyles<'_>,
    default_rgb: u32,
) -> (u32, Option<u32>, FontWeight, FontStyle) {
    if let Some((style, background)) =
        kind.and_then(|kind| styles.style_and_background(kind, embedded))
    {
        let fg = style.fg_color.map(|fg| {
            if background.is_some() {
                theme::adapt_syntax_color_on_background(fg)
            } else {
                theme::adapt_syntax_color(fg)
            }
        });
        let background = background.map(theme::adapt_syntax_background_color);
        return (
            fg.unwrap_or(default_rgb),
            background,
            if style.is_bold() {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            if style.is_italic() {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
        );
    }
    // Built-in fallback colors apply only when the language has no style
    // table entry at all; unresolved token kinds in a known lexer keep the
    // default foreground color, matching the editor.
    if !styles.has_base()
        && let Some(kind) = kind
    {
        let (weight, font_style) = fallback_token_weight(kind);
        return (
            theme::adapt_syntax_color(fallback_token_color(kind, default_rgb)),
            None,
            weight,
            font_style,
        );
    }
    (default_rgb, None, FontWeight::NORMAL, FontStyle::Normal)
}

#[cfg(test)]
fn code_token_format(
    kind: Option<TokenKind>,
    embedded: Embedded,
    styles: &SyntaxStyles<'_>,
    default_rgb: u32,
) -> (u32, FontWeight, FontStyle) {
    let (color, _, weight, font_style) = code_token_style(kind, embedded, styles, default_rgb);
    (color, weight, font_style)
}

fn build_code_styled_text(env: &RenderEnv<'_>, lang: Option<&str>, text: &str) -> StyledText {
    let (out_text, runs) = build_code_text_runs(env, lang, text);
    StyledText::new(out_text).with_runs(runs)
}

/// Build the text and styled runs for a Markdown code fence.
fn build_code_text_runs(
    env: &RenderEnv<'_>,
    lang: Option<&str>,
    text: &str,
) -> (String, Vec<TextRun>) {
    let mono_family = crate::fonts::resolve_family("monospace");
    let default_rgb = theme::editor_fg();
    let language = lang.and_then(language_for_fence);
    let style_lexer = language.map(code_fence_style_lexer);
    let base_style = style_lexer.and_then(|name| StyleTable::active().lexer(name));
    let overridden = base_style.and_then(|base| {
        let name = style_lexer?;
        env.user_styles.and_then(|all| all.get(name)).map(|o| {
            let mut style = base.clone();
            style.apply_overrides(o);
            style
        })
    });
    let lexer_style = overridden.as_ref().or(base_style);
    let styles = SyntaxStyles::new(lexer_style, env.user_styles);
    let segments = if language.is_some() {
        highlight_code_segments(lang, text)
    } else {
        Vec::new()
    };
    if text.is_empty() {
        let run = TextRun {
            len: 1,
            font: Font {
                family: mono_family,
                features: Default::default(),
                fallbacks: Some(env.fallbacks.clone()),
                weight: FontWeight::NORMAL,
                style: FontStyle::Normal,
            },
            color: color(default_rgb),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        return (" ".to_string(), vec![run]);
    }
    let char_offsets: Vec<usize> = text
        .char_indices()
        .map(|(byte, _)| byte)
        .chain(std::iter::once(text.len()))
        .collect();
    let total_chars = char_offsets.len() - 1;
    let mut out_text = String::with_capacity(text.len());
    let mut runs: Vec<TextRun> = Vec::new();
    let push_segment = |out_text: &mut String,
                        runs: &mut Vec<TextRun>,
                        start: usize,
                        end: usize,
                        kind: Option<TokenKind>,
                        embedded: Embedded| {
        if end <= start {
            return;
        }
        let slice = &text[char_offsets[start]..char_offsets[end]];
        let (rgb_color, background, weight, font_style) =
            code_token_style(kind, embedded, &styles, default_rgb);
        out_text.push_str(slice);
        runs.push(TextRun {
            len: slice.len(),
            font: Font {
                family: mono_family.clone(),
                features: Default::default(),
                fallbacks: Some(env.fallbacks.clone()),
                weight,
                style: font_style,
            },
            color: color(rgb_color),
            background_color: background.map(color),
            underline: None,
            strikethrough: None,
        });
    };
    let mut pos = 0usize;
    for &(start, end, kind, embedded) in &segments {
        let start = start.min(total_chars);
        let end = end.min(total_chars);
        if start > pos {
            push_segment(&mut out_text, &mut runs, pos, start, None, Embedded::None);
            pos = start;
        }
        if end > pos {
            push_segment(&mut out_text, &mut runs, pos, end, Some(kind), embedded);
            pos = end;
        }
    }
    if pos < total_chars {
        push_segment(
            &mut out_text,
            &mut runs,
            pos,
            total_chars,
            None,
            Embedded::None,
        );
    }
    if out_text.is_empty() {
        out_text.push(' ');
        runs.push(TextRun {
            len: 1,
            font: Font {
                family: mono_family,
                features: Default::default(),
                fallbacks: Some(env.fallbacks.clone()),
                weight: FontWeight::NORMAL,
                style: FontStyle::Normal,
            },
            color: color(default_rgb),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    (out_text, runs)
}

fn render_code_block(env: &RenderEnv<'_>, lang: Option<&str>, text: &str, index: usize) -> Div {
    let display = text.trim_end();
    let styled = build_code_styled_text(env, lang, display);
    let code = div()
        .px(px(12.0))
        .py(px(8.0))
        .bg(color(theme::panel_bg()))
        .text_size(px(13.0))
        .child(InteractiveText::new(
            id_for(format!("md-{index}-code")),
            styled,
        ));
    let muted = color(theme::text_muted());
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
                .child(name.to_string())
        }))
        .child(code)
}

// ---- text helpers ---------------------------------------------------------

fn id_for(name: String) -> ElementId {
    ElementId::from(SharedString::from(name))
}

fn linkified_text(
    env: &RenderEnv<'_>,
    id: ElementId,
    runs: &[Run],
    color: Hsla,
    force_bold: bool,
) -> InteractiveText {
    let (styled, links) = build_styled_text(runs, env.family, env.fallbacks, color, force_bold);
    interactive_text(env, id, styled, links)
}

fn interactive_text(
    env: &RenderEnv<'_>,
    id: ElementId,
    styled: StyledText,
    links: Vec<(Range<usize>, String)>,
) -> InteractiveText {
    if links.is_empty() {
        InteractiveText::new(id, styled)
    } else {
        let ranges: Vec<Range<usize>> = links.iter().map(|(range, _)| range.clone()).collect();
        let urls: Vec<String> = links.into_iter().map(|(_, url)| url).collect();
        let anchors = env.anchors.clone();
        let on_anchor_click = env.on_anchor_click.clone();
        InteractiveText::new(id, styled).on_click(ranges, move |index, window, cx| {
            let Some(url) = urls.get(index) else {
                return;
            };
            match classify_link_target(url, &anchors) {
                LinkAction::Anchor(block_index) => {
                    if let Some(handler) = &on_anchor_click {
                        handler(block_index, window, cx);
                    }
                }
                LinkAction::External => cx.open_url(url),
                LinkAction::AnchorMissing | LinkAction::Ignore => {}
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
    let (text, text_runs, links) =
        build_styled_text_parts(runs, family, fallbacks, color, force_bold);
    (StyledText::new(text).with_runs(text_runs), links)
}

/// Text, styled runs and clickable link ranges for one inline fragment.
type StyledTextParts = (String, Vec<TextRun>, Vec<(Range<usize>, String)>);

fn build_styled_text_parts(
    runs: &[Run],
    family: &str,
    fallbacks: &FontFallbacks,
    color: Hsla,
    force_bold: bool,
) -> StyledTextParts {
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
    (text, text_runs, links)
}

fn heading_px_value(level: u8) -> i64 {
    match level {
        1 => 24,
        2 => 20,
        3 => 17,
        4 => 15,
        _ => 14,
    }
}

fn heading_px(level: u8) -> Pixels {
    px(heading_px_value(level) as f32)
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
            MdBlock::Heading { level, runs, .. } => {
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
                let image = runs
                    .iter()
                    .find_map(|r| r.image.as_ref())
                    .expect("image run");
                assert_eq!(image.alt, "logo");
                assert_eq!(image.src, "img.png");
            }
            other => panic!("expected image paragraph, got {other:?}"),
        }
        let blocks = parse_markdown("before ![a](p.png) after");
        let MdBlock::Paragraph(runs) = &blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(runs[0].text, "before ");
        assert_eq!(runs[1].image.as_ref().unwrap().src, "p.png");
        assert_eq!(runs[2].text, " after");
    }

    #[test]
    fn images_stay_inside_lists_tables_and_headings() {
        let blocks = parse_markdown("- ![logo](img.png)\n");
        match &blocks[0] {
            MdBlock::ListItem { runs, .. } => {
                assert!(runs.iter().any(|r| {
                    r.image
                        .as_ref()
                        .is_some_and(|img| img.alt == "logo" && img.src == "img.png")
                }));
            }
            other => panic!("expected list item, got {other:?}"),
        }
        let blocks = parse_markdown("| ![a](b.png) |\n|---|\n| x |\n");
        match &blocks[0] {
            MdBlock::Table(rows) => {
                assert!(
                    rows[0].cells[0]
                        .iter()
                        .any(|r| r.image.as_ref().is_some_and(|img| img.alt == "a"))
                );
            }
            other => panic!("expected table, got {other:?}"),
        }
        let blocks = parse_markdown("# ![h](i.png)\n");
        match &blocks[0] {
            MdBlock::Heading { runs, .. } => {
                assert!(runs.iter().any(|r| {
                    r.image
                        .as_ref()
                        .is_some_and(|img| img.alt == "h" && img.src == "i.png")
                }));
            }
            other => panic!("expected heading, got {other:?}"),
        }
    }

    #[test]
    fn parses_inline_and_display_math() {
        let blocks = parse_markdown("Inline $x^2$ end.\n\n$$\n\\frac{1}{2}\n$$\n");
        match &blocks[0] {
            MdBlock::Paragraph(runs) => {
                let text: String = runs.iter().map(|r| r.text.as_str()).collect();
                assert!(text.contains("Inline") && text.contains("end."));
                let math = runs
                    .iter()
                    .find_map(|r| r.math.as_ref())
                    .expect("inline math");
                assert_eq!(math.latex, "x^2");
                assert!(!math.display);
            }
            other => panic!("expected paragraph, got {other:?}"),
        }
        match &blocks[1] {
            MdBlock::Math { latex } => assert_eq!(latex.trim(), r"\frac{1}{2}"),
            other => panic!("expected display math, got {other:?}"),
        }
    }

    #[test]
    fn resolves_local_images_inside_the_document_directory_only() {
        let dir = std::env::temp_dir().join(format!("npp-md-img-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("doc")).unwrap();
        let image_path = dir.join("doc/img.png");
        std::fs::write(&image_path, b"not-a-real-png").unwrap();
        let spaced_path = dir.join("doc/a b.png");
        std::fs::write(&spaced_path, b"x").unwrap();
        std::fs::write(dir.join("outside.png"), b"x").unwrap();
        let base = dir.join("doc");
        let canonical_base = std::fs::canonicalize(&base).unwrap();

        assert_eq!(
            resolve_image_path("img.png", Some(&base)),
            Some(std::fs::canonicalize(&image_path).unwrap())
        );
        assert_eq!(
            resolve_image_path("a%20b.png", Some(&base)),
            Some(std::fs::canonicalize(&spaced_path).unwrap())
        );
        // Use the original absolute path: `canonicalize` adds a `\\?\` prefix
        // on Windows, which `resolve_image_path` rejects as a UNC-style path.
        let absolute = image_path.to_string_lossy().to_string();
        assert_eq!(
            resolve_image_path(&absolute, Some(&base)),
            Some(std::fs::canonicalize(&image_path).unwrap())
        );
        assert_eq!(resolve_image_path("img.png", None), None);
        assert_eq!(resolve_image_path("missing.png", Some(&base)), None);
        assert_eq!(resolve_image_path("../outside.png", Some(&base)), None);
        let outside = dir.join("outside.png").to_string_lossy().to_string();
        assert_eq!(resolve_image_path(&outside, Some(&base)), None);
        assert_eq!(
            resolve_image_path("https://example.com/a.png", Some(&base)),
            None
        );
        assert_eq!(resolve_image_path("file:///etc/passwd", Some(&base)), None);
        assert_eq!(
            resolve_image_path("data:image/png;base64,AAAA", Some(&base)),
            None
        );
        assert_eq!(resolve_image_path("note.txt", Some(&base)), None);
        assert_eq!(
            resolve_image_path("//server/share/img.png", Some(&base)),
            None
        );
        assert_eq!(
            normalize_base_dir(Some(Path::new(""))),
            Some(Path::new("."))
        );
        assert!(canonical_base.ends_with("doc"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("outside.png"), base.join("escape.png")).unwrap();
            assert_eq!(
                resolve_image_path("escape.png", Some(&base)),
                None,
                "symlinks escaping the document directory are rejected"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    const TEST_PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

    fn test_png_data_uri() -> String {
        format!("data:image/png;base64,{TEST_PNG_BASE64}")
    }

    #[test]
    fn decodes_base64_data_uri_images_for_supported_mime_types() {
        use base64::Engine as _;

        let png_uri = test_png_data_uri();
        let png = parse_data_uri_image(&png_uri).expect("base64 PNG");
        assert_eq!(png.source, png_uri);
        assert_eq!(png.image.format, ImageFormat::Png);
        assert_eq!(
            png.image.bytes,
            base64::engine::general_purpose::STANDARD
                .decode(TEST_PNG_BASE64)
                .unwrap()
        );
        assert_eq!(data_uri_natural_size(&png.image), Some((1.0, 1.0)));

        let jpeg_bytes = vec![0xFF, 0xD8, 0xFF, 0xD9];
        let jpeg_uri = format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&jpeg_bytes)
        );
        let jpeg = parse_data_uri_image(&jpeg_uri).expect("base64 JPEG");
        assert_eq!(jpeg.image.format, ImageFormat::Jpeg);
        assert_eq!(jpeg.image.bytes, jpeg_bytes);

        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"></svg>"#;
        let svg_uri = format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(svg)
        );
        let svg_image = parse_data_uri_image(&svg_uri).expect("base64 SVG");
        assert_eq!(svg_image.image.format, ImageFormat::Svg);
        assert_eq!(svg_image.image.bytes.as_slice(), svg.as_bytes());
        assert_eq!(data_uri_natural_size(&svg_image.image), Some((10.0, 20.0)));

        // Data URIs are case-insensitive for the scheme, MIME type and `base64`
        // marker, and accept optional MIME parameters such as charset.
        let upper_uri = format!("DATA:IMAGE/PNG;BASE64,{TEST_PNG_BASE64}");
        let upper = parse_data_uri_image(&upper_uri).expect("uppercase data URI");
        assert_eq!(upper.image.format, ImageFormat::Png);
        let param_uri = format!(
            "data:IMAGE/SVG+XML;charset=utf-8;Base64,{}",
            base64::engine::general_purpose::STANDARD.encode(svg)
        );
        let with_params = parse_data_uri_image(&param_uri).expect("MIME parameters");
        assert_eq!(with_params.image.format, ImageFormat::Svg);
        assert_eq!(with_params.image.bytes.as_slice(), svg.as_bytes());

        // Unpadded base64 and embedded whitespace are tolerated.
        let unpadded = format!(
            "data:image/png;base64,{}",
            TEST_PNG_BASE64.trim_end_matches('=')
        );
        assert_eq!(
            parse_data_uri_image(&unpadded)
                .expect("unpadded base64")
                .image
                .bytes,
            png.image.bytes
        );
        let wrapped = format!(
            "data:image/png;base64,{}\n{}",
            &TEST_PNG_BASE64[..12],
            &TEST_PNG_BASE64[12..]
        );
        assert_eq!(
            parse_data_uri_image(&wrapped)
                .expect("whitespace in base64")
                .image
                .bytes,
            png.image.bytes
        );

        // Other GPUI-supported formats map to their format directly.
        for (mime, format) in [
            ("image/gif", ImageFormat::Gif),
            ("image/webp", ImageFormat::Webp),
            ("image/bmp", ImageFormat::Bmp),
            ("image/tiff", ImageFormat::Tiff),
            ("image/x-icon", ImageFormat::Ico),
            ("image/x-portable-anymap", ImageFormat::Pnm),
        ] {
            let uri = format!("data:{mime};base64,AAEC");
            let decoded = parse_data_uri_image(&uri).unwrap_or_else(|| panic!("{mime}"));
            assert_eq!(decoded.image.format, format);
            assert_eq!(decoded.image.bytes, vec![0, 1, 2]);
        }
    }

    #[test]
    fn decodes_percent_encoded_data_uri_images() {
        let svg_uri = "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20viewBox%3D%220%200%2032%2016%22%3E%3C%2Fsvg%3E";
        let svg = parse_data_uri_image(svg_uri).expect("percent SVG");
        assert_eq!(svg.image.format, ImageFormat::Svg);
        assert_eq!(
            String::from_utf8(svg.image.bytes.clone()).unwrap(),
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 16"></svg>"#
        );
        assert_eq!(data_uri_natural_size(&svg.image), Some((32.0, 16.0)));

        // `+` remains a literal plus in data URIs, and high-bit bytes decode.
        let png_uri = "data:image/png,%89PNG%0D%0A%1A%0A+";
        let png = parse_data_uri_image(png_uri).expect("percent PNG header");
        assert_eq!(png.image.format, ImageFormat::Png);
        assert_eq!(
            png.image.bytes,
            vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, b'+']
        );

        // Percent-escaped base64 characters also decode before base64 decoding.
        let escaped_base64 = format!("data:image/png;base64,{TEST_PNG_BASE64}").replace('+', "%2B");
        let image = parse_data_uri_image(&escaped_base64).expect("percent-escaped base64");
        assert_eq!(image.image.bytes[0], 0x89);
    }

    #[test]
    fn base64_data_uri_limits_apply_after_whitespace_and_escape_decoding() {
        // Exactly 3 input bytes (`AQID`) with whitespace and a percent escape
        // must still be accepted at the exact maximum encoded length.
        assert_eq!(decode_data_uri_base64("AQ\nID", 3), Some(vec![1, 2, 3]));
        assert_eq!(decode_data_uri_base64("AQ%49D", 3), Some(vec![1, 2, 3]));
        assert_eq!(decode_data_uri_base64("AQID\n", 3), Some(vec![1, 2, 3]));
        assert_eq!(decode_data_uri_base64("AQIDAA==", 3), None);
        assert_eq!(decode_data_uri_base64("AQID%", 3), None);
    }

    #[test]
    fn data_uri_decode_cache_reuses_arc_and_labels_stay_short() {
        let uri = test_png_data_uri();
        let first = parse_data_uri_image(&uri).expect("first decode");
        let second = parse_data_uri_image(&uri).expect("cached decode");
        assert!(Arc::ptr_eq(&first, &second));
        let label = data_uri_display_label(&uri);
        assert!(label.starts_with("data:image/png;base64"));
        assert!(label.contains("chars)"));
        assert!(!label.contains(TEST_PNG_BASE64));

        let huge = format!("data:image/png;base64,{}", "A".repeat(100_000));
        let huge_label = data_uri_display_label(&huge);
        assert!(huge_label.len() < 100);
    }

    #[test]
    fn rejects_invalid_unknown_empty_and_oversized_data_uri_images() {
        assert_eq!(MAX_DATA_URI_IMAGE_BYTES, 8 * 1024 * 1024);
        for invalid in [
            "data:",
            "data:image/png",
            "data:image/png;base64",
            "data:image/png;base64,",
            "data:image/svg+xml,",
            "data:;base64,AAAA",
            "data:text/plain;base64,AAAA",
            "data:image/unknown;base64,AAAA",
            "data:image/avif;base64,AAAA",
            "data:image/png;base64,***",
            "data:image/png;base64,A",
            "data:image/svg+xml,%ZZ",
            "data:image/svg+xml,%A",
            "data:image/svg+xml,%",
            "image/png;base64,AAAA",
        ] {
            assert!(
                parse_data_uri_image(invalid).is_none(),
                "should reject {invalid:?}"
            );
            assert_eq!(resolve_preview_image(invalid, None), None);
        }
        assert!(parse_data_uri_image("data:image/svg+xml,%3Csvg%3E%3C%2Fsvg%3E").is_some());
        assert!(resolve_preview_image("https://example.com/a.png", None).is_none());

        let uri = "data:image/png;base64,AAECAwQFBgc=";
        assert!(parse_data_uri_image_with_limit(uri, 8).is_some());
        assert!(parse_data_uri_image_with_limit(uri, 7).is_none());
        // A payload whose encoded length exceeds the equivalent base64 cap is
        // rejected even before decoding.
        let padded = format!("data:image/png;base64,{TEST_PNG_BASE64}");
        assert!(parse_data_uri_image_with_limit(&padded, 10).is_none());
    }

    #[test]
    fn parses_data_uri_images_and_keeps_link_priority() {
        let uri = test_png_data_uri();
        let markdown = format!("![dot]({uri})\n\n[![linked]({uri})](https://example.com)\n");
        let blocks = parse_markdown(&markdown);
        let MdBlock::Paragraph(runs) = &blocks[0] else {
            panic!("expected paragraph, got {:?}", blocks[0]);
        };
        let image = runs[0].image.as_ref().expect("data URI image");
        assert_eq!(image.src, uri);
        assert_eq!(image.alt, "dot");

        let MdBlock::Paragraph(runs) = &blocks[1] else {
            panic!("expected paragraph, got {:?}", blocks[1]);
        };
        let linked = runs
            .iter()
            .find_map(|run| run.image.as_ref().map(|image| (image, run)))
            .expect("linked data URI image");
        assert_eq!(linked.0.src, uri);
        assert_eq!(linked.1.url.as_deref(), Some("https://example.com"));
        assert!(linked.1.style.link);
        assert_eq!(
            image_click_action(linked.1.url.as_deref(), &HashMap::new()),
            ImageClickAction::OpenLink
        );
    }

    #[test]
    fn image_viewer_integrates_data_uri_images_with_natural_size_and_reset() {
        let svg_uri = "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20width%3D%222000%22%20height%3D%221000%22%3E%3C%2Fsvg%3E";
        let data = parse_data_uri_image(svg_uri).expect("data URI SVG");
        let zoomed = ZoomedImage::new(PreviewImageSource::Data(data), "chart".to_string());
        let short_label = data_uri_display_label(svg_uri);
        assert_eq!(zoomed.source_label(), short_label);
        assert!(short_label.starts_with("data:image/svg+xml"));
        assert!(short_label.len() < svg_uri.len());
        assert!(!short_label.contains("svg%20xmlns"));
        assert_eq!(zoomed.natural_size(), Some((2000.0, 1000.0)));

        let viewport = (1000.0, 800.0);
        let mut viewer = ImageViewerState::default();
        viewer.sync_document(Some(Path::new("/doc/note.md")), 1);
        viewer.toggle_image(zoomed.clone());
        assert!(viewer.is_open());
        assert_eq!(viewer.zoomed(), Some(&zoomed));
        assert_eq!(viewer.natural_size(), Some((2000.0, 1000.0)));

        assert!(viewer.apply_scroll_zoom(2.0, None, viewport));
        assert!(viewer.zoom() > 1.0);
        viewer.begin_pan(100.0, 100.0);
        assert!(viewer.drag_pan(180.0, 140.0, viewport));
        viewer.end_pan();
        assert_ne!(viewer.pan(), (0.0, 0.0));
        assert!(viewer.reset_view());
        assert_eq!(viewer.zoom(), 1.0);
        assert_eq!(viewer.pan(), (0.0, 0.0));

        // A freshly decoded copy of the same data URI still toggles closed.
        let same_uri = parse_data_uri_image(svg_uri).expect("data URI SVG again");
        let same = ZoomedImage::new(PreviewImageSource::Data(same_uri), "chart".to_string());
        viewer.toggle_image(same);
        assert!(!viewer.is_open());

        // Document changes and re-renders reset an open data URI overlay too.
        viewer.toggle_image(zoomed);
        assert!(!viewer.sync_document(Some(Path::new("/doc/note.md")), 1));
        assert!(viewer.is_open());
        assert!(viewer.sync_document(Some(Path::new("/doc/note.md")), 2));
        assert!(!viewer.is_open());
    }

    #[test]
    fn image_alt_captures_inline_markup_and_links_survive() {
        let blocks = parse_markdown("![a `b` $x$ c\nd](img.png)\n");
        let MdBlock::Paragraph(runs) = &blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(runs.len(), 1, "{runs:?}");
        let alt = &runs[0].image.as_ref().expect("image").alt;
        for expected in ["a", "b", "x", "c", "d"] {
            assert!(alt.contains(expected), "alt={alt:?}");
        }
        assert!(!alt.contains('$'));

        let blocks = parse_markdown(
            "[![alt](img.png)](https://example.com) and [$\\alpha$](https://example.com/m)",
        );
        let MdBlock::Paragraph(runs) = &blocks[0] else {
            panic!("expected paragraph");
        };
        let image = runs
            .iter()
            .find_map(|run| run.image.as_ref().map(|image| (image, run)))
            .expect("linked image");
        assert_eq!(image.0.src, "img.png");
        assert_eq!(image.1.url.as_deref(), Some("https://example.com"));
        assert!(image.1.style.link);
        let math = runs
            .iter()
            .find_map(|run| run.math.as_ref().map(|math| (math, run)))
            .expect("linked math");
        assert_eq!(math.0.latex, "\\alpha");
        assert_eq!(math.1.url.as_deref(), Some("https://example.com/m"));
        assert!(math.1.style.link);

        let blocks = parse_markdown("[![a $$m$$ *inner*](img.png)](https://outer)");
        let MdBlock::Paragraph(runs) = &blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(runs.len(), 1, "{runs:?}");
        let image = runs[0].image.as_ref().expect("image");
        assert!(image.alt.contains('m'), "alt={:?}", image.alt);
        assert!(image.alt.contains("inner"), "alt={:?}", image.alt);
        assert_eq!(runs[0].url.as_deref(), Some("https://outer"));
    }

    fn zoomed_image(path: &str, alt: &str) -> ZoomedImage {
        ZoomedImage::new(
            PreviewImageSource::File(PathBuf::from(path)),
            alt.to_string(),
        )
    }

    #[test]
    fn image_viewer_toggles_on_click_and_reclick() {
        let mut viewer = ImageViewerState::default();
        viewer.sync_document(Some(Path::new("/doc/note.md")), 1);
        let first = zoomed_image("/doc/a.png", "a");
        let second = zoomed_image("/doc/b.png", "b");

        viewer.toggle_image(first.clone());
        assert!(viewer.is_open());
        assert_eq!(viewer.zoomed(), Some(&first));

        // Clicking a different image switches the enlarged target.
        viewer.toggle_image(second.clone());
        assert_eq!(viewer.zoomed(), Some(&second));

        // Clicking the open image again closes it.
        viewer.toggle_image(second);
        assert!(!viewer.is_open());
        assert_eq!(viewer.zoomed(), None);
    }

    #[test]
    fn image_viewer_escape_and_backdrop_close_the_overlay() {
        let mut viewer = ImageViewerState::default();
        let image = zoomed_image("/doc/a.png", "a");
        viewer.toggle_image(image.clone());
        assert!(viewer.close(), "Escape/backdrop close reports the change");
        assert!(!viewer.is_open());
        assert!(!viewer.close(), "closing twice is a no-op");
    }

    #[test]
    fn image_viewer_resets_on_document_change_and_rerender() {
        let path_a = Path::new("/doc/a.md");
        let path_b = Path::new("/doc/b.md");
        let image = zoomed_image("/doc/a.png", "a");
        let mut viewer = ImageViewerState::default();
        assert!(!viewer.sync_document(Some(path_a), 1));

        viewer.toggle_image(image.clone());
        // Plain re-renders with the same document path and version keep it open.
        assert!(!viewer.sync_document(Some(path_a), 1));
        assert_eq!(viewer.zoomed(), Some(&image));

        // Editing the source bumps the buffer version and resets the overlay.
        assert!(viewer.sync_document(Some(path_a), 2));
        assert!(!viewer.is_open());

        // Switching documents (path change) resets the overlay as well.
        viewer.toggle_image(image.clone());
        assert!(viewer.sync_document(Some(path_b), 2));
        assert!(!viewer.is_open());

        // Explicit reset clears both the overlay and the tracked document key.
        viewer.toggle_image(image);
        viewer.reset();
        assert!(!viewer.is_open());
        assert!(!viewer.sync_document(Some(path_b), 2));
    }

    fn assert_approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-3,
            "expected {expected}, got {actual}"
        );
    }

    fn viewing_image(natural: (f32, f32)) -> ImageViewerState {
        let mut viewer = ImageViewerState::default();
        viewer.toggle_image(zoomed_image("/doc/a.png", "a"));
        viewer.natural_size = Some(natural);
        viewer
    }

    #[test]
    fn image_viewer_reads_svg_dimensions() {
        assert_eq!(
            svg_dimensions_from_text(r#"<svg width="320" height="180"></svg>"#),
            Some((320.0, 180.0))
        );
        assert_eq!(
            svg_dimensions_from_text(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 480" stroke-width="2"></svg>"#
            ),
            Some((640.0, 480.0))
        );
        assert_eq!(
            svg_dimensions_from_text(r#"<svg width="50%" height="50%"></svg>"#),
            None
        );
    }

    #[test]
    fn image_viewer_fit_size_and_pan_clamp() {
        let viewport = (1000.0, 800.0);
        let (w, h) = fit_image_size((2000.0, 1000.0), viewport);
        assert_approx(w, 920.0);
        assert_approx(h, 460.0);
        // Small images are not upscaled at the base zoom.
        assert_eq!(fit_image_size((100.0, 50.0), viewport), (100.0, 50.0));
        // Pan is centered while the image fits, and clamped at the edges once zoomed.
        assert_eq!(
            clamp_image_pan((50.0, 50.0), 1.0, (2000.0, 1000.0), viewport),
            (0.0, 0.0)
        );
        assert_eq!(
            clamp_image_pan((999.0, -999.0), 2.0, (2000.0, 1000.0), viewport),
            (420.0, -60.0)
        );
    }

    #[test]
    fn image_viewer_wheel_zoom_clamps_and_anchors_cursor() {
        let viewport = (1000.0, 800.0);
        let mut viewer = viewing_image((2000.0, 1000.0));

        // Zoom in around a point slightly right of center: the image point under
        // the cursor stays in place and the cursor-relative pan is preserved.
        let cursor = (503.0, 400.0);
        assert!(viewer.apply_scroll_zoom(1.0, Some(cursor), viewport));
        assert_approx(viewer.zoom(), 1.1);
        assert_approx(viewer.pan().0, -0.3);
        assert_approx(viewer.pan().1, 0.0);

        // Clamp to the maximum and minimum zoom bounds.
        for _ in 0..10 {
            viewer.apply_scroll_zoom(20.0, None, viewport);
        }
        assert_approx(viewer.zoom(), IMAGE_VIEWER_MAX_ZOOM);
        for _ in 0..20 {
            viewer.apply_scroll_zoom(-20.0, None, viewport);
        }
        assert_approx(viewer.zoom(), IMAGE_VIEWER_MIN_ZOOM);
        // At the bound, further scrolling in the same direction is a no-op.
        assert!(!viewer.apply_scroll_zoom(-1.0, None, viewport));
    }

    #[test]
    fn image_viewer_drag_pans_clamped_and_resets() {
        let viewport = (1000.0, 800.0);
        let mut viewer = viewing_image((2000.0, 1000.0));
        viewer.zoom_factor = 2.0;

        viewer.begin_pan(100.0, 100.0);
        // Movement below the click threshold does not pan yet.
        assert!(!viewer.drag_pan(101.0, 101.0, viewport));
        assert_eq!(viewer.pan(), (0.0, 0.0));
        assert!(viewer.drag_pan(250.0, 150.0, viewport));
        assert_eq!(viewer.pan(), (150.0, 50.0));
        // Overshooting clamps to the image edges.
        assert!(viewer.drag_pan(2000.0, 2000.0, viewport));
        assert_eq!(viewer.pan(), (420.0, 60.0));
        assert!(viewer.drag_pan(-2000.0, -2000.0, viewport));
        assert_eq!(viewer.pan(), (-420.0, -60.0));
        viewer.end_pan();

        // Viewport resizes clamp the pan as well.
        viewer.clamp_to_viewport((800.0, 800.0));
        assert_eq!(viewer.pan().0, -336.0);

        assert!(viewer.reset_view());
        assert_approx(viewer.zoom(), 1.0);
        assert_eq!(viewer.pan(), (0.0, 0.0));
        assert!(!viewer.reset_view());
    }

    #[test]
    fn image_viewer_drag_suppresses_click_close() {
        let viewport = (1000.0, 800.0);
        let mut viewer = viewing_image((2000.0, 1000.0));

        // A plain click (no drag beyond the threshold) still closes the overlay.
        viewer.begin_pan(10.0, 10.0);
        viewer.drag_pan(11.0, 11.0, viewport);
        viewer.end_pan();
        assert!(!viewer.consume_click_after_pan());

        // A drag suppresses exactly one trailing click.
        viewer.begin_pan(10.0, 10.0);
        viewer.drag_pan(30.0, 10.0, viewport);
        assert!(viewer.consume_click_after_pan());
        assert!(!viewer.consume_click_after_pan());
        viewer.end_pan();
        assert!(!viewer.consume_click_after_pan());

        // Suppression also works when the click is delivered before mouse-up.
        viewer.begin_pan(10.0, 10.0);
        viewer.drag_pan(30.0, 10.0, viewport);
        viewer.end_pan();
        assert!(viewer.consume_click_after_pan());
    }

    #[test]
    fn image_viewer_close_and_document_change_clear_view_transform() {
        let viewport = (1000.0, 800.0);
        let path_a = Path::new("/doc/a.md");
        let path_b = Path::new("/doc/b.md");
        let mut viewer = viewing_image((2000.0, 1000.0));
        viewer.sync_document(Some(path_a), 1);
        viewer.toggle_image(zoomed_image("/doc/a.png", "a"));
        viewer.natural_size = Some((2000.0, 1000.0));
        viewer.apply_scroll_zoom(3.0, None, viewport);
        viewer.begin_pan(10.0, 10.0);
        viewer.drag_pan(40.0, 40.0, viewport);
        assert!(viewer.zoom() > 1.0);

        // A document change closes the overlay and resets the transform.
        assert!(viewer.sync_document(Some(path_b), 1));
        assert!(!viewer.is_open());
        assert_eq!(viewer.zoom(), 1.0);
        assert_eq!(viewer.pan(), (0.0, 0.0));

        // Reopening starts at the fitted view again.
        viewer.toggle_image(zoomed_image("/doc/b.png", "b"));
        viewer.natural_size = Some((2000.0, 1000.0));
        viewer.apply_scroll_zoom(2.0, None, viewport);
        viewer.begin_pan(10.0, 10.0);
        viewer.drag_pan(30.0, 30.0, viewport);
        assert!(viewer.close());
        assert_eq!(viewer.zoom(), 1.0);
        assert_eq!(viewer.pan(), (0.0, 0.0));
        assert!(!viewer.consume_click_after_pan());
    }

    #[test]
    fn linked_images_keep_opening_links_instead_of_zooming() {
        let anchors = HashMap::new();
        assert_eq!(
            image_click_action(Some("https://example.com"), &anchors),
            ImageClickAction::OpenLink
        );
        assert_eq!(
            image_click_action(Some("http://example.com/a.png"), &anchors),
            ImageClickAction::OpenLink
        );
        assert_eq!(
            image_click_action(Some("mailto:user@example.com"), &anchors),
            ImageClickAction::OpenLink
        );
        // Unsafe link schemes are rejected and fall back to local zoom.
        assert_eq!(
            image_click_action(Some("javascript:alert(1)"), &anchors),
            ImageClickAction::Zoom
        );
        assert_eq!(
            image_click_action(Some("file:///etc/passwd"), &anchors),
            ImageClickAction::Zoom
        );
        assert_eq!(image_click_action(None, &anchors), ImageClickAction::Zoom);
    }

    #[test]
    fn display_math_stays_inside_containers() {
        let blocks = parse_markdown("> $$x$$\n\n- $$y$$\n\n| $$z$$ |\n|---|\n| a |\n");
        assert!(
            !blocks
                .iter()
                .any(|block| matches!(block, MdBlock::Math { .. })),
            "{blocks:?}"
        );
        assert!(matches!(
            &blocks[0],
            MdBlock::Quote(paragraphs)
                if paragraphs.iter().flatten().any(|run| run
                    .math
                    .as_ref()
                    .is_some_and(|math| math.display && math.latex == "x"))
        ));
        assert!(matches!(
            &blocks[1],
            MdBlock::ListItem { runs, .. }
                if runs.iter().any(|run| run
                    .math
                    .as_ref()
                    .is_some_and(|math| math.display && math.latex == "y"))
        ));
        assert!(matches!(
            &blocks[2],
            MdBlock::Table(rows)
                if rows[0].cells[0].iter().any(|run| run
                    .math
                    .as_ref()
                    .is_some_and(|math| math.display && math.latex == "z"))
        ));

        // Paragraph-leading display math stays in its paragraph when followed
        // by text, and keeps the destination when wrapped in a link.
        let blocks = parse_markdown("$$x$$ after");
        assert!(matches!(
            &blocks[0],
            MdBlock::Paragraph(runs)
                if runs.len() == 2
                    && runs[0]
                        .math
                        .as_ref()
                        .is_some_and(|math| math.display && math.latex == "x")
                    && runs[1].text.contains("after")
        ));
        let blocks = parse_markdown("[$$x$$](https://example.com)");
        assert!(matches!(
            &blocks[0],
            MdBlock::Paragraph(runs)
                if runs.len() == 1
                    && runs[0]
                        .math
                        .as_ref()
                        .is_some_and(|math| math.display && math.latex == "x")
                    && runs[0].url.as_deref() == Some("https://example.com")
        ));
    }

    #[test]
    fn math_svg_renders_and_cache_reuses_the_image() {
        let font = latex_rust::MathFont::stix_two_math().expect("STIX Two Math");
        let body = math_font_size(false, None);
        let svg = render_math_svg(&font, r"\frac{1}{2}", false, 0x123456, body).expect("svg");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("#123456"));
        assert!(svg.contains("<path"));
        assert!(render_math_svg(&font, r"\frac{1}{", false, 0, body).is_none());
        let first = math_image(r"x^2+\alpha", false, 0, body).expect("math image");
        let second = math_image(r"x^2+\alpha", false, 0, body).expect("cached math image");
        assert!(Arc::ptr_eq(&first, &second));
        let colored = math_image(r"x^2+\alpha", false, 0xFFFFFF, body).expect("colored math image");
        assert!(!Arc::ptr_eq(&first, &colored));
        assert!(math_image(r"\frac{1}{", false, 0, body).is_none());
    }

    #[test]
    fn math_macros_expand_definitions_and_strip_them() {
        let cases = [
            (r"\newcommand{\R}{\mathbb{R}}\R^n", r"\mathbb{R}^n"),
            (r"\newcommand*{\Z}{\mathbb{Z}}\Z", r"\mathbb{Z}"),
            (r"\newcommand\sq{x^2}\sq", r"x^2"),
            (r"\def\half{\frac{1}{2}}\half", r"\frac{1}{2}"),
            (r"\providecommand{\P}{\pi}\P", r"\pi"),
            (
                "\\newcommand{\\R}{\\mathbb{R}}% comment\n\\R",
                r"\mathbb{R}",
            ),
            ("x % comment\n+ y", "x + y"),
            (r"50\% x", r"50\% x"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_expand_braced_and_single_token_arguments() {
        let cases = [
            (
                r"\newcommand{\norm}[1]{\left\|#1\right\|}\norm{v}",
                r"\left\|v\right\|",
            ),
            (r"\newcommand{\pair}[2]{(#1,#2)}\pair{a}{b}", r"(a,b)"),
            (r"\newcommand{\sq}[1]{#1^2}\sq x", "x^2"),
            (
                r"\newcommand{\R}{\mathbb{R}}\newcommand{\Rn}{\R^n}\Rn",
                r"\mathbb{R}^n",
            ),
            (
                r"\newcommand{\swap}[2]{#2+#1}\swap{\alpha}{#1}",
                r"#1+\alpha",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_expand_optional_default_arguments() {
        let cases = [
            (r"\newcommand{\pair}[2][d]{(#1,#2)}\pair{a}", "(d,a)"),
            (r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[o]{a}", "(o,a)"),
            (r"\newcommand{\pair}[2][d]{(#1,#2)}\pair [o] {a}", "(o,a)"),
            (r"\newcommand*{\pair}[2][d]{(#1,#2)}\pair{a}", "(d,a)"),
            (r"\renewcommand{\pair}[2][d]{(#1,#2)}\pair[o]{a}", "(o,a)"),
            (r"\providecommand{\pair}[2][d]{(#1,#2)}\pair{a}", "(d,a)"),
            (r"\newcommand{\foo}[1][d]{#1}\foo", "d"),
            (r"\newcommand{\foo}[1][d]{#1}\foo[o]", "o"),
            (r"\newcommand{\foo}[1][]{x#1y}\foo", "xy"),
            (
                r"\newcommand{\triple}[3][d]{(#1,#2,#3)}\triple[o]{a}{b}",
                "(o,a,b)",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_handle_nested_and_escaped_optional_arguments() {
        let cases = [
            (r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[[x]]{a}", "([x],a)"),
            (
                r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[a\]b]{c}",
                r"(a\]b,c)",
            ),
            (
                r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[{a]b}]{c}",
                "({a]b},c)",
            ),
            (r"\newcommand{\pair}[2][[d]]{(#1,#2)}\pair{a}", "([d],a)"),
            (r"\newcommand{\pair}[2][d\]]{(#1,#2)}\pair{a}", r"(d\],a)"),
            (r"\newcommand{\foo}[1][{[d]}]{#1}\foo", "{[d]}"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_expand_nested_optional_arguments() {
        let cases = [
            (
                r"\newcommand{\pair}[2][d]{(#1,#2)}\newcommand{\wrap}[1]{\pair[#1]{z}}\wrap{x}",
                "(x,z)",
            ),
            (
                r"\newcommand{\pair}[2][d]{(#1,#2)}\newcommand{\w}{w}\pair[\w]{a}",
                "(w,a)",
            ),
            (
                r"\newcommand{\pair}[2][d]{(#1,#2)}\newcommand{\id}[1]{#1}\pair[\id{a}]{b}",
                "(a,b)",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_reject_malformed_optional_arguments_safely() {
        for input in [
            r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[d{a}",
            r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[a]{b",
            r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[a]",
            r"\newcommand{\pair}[2][d]{(#1,#2)}\pair",
            r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[]",
            r"\newcommand{\pair}[2][d]{(#1,#2",
            r"\newcommand{\pair}[0][d]{x}\pair",
            r"\newcommand{\pair}[1][d]{#2}\pair{a}",
            r"\newcommand{\pair}[2][d][x]{#1#2}\pair{a}",
            r"\newcommand{\pair}[x][d]{#1}\pair{a}",
            r"\newcommand{\pair}[2][a}b]{(#1,#2)}\pair{a}",
            r"\newcommand{\pair}[2][{a]{(#1,#2)}\pair{a}",
        ] {
            assert_eq!(expand_math_macros(input), None, "input: {input}");
        }
    }

    #[test]
    fn math_macros_apply_limits_to_optional_arguments() {
        assert_eq!(
            expand_math_macros(r"\newcommand{\loop}[1][x]{\loop[#1]}\loop"),
            None
        );
        assert_eq!(
            expand_math_macros(r"\newcommand{\a}[1][x]{\b[#1]}\newcommand{\b}[1][x]{\a[#1]}\a"),
            None
        );
        assert_eq!(
            expand_math_macros(r"\newcommand{\dup}[1][x]{\dup[#1#1]}\dup"),
            None
        );
        let oversized_opt = format!(
            r"\newcommand{{\id}}[1][d]{{#1}}\id[{}]",
            "y".repeat(MAX_MATH_MACRO_ARG_BYTES + 1)
        );
        assert_eq!(expand_math_macros(&oversized_opt), None);
        let oversized_default = format!(
            r"\newcommand{{\id}}[1][{}]{{#1}}\id",
            "z".repeat(MAX_MATH_MACRO_ARG_BYTES + 1)
        );
        assert_eq!(expand_math_macros(&oversized_default), None);
        let large = "w".repeat(MAX_MATH_MACRO_TOTAL_ARG_BYTES / 4);
        let total_overflow = format!(
            r"\newcommand{{\five}}[5][{large}]{{#1#2#3#4#5}}\five{{{}}}{{{}}}{{{}}}{{{}}}",
            large, large, large, large
        );
        assert_eq!(expand_math_macros(&total_overflow), None);
        let default_output = format!(
            r"\newcommand{{\big}}[1][{}]{{#1#1#1#1#1}}\big",
            "q".repeat(MAX_MATH_MACRO_ARG_BYTES)
        );
        assert_eq!(expand_math_macros(&default_output), None);
    }

    #[test]
    fn math_macros_support_renewcommand_and_providecommand() {
        let cases = [
            (r"\newcommand{\x}{a}\renewcommand{\x}{b}\x", "b"),
            (r"\providecommand{\x}{a}\renewcommand{\x}{b}\x", "b"),
            (r"\newcommand{\x}{a}\providecommand{\x}{b}\x", "a"),
            (r"\renewcommand{\y}{c}\y", "c"),
            (
                r"\newcommand{\x}{a}\renewcommand{\x}{b}\providecommand{\x}{c}\x",
                "b",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_leave_undefined_and_supported_commands_untouched() {
        for input in [
            r"\unknown{x} + \alpha",
            r"\frac{1}{2}",
            r"\text{hello}",
            r"\\[4pt]",
        ] {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(input),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_reject_recursion_and_unsupported_definitions_safely() {
        for input in [
            r"\newcommand{\loop}{\loop}\loop",
            r"\newcommand{\a}{\b}\newcommand{\b}{\a}\a",
            r"\def\foo#2{bar}\foo{x}",
            r"\edef\foo#2{bar}\foo{x}",
            r"\xdef\foo#1{#2}\foo{x}",
            r"\def\loop{\loop}\edef\a{\loop}",
            r"\edef\foo",
            r"\xdef{\foo}{x}",
            r"\edef\foo{x",
            r"\newcommand{\f}[1]{#1}\f",
            r"\newcommand{\bad}[1]{#2}",
        ] {
            assert_eq!(expand_math_macros(input), None, "input: {input}");
        }
    }

    #[test]
    fn math_macros_expand_def_with_parameters() {
        let cases = [
            (r"\def\foo#1{bar #1}\foo{x}", "bar x"),
            (r"\gdef\foo#1{bar #1}\foo{x}", "bar x"),
            (r"\def\pair#1#2{(#1,#2)}\pair{a}{b}", "(a,b)"),
            (r"\def\sq#1{#1^2}\sq x", "x^2"),
            (r"\def\swap#1#2{#2+#1}\swap{\alpha}{\beta}", r"\beta+\alpha"),
            (r"\def\wrap#1{[#1]}\wrap{a{b}c}", "[a{b}c]"),
            (r"\def\id#1{(#1)}\id{\frac{1}{2}}", r"(\frac{1}{2})"),
            (r"\def\foo#1#2{#1-#2}\foo\alpha\beta", r"\alpha-\beta"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_expand_edef_and_xdef_at_definition_time() {
        let cases = [
            (r"\def\a{x}\edef\b{\a}\def\a{y}\b", "x"),
            (r"\def\a{x}\xdef\b{\a^2}\def\a{y}\b", "x^2"),
            (
                r"\newcommand{\R}{\mathbb{R}}\edef\RR{\R}\def\R{Z}\RR",
                r"\mathbb{R}",
            ),
            (r"\def\a{x}\edef\foo#1{[\a #1]}\def\a{y}\foo{z}", "[x z]"),
            (r"\newcommand{\f}[1]{(#1)}\xdef\g#1{\f{#1}}\g{x}", "(x)"),
            (r"\edef\b{\unknown}\b", r"\unknown"),
            (r"\def\a{1}\xdef\a{2}\a", "2"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
        let blocks =
            parse_markdown("$$\n\\def\\a{x}\\edef\\b{\\a}\\def\\a{y}\n$$\n\nInline $\\b$.\n");
        let MdBlock::Paragraph(runs) = &blocks[1] else {
            panic!("expected paragraph, got {:?}", blocks[1]);
        };
        let maths: Vec<&str> = runs
            .iter()
            .filter_map(|run| run.math.as_ref().map(|math| math.latex.as_str()))
            .collect();
        assert_eq!(maths, vec!["x"]);
    }

    #[test]
    fn math_macros_expand_def_with_delimited_parameters() {
        let cases = [
            (r"\def\pair#1,#2{(#1)(#2)}\pair a,b", "(a)(b)"),
            (
                r"\def\pair#1,#2{(#1,#2)}\pair\alpha,\beta",
                r"(\alpha,\beta)",
            ),
            (r"\def\pair#1;#2|{(#1)(#2)}\pair x;y|", "(x)(y)"),
            (r"\def\rest#1;{(#1)}\rest{a;b};", "({a;b})"),
            (r"\def\rest#1;{(#1)}\rest a\,b;", r"(a\,b)"),
            (r"\def\trim#1.{#1}\trim abc.", "abc"),
            (r"\def\foo x{bar}\foo x", "bar"),
            (r"\gdef\foo x{bar}\foo x", "bar"),
            (r"\def\foo a#1{[#1]}\foo ax", "[x]"),
            (r"\def\foo a#1{[#1]}\foo a{x}", "[x]"),
            (r"\def\pair a#1,#2{(#1,#2)}\pair ax,b", "(x,b)"),
            (r"\def\foo,#1{<#1>}\foo,a", "<a>"),
            (r"\def\foo#1\,{<#1>}\foo a\,b", "<a>b"),
            (r"\def\pair#1\;#2{(#1|#2)}\pair a\;b", "(a|b)"),
            (r"\def\esc#1\{{<#1>}\esc a\{b", "<a>b"),
            (r"\def\pct#1\%{[#1]}\pct a\%b", "[a]b"),
            (r"\def\foo#1\,{<#1>}\foo {a\,b}\,c", "<{a\\,b}>c"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_apply_limits_to_def_parameters() {
        assert_eq!(expand_math_macros(r"\def\loop#1{\loop{#1}}\loop{x}"), None);
        assert_eq!(expand_math_macros(r"\def\dup#1{\dup{#1#1}}\dup{x}"), None);
        let oversized = format!(
            r"\def\id#1{{#1}}\id{{{}}}",
            "y".repeat(MAX_MATH_MACRO_ARG_BYTES + 1)
        );
        assert_eq!(expand_math_macros(&oversized), None);
        let oversized_delimited = format!(
            r"\def\id#1,{{#1}}\id {},",
            "z".repeat(MAX_MATH_MACRO_ARG_BYTES + 1)
        );
        assert_eq!(expand_math_macros(&oversized_delimited), None);
        let large = "w".repeat(MAX_MATH_MACRO_TOTAL_ARG_BYTES / 4);
        let total_overflow = format!(
            r"\def\five#1#2#3#4#5{{#1#2#3#4#5}}\five{{{}}}{{{}}}{{{}}}{{{}}}{{{}}}",
            large, large, large, large, large
        );
        assert_eq!(expand_math_macros(&total_overflow), None);
    }

    #[test]
    fn math_macros_reject_invalid_def_parameter_text_safely() {
        for input in [
            r"\def\foo#2{bar}\foo{x}",
            r"\def\foo#0{bar}",
            r"\def\foo#1#1{bar}",
            r"\def\foo#1,",
            r"\def\foo#1,{#2}\foo{a},",
            r"\def\foo#1{bar",
            r"\def\foo#1,{bar}\foo{a}",
            r"\def\foo#1\,{bar}\foo a",
            r"\def\foo#1\alpha{bar}\foo a\alphab",
            r"\def\foo#1}{bar}",
            r"\def\foo#1{bar#0}\foo{x}",
            r"\def\foo#1{bar#2}\foo{x}",
            r"\def\foo x{bar}\foo y",
            r"\def\foo x{bar}\foo",
        ] {
            assert_eq!(expand_math_macros(input), None, "input: {input}");
        }
    }

    #[test]
    fn math_macros_reject_exponential_argument_amplification_and_oversized_args() {
        assert_eq!(
            expand_math_macros(r"\newcommand{\dup}[1]{\dup{#1#1}}\dup{x}"),
            None
        );
        let amplified = format!(
            r"\newcommand{{\dup}}[1]{{\dup{{#1#1}}}}\dup{{{}}}",
            "x".repeat(4096)
        );
        assert_eq!(expand_math_macros(&amplified), None);
        let oversized_arg = format!(
            r"\newcommand{{\id}}[1]{{#1}}\id{{{}}}",
            "y".repeat(MAX_MATH_MACRO_ARG_BYTES + 1)
        );
        assert_eq!(expand_math_macros(&oversized_arg), None);
        let large_args: Vec<String> = (0..5)
            .map(|_| "z".repeat(MAX_MATH_MACRO_TOTAL_ARG_BYTES / 4))
            .collect();
        let total_arg_overflow = format!(
            r"\newcommand{{\five}}[5]{{#1#2#3#4#5}}\five{{{}}}{{{}}}{{{}}}{{{}}}{{{}}}",
            large_args[0], large_args[1], large_args[2], large_args[3], large_args[4]
        );
        assert_eq!(expand_math_macros(&total_arg_overflow), None);
        let args = vec!["abc".to_string()];
        assert_eq!(substitute_math_macro_body("#1#1", &args, 5), None);
        assert_eq!(
            substitute_math_macro_body("#1#1", &args, 6).as_deref(),
            Some("abcabc")
        );
    }

    #[test]
    fn math_macros_expand_let_aliases() {
        let cases = [
            (r"\let\R=\mathbb\R{R}", r"\mathbb{R}"),
            (
                r"\newcommand{\R}{\mathbb{R}}\let\RR=\R\RR^2",
                r"\mathbb{R}^2",
            ),
            (r"\newcommand{\R}{\mathbb{R}}\let\RR\R\RR", r"\mathbb{R}"),
            (
                r"\newcommand{\R}{\mathbb{R}}\let\RR = \R \RR",
                r"\mathbb{R}",
            ),
            (
                r"\newcommand{\R}{\mathbb{R}}\let\A=\R\let\B=\A\B",
                r"\mathbb{R}",
            ),
            (
                r"\newcommand{\pair}[2]{(#1,#2)}\let\p=\pair\p{a}{b}",
                "(a,b)",
            ),
            (
                r"\newcommand{\pair}[2][d]{(#1,#2)}\let\p=\pair\p[o]{a}",
                "(o,a)",
            ),
            (r"\let\foo=\bar\foo", r"\bar"),
            (r"\let\empty=\R", ""),
            (r"\newcommand{\R}{a}\let\A=\R\renewcommand{\R}{b}\A\R", "ab"),
            (r"\let\plus=+\plus x", "+ x"),
            (r"\let\minus=-\minus x", "- x"),
            (r"\let\ident=x\ident", "x"),
            (r"\let\pct=\%\pct", r"\%"),
            (r"\let\amp=\&\amp", r"\&"),
            (r"\let\comma=\,a\comma b", r"a\, b"),
            (r"\let\open=\{a\open b", r"a\{ b"),
            (r"\let\brk=\\a\brk b", r"a\\ b"),
            (r"\let\pct\%\pct", r"\%"),
            (r"\let\a=+\let\b=\a\b", "+"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_reject_let_cycles_and_malformed_syntax() {
        for input in [
            r"\let\a=\b\let\b=\a\a",
            r"\let\a=\a\a",
            r"\newcommand{\a}{\b}\let\b=\a\b",
            r"\let",
            r"\let\a",
            r"\let\a=",
            r"\let\a=&",
            r"\let\a x",
            r"\let\a=\ ",
            r"\let\a == \b\a",
            r"\let\a = ",
            r"\let\a ==",
            r"\let\a={",
            r"\let\a b",
            r"\let\a=\",
        ] {
            assert_eq!(expand_math_macros(input), None, "input: {input}");
        }
    }

    #[test]
    fn math_macros_expand_simple_newenvironment() {
        let cases = [
            (
                r"\newenvironment{boxed}{[}{]}\begin{boxed}x\end{boxed}",
                "[x]",
            ),
            (
                r"\newenvironment{boxed}{[}{]}\begin{boxed}\end{boxed}",
                "[]",
            ),
            (
                r"\newenvironment{wrap}[1]{\left(#1\right)}{}\begin{wrap}x\end{wrap}",
                r"\left(x\right)",
            ),
            (
                r"\newenvironment{box}[2]{[#1|#2]}{}\begin{box}{a}{b}\end{box}",
                "[a|b]",
            ),
            (
                r"\newenvironment{box}[2][d]{(#1,#2)}{}\begin{box}{a}\end{box}",
                "(d,a)",
            ),
            (
                r"\newenvironment{box}[2][d]{(#1,#2)}{}\begin{box}[o]{a}\end{box}",
                "(o,a)",
            ),
            (r"\newenvironment{sq}[1]{#1^2}{}\begin{sq}x\end{sq}", "x^2"),
            (
                r"\newenvironment{my-env*}{a}{b}\begin{my-env*}x\end{my-env*}",
                "axb",
            ),
            (
                r"\newcommand{\R}{\mathbb{R}}\newenvironment{box}{[}{]}\begin{box}\R\end{box}",
                r"[\mathbb{R}]",
            ),
            (
                r"\newenvironment{outer}{<}{>}\newenvironment{inner}{[}{]}\begin{outer}a\begin{inner}b\end{inner}c\end{outer}",
                "<a[b]c>",
            ),
            (
                r"\newenvironment{same}{a}{b}\begin{same}x\begin{same}y\end{same}z\end{same}",
                "axaybzb",
            ),
            (
                r"\newcommand{\L}{[}\newenvironment{box}{\L}{]}\begin{box}x\end{box}",
                "[x]",
            ),
            (
                "\\newenvironment{box}{a% comment\n}{b}\\begin{box}x\\end{box}",
                "axb",
            ),
            (
                r"\newenvironment{foo}{a}{b}\begin{bar}x\end{bar}",
                r"\begin{bar}x\end{bar}",
            ),
            (
                r"\newenvironment{box}{[}{]}\renewenvironment{box}{(}{)}\begin{box}x\end{box}",
                "(x)",
            ),
            (r"\renewenvironment{box}{[}{]}\begin{box}x\end{box}", "[x]"),
            (
                r"\renewenvironment{box}[2][d]{(#1,#2)}{}\begin{box}{a}\end{box}",
                "(d,a)",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(
                expand_math_macros(input).as_deref(),
                Some(expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn math_macros_reject_malformed_newenvironment_safely() {
        for input in [
            r"\newenvironment{foo}{a}",
            r"\newenvironment{foo}{a}{b",
            r"\newenvironment{foo}{a}{b}\begin{foo}x",
            r"\newenvironment{foo}{a}{b}\begin{foo}",
            r"\newenvironment{foo}{a}{b}\end{foo}",
            r"\newenvironment{foo}{a}{b}\begin{foo}\begin{foo}x\end{foo}",
            r"\newenvironment{foo}{a}{b}\begin{foo}x\end{foo}\end{foo}",
            r"\newenvironment{foo}{a}{#1}\begin{foo}x\end{foo}",
            r"\newenvironment{foo}[1]{#2}{}\begin{foo}x\end{foo}",
            r"\newenvironment{foo}[1]{#1}{}\begin{foo}",
            r"\newenvironment{}{a}{b}\begin{}x\end{}",
            r"\newenvironment{bad name}{a}{b}",
            r"\newenvironment{foo}[x]{a}{b}",
            r"\newenvironment{foo}[0][d]{a}{b}",
            r"\newenvironment{foo}[1]{#1}{#1}\begin{foo}x\end{foo}",
            r"\newenvironment{loop}{\begin{loop}}{}\begin{loop}\end{loop}",
            r"\renewenvironment{foo}{a}",
            r"\renewenvironment{foo}{a}{b",
            r"\renewenvironment{foo}{a}{b}\begin{foo}x",
            r"\renewenvironment{foo}{a}{b}\end{foo}",
            r"\renewenvironment{foo}[1]{#1}{#2}\begin{foo}x\end{foo}",
            r"\renewenvironment{loop}{\begin{loop}}{}\begin{loop}\end{loop}",
        ] {
            assert_eq!(expand_math_macros(input), None, "input: {input}");
        }
    }

    #[test]
    fn math_macros_apply_limits_to_newenvironment_arguments() {
        let oversized = format!(
            r"\newenvironment{{id}}[1]{{#1}}{{}}\begin{{id}}{{{}}}\end{{id}}",
            "y".repeat(MAX_MATH_MACRO_ARG_BYTES + 1)
        );
        assert_eq!(expand_math_macros(&oversized), None);
        let large = "w".repeat(MAX_MATH_MACRO_TOTAL_ARG_BYTES / 4);
        let total_overflow = format!(
            r"\newenvironment{{five}}[5]{{#1#2#3#4#5}}{{}}\begin{{five}}{{{}}}{{{}}}{{{}}}{{{}}}{{{}}}\end{{five}}",
            large, large, large, large, large
        );
        assert_eq!(expand_math_macros(&total_overflow), None);
        let default_output = format!(
            r"\newenvironment{{big}}[1][{}]{{#1#1#1#1#1}}{{}}\begin{{big}}\end{{big}}",
            "q".repeat(MAX_MATH_MACRO_ARG_BYTES)
        );
        assert_eq!(expand_math_macros(&default_output), None);
    }

    #[test]
    fn math_macros_keep_table_safe_for_let_and_newenvironment_failures() {
        let mut table = MathMacroTable::default();
        let mut bad_let = String::from(r"\let\R");
        expand_latex_with_table(&mut bad_let, &mut table);
        assert_eq!(bad_let, r"\let\R");
        assert!(table.defs.is_empty());
        let mut bad_env = String::from(r"\newenvironment{box}{a}{b}\begin{box}x");
        expand_latex_with_table(&mut bad_env, &mut table);
        assert_eq!(bad_env, r"\newenvironment{box}{a}{b}\begin{box}x");
        assert!(table.envs.is_empty());
        let mut ok_env = String::from(r"\newenvironment{box}{[}{]}\begin{box}x\end{box}");
        expand_latex_with_table(&mut ok_env, &mut table);
        assert_eq!(ok_env, "[x]");
        assert!(table.envs.contains_key("box"));
        let mut ok_let = String::from(r"\let\A=\mathbb\A{R}");
        expand_latex_with_table(&mut ok_let, &mut table);
        assert_eq!(ok_let, r"\mathbb{R}");
        let mut bad_renew = String::from(r"\renewenvironment{box}{a}{b}\begin{box}x");
        expand_latex_with_table(&mut bad_renew, &mut table);
        assert_eq!(bad_renew, r"\renewenvironment{box}{a}{b}\begin{box}x");
        assert_eq!(table.envs["box"].begin, "[");
        let mut renew_char =
            String::from(r"\renewenvironment{box}{(}{)}\let\plus=+\begin{box}\plus\end{box}");
        expand_latex_with_table(&mut renew_char, &mut table);
        assert_eq!(renew_char, "(+)");
        assert_eq!(table.envs["box"].begin, "(");
    }

    #[test]
    fn math_macros_share_let_and_newenvironment_across_document_math() {
        let blocks = parse_markdown(
            "$$\n\\let\\RR=\\mathbb\n\\RR{R}\n$$\n\nInline $\\newenvironment{box}{[}{]}\\begin{box}x\\end{box}$.\n",
        );
        match &blocks[0] {
            MdBlock::Math { latex } => assert_eq!(latex.trim(), r"\mathbb{R}"),
            other => panic!("expected display math, got {other:?}"),
        }
        let MdBlock::Paragraph(runs) = &blocks[1] else {
            panic!("expected paragraph, got {:?}", blocks[1]);
        };
        let maths: Vec<&str> = runs
            .iter()
            .filter_map(|run| run.math.as_ref().map(|math| math.latex.as_str()))
            .collect();
        assert_eq!(maths, vec!["[x]"]);

        let blocks = parse_markdown(
            "$$\n\\renewenvironment{box}{[\\plus}{\\plus]}\\let\\plus=+\n$$\n\nInline $\\begin{box}x\\end{box}$.\n",
        );
        match &blocks[0] {
            MdBlock::Math { latex } => assert_eq!(latex.trim(), ""),
            other => panic!("expected display math, got {other:?}"),
        }
        let MdBlock::Paragraph(runs) = &blocks[1] else {
            panic!("expected paragraph, got {:?}", blocks[1]);
        };
        let maths: Vec<&str> = runs
            .iter()
            .filter_map(|run| run.math.as_ref().map(|math| math.latex.as_str()))
            .collect();
        assert_eq!(maths, vec!["[+x+]"]);
    }

    #[test]
    fn math_macros_keep_table_safe_without_clone_fast_path() {
        let mut table = MathMacroTable::default();
        let mut definition = String::from(r"\newcommand{\R}{\mathbb{R}}");
        expand_latex_with_table(&mut definition, &mut table);
        assert!(definition.is_empty());
        assert!(table.defs.contains_key("R"));
        let mut plain = String::from("x % comment\n+ y");
        expand_latex_with_table(&mut plain, &mut table);
        assert_eq!(plain, "x + y");
        assert_eq!(table.defs.len(), 1);
        let mut assigned = String::from(r"\newcommand{\R}{\mathbf{R}}\newcommand{\bad}[1]{#2}\R");
        expand_latex_with_table(&mut assigned, &mut table);
        assert_eq!(
            assigned,
            r"\newcommand{\R}{\mathbf{R}}\newcommand{\bad}[1]{#2}\R"
        );
        assert_eq!(table.defs["R"].body, r"\mathbb{R}");
    }

    #[test]
    fn math_macros_comment_split_definitions_do_not_poison_table() {
        let mut table = MathMacroTable::default();
        let mut split = String::from("\\newcom%x\nmand{\\R}{X}\\edef");
        expand_latex_with_table(&mut split, &mut table);
        assert_eq!(split, "\\newcom%x\nmand{\\R}{X}\\edef");
        assert!(table.defs.is_empty());
        let mut split_def = String::from("% comment\n\\de%x\nf\\R{X}\\edef");
        expand_latex_with_table(&mut split_def, &mut table);
        assert_eq!(split_def, "% comment\n\\de%x\nf\\R{X}\\edef");
        assert!(table.defs.is_empty());
        let mut later = String::from(r"\R");
        expand_latex_with_table(&mut later, &mut table);
        assert_eq!(later, r"\R");

        let blocks = parse_markdown(
            "$$\n\\newcom%x\nmand{\\R}{X}\\edef\n$$\n\n$\\R$ and $\\newcommand{\\R}{\\mathbb{R}}\\R$\n",
        );
        let MdBlock::Paragraph(runs) = &blocks[1] else {
            panic!("expected paragraph, got {:?}", blocks[1]);
        };
        let maths: Vec<&str> = runs
            .iter()
            .filter_map(|run| run.math.as_ref().map(|math| math.latex.as_str()))
            .collect();
        assert_eq!(maths, vec!["\\R", r"\mathbb{R}"]);
    }

    #[test]
    fn math_macros_expand_across_inline_and_display_math_in_a_document() {
        let blocks = parse_markdown(
            "$$\n\\newcommand{\\vec}[1]{\\mathbf{#1}}\\vec{v}\n$$\n\nInline $\\vec{w} + 1$ and $\\newcommand{\\R}{\\mathbb{R}}\\R$.\n",
        );
        match &blocks[0] {
            MdBlock::Math { latex } => assert_eq!(latex.trim(), r"\mathbf{v}"),
            other => panic!("expected display math, got {other:?}"),
        }
        let MdBlock::Paragraph(runs) = &blocks[1] else {
            panic!("expected paragraph, got {:?}", blocks[1]);
        };
        let maths: Vec<&str> = runs
            .iter()
            .filter_map(|run| run.math.as_ref().map(|math| math.latex.as_str()))
            .collect();
        assert_eq!(maths, vec![r"\mathbf{w} + 1", r"\mathbb{R}"]);
        let failed = parse_markdown(r"$\newcommand{\loop}{\loop}\loop$");
        let MdBlock::Paragraph(runs) = &failed[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(
            runs[0].math.as_ref().map(|math| math.latex.as_str()),
            Some(r"\newcommand{\loop}{\loop}\loop")
        );
    }

    #[test]
    fn math_macros_share_optional_definitions_across_document_math() {
        let blocks = parse_markdown(
            "$$\n\\newcommand{\\pair}[2][d]{(#1,#2)}\\pair{a}\n$$\n\nInline $\\pair[o]{b}$.\n",
        );
        match &blocks[0] {
            MdBlock::Math { latex } => assert_eq!(latex.trim(), "(d,a)"),
            other => panic!("expected display math, got {other:?}"),
        }
        let MdBlock::Paragraph(runs) = &blocks[1] else {
            panic!("expected paragraph, got {:?}", blocks[1]);
        };
        let maths: Vec<&str> = runs
            .iter()
            .filter_map(|run| run.math.as_ref().map(|math| math.latex.as_str()))
            .collect();
        assert_eq!(maths, vec!["(o,b)"]);
    }

    #[test]
    fn macro_math_renders_through_normalizer_and_rejects_recursion() {
        let font = latex_rust::MathFont::stix_two_math().expect("STIX Two Math");
        let body = math_font_size(false, None);
        for input in [
            r"\newcommand{\R}{\mathbb{R}}\R^n",
            r"\newcommand{\v}{\bm{x}}\v",
            r"\newcommand{\pair}[2]{(#1,#2)}\pair{a}{b}",
            r"\newcommand{\pair}[2][d]{(#1,#2)}\pair{a}",
            r"\def\foo#1{bar #1}\foo{x}",
            r"\def\pair#1,#2{(#1,#2)}\pair a,b",
            r"\let\R=\mathbb\R{R}",
            r"\newcommand{\R}{\mathbb{R}}\let\RR=\R\RR^n",
            r"\newenvironment{box}{[}{]}\begin{box}x\end{box}",
            r"\newenvironment{box}[1]{(#1)^2}{}\begin{box}{x}\end{box}",
            r"\renewenvironment{box}{[}{]}\begin{box}x\end{box}",
            r"\let\plus=+\plus x",
            r"\def\foo a#1{[#1]}\foo ax",
            r"\def\foo#1\,{<#1>}\foo a\,b",
            r"\edef\foo{x^2}\foo",
            r"\xdef\foo{\frac{1}{2}}\foo",
        ] {
            let svg = render_math_svg(&font, input, false, 0, body)
                .unwrap_or_else(|| panic!("expected SVG for {input}"));
            assert!(svg.contains("<svg"), "missing svg root for {input}");
            assert!(svg.contains("<path"), "missing glyph paths for {input}");
        }
        for input in [
            r"\newcommand{\loop}{\loop}\loop",
            r"\newcommand{\a}{\b}\newcommand{\b}{\a}\a",
            r"\def\foo#2{bar}\foo{x}",
            r"\def\pair#1,{(#1)}\pair x",
            r"\newcommand{\pair}[2][d]{(#1,#2)}\pair[a]",
            r"\let\a=\b\let\b=\a\a",
            r"\newenvironment{box}{a}{b}\begin{box}x",
        ] {
            assert!(
                render_math_svg(&font, input, false, 0, body).is_none(),
                "expected fallback for {input}"
            );
        }
        let first =
            math_image(r"\newcommand{\R}{\mathbb{R}}\R", false, 0, body).expect("macro math image");
        let second = math_image(r"\newcommand{\R}{\mathbb{R}}\R", false, 0, body)
            .expect("cached macro math image");
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn math_normalizer_leaves_supported_latex_untouched() {
        let supported = [
            r"\frac{1}{2}",
            r"\dfrac{1}{2}",
            r"\tfrac{1}{2}",
            r"\binom{n}{k}",
            r"\text{hello world}",
            r"\textrm{abc}",
            r"\mathbf{x}",
            r"\operatorname{argmax}",
            r"\displaystyle \frac{1}{2}",
            r"\begin{aligned} a &= b \\ c &= d \end{aligned}",
            r"\begin{cases} x & x>0 \\ -x & x\le 0 \end{cases}",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            r"a \, b \; c \! d \quad e",
            r"\left( \frac{1}{2} \right)",
            r"\sum_{i=1}^n i",
            r"\sqrt[3]{x}",
            r"\mathbb{R}^n",
            r"\xrightarrow{f}",
            r"\xleftarrow[g]{f}",
            r"\overbrace{a+b}",
            r"\underbrace{a+b}",
            r"\begin{array}{lcr} a & b & c \end{array}",
            r"\ref{eq:1}",
        ];
        for input in supported {
            assert_eq!(normalize_math_latex(input), input, "input: {input}");
        }
    }

    #[test]
    fn math_normalizer_rewrites_unsupported_constructs() {
        let cases = [
            (r"\bm{x}", r"\boldsymbol{x}"),
            (r"\bm x", r"\boldsymbol x"),
            (r"\textnormal{abc}", r"\text{abc}"),
            (r"\textup{abc}", r"\text{abc}"),
            (r"\textmd{abc}", r"\text{abc}"),
            (r"\lbrace x \rbrace", r"\{ x \}"),
            (r"\lbrack x \rbrack", r"[ x ]"),
            (r"\lparen x \rparen", r"( x )"),
            (r"\left( a \middle| b \right)", r"\left( a | b \right)"),
            (r"\mathnormal{x}", r"{x}"),
            (r"\mathrel{:=}", r"{:=}"),
            (r"\mathbin{\cdot}", r"{\cdot}"),
            (
                r"\mathop{\mathrm{argmax}}\limits_{x}",
                r"{\mathrm{argmax}}\limits_{x}",
            ),
            (r"\mathclap{x}", r"{x}"),
            (r"\smash[b]{x}", r"{x}"),
            (r"\smash{x}", r"{x}"),
            (r"\rlap{x}", r"{x}"),
            (r"\thinspace", r"\,"),
            (r"\medspace", r"\:"),
            (r"\thickspace", r"\;"),
            (r"\negthinspace", r"\!"),
            (r"\enspace", r"\hspace{0.5em}"),
            (r"\space", r"\ "),
            (r"\degree", r"^{\circ}"),
            (r"\argmax_{x}", r"\operatorname{argmax}_{x}"),
            (r"\argmin_{x}", r"\operatorname{argmin}_{x}"),
            (r"a \bmod b", r"a \operatorname{mod} b"),
            (r"\pmod{n}", r"\quad(\operatorname{mod}\ {n})"),
            (r"\pod{n}", r"\quad({n})"),
            (r"\pmod n", r"\quad(\operatorname{mod}\ {n})"),
            (r"\pod n", r"\quad({n})"),
            (r"\pmod 2", r"\quad(\operatorname{mod}\ {2})"),
            (r"\pod\alpha", r"\quad({\alpha})"),
            (r"\pmod \alpha", r"\quad(\operatorname{mod}\ {\alpha})"),
            (
                r"\text{value is $x^2 + 1$ today}",
                r"\text{value is }{x^2 + 1}\text{ today}",
            ),
            (r"\text{$x$}", r"{x}"),
            (
                r"\text{a $x$ b $y$ c}",
                r"\text{a }{x}\text{ b }{y}\text{ c}",
            ),
            (r"\text{\$5 and $x$}", r"\text{\$5 and }{x}"),
            (
                r"\textcolor{rebeccapurple}{x}",
                r"\textcolor[HTML]{663399}{x}",
            ),
            (
                r"\textcolor{RebeccaPurple}{x}",
                r"\textcolor[HTML]{663399}{x}",
            ),
            (r"\textcolor{orange}{x}", r"\textcolor[HTML]{ffa500}{x}"),
            (r"\textcolor{gray}{x}", r"\textcolor[HTML]{808080}{x}"),
            (r"\textcolor{purple}{x}", r"\textcolor[HTML]{800080}{x}"),
            (
                r"\textcolor{cornflowerblue}{x}",
                r"\textcolor[HTML]{6495ed}{x}",
            ),
            (r"\color{teal}x", r"\color[HTML]{008080}x"),
            (
                r"\textcolor[named]{rebeccapurple}{x}",
                r"\textcolor[HTML]{663399}{x}",
            ),
            (r"\operatorname*{arg\,max}", r"\operatorname{arg max}"),
            (
                r"\begin{align*} a &= b \\ c &= d \end{align*}",
                r"\begin{align} a &= b \\ c &= d \end{align}",
            ),
            (
                r"\begin{gather*} a \\ b \end{gather*}",
                r"\begin{gather} a \\ b \end{gather}",
            ),
            (
                r"\begin{gathered} a \\ b \end{gathered}",
                r"\begin{gather} a \\ b \end{gather}",
            ),
            (
                r"\begin{equation*} x \end{equation*}",
                r"\begin{equation} x \end{equation}",
            ),
            (
                r"\begin{multline*} a \\ b \end{multline*}",
                r"\begin{multline} a \\ b \end{multline}",
            ),
            (
                r"\begin{dcases} x & y \end{dcases}",
                r"\begin{cases} x & y \end{cases}",
            ),
            (
                r"\begin{eqnarray} a &=& b \end{eqnarray}",
                r"\begin{array}{rcl} a &=& b \end{array}",
            ),
            (
                r"\begin{eqnarray*} a &=& b \end{eqnarray*}",
                r"\begin{array}{rcl} a &=& b \end{array}",
            ),
            (
                r"\begin{aligned} a &= b \\[4pt] c &= d \end{aligned}",
                r"\begin{aligned} a &= b \\ c &= d \end{aligned}",
            ),
            (
                r"\begin{aligned} a &= b \\* c &= d \end{aligned}",
                r"\begin{aligned} a &= b \\ c &= d \end{aligned}",
            ),
            (
                r"\begin{aligned} a &= b \\[not_a_dim] c &= d \end{aligned}",
                r"\begin{aligned} a &= b \\[not_a_dim] c &= d \end{aligned}",
            ),
            (
                r"\begin{alignat}{2} a &= b & c &= d \end{alignat}",
                r"\begin{align} a &= b & c &= d \end{align}",
            ),
            (
                r"\begin{alignat*}{3} a &= b \end{alignat*}",
                r"\begin{align} a &= b \end{align}",
            ),
            (
                r"\begin{alignedat}{2} a &= b \end{alignedat}",
                r"\begin{aligned} a &= b \end{aligned}",
            ),
            (
                r"\begin{rcases} x & y \end{rcases}",
                r"\begin{cases} x & y \end{cases}",
            ),
            (
                r"\begin{rcases*} x & y \end{rcases*}",
                r"\begin{cases} x & y \end{cases}",
            ),
            (
                r"\begin{smallmatrix} a & b \\ c & d \end{smallmatrix}",
                r"\begin{matrix} a & b \\ c & d \end{matrix}",
            ),
            (
                r"\begin{psmallmatrix} a & b \end{psmallmatrix}",
                r"\begin{pmatrix} a & b \end{pmatrix}",
            ),
            (
                r"\begin{array}{@{}lcr@{}} a & b & c \end{array}",
                r"\begin{array}{lcr} a & b & c \end{array}",
            ),
            (
                r"\begin{array}{p{2cm}c} a & b \end{array}",
                r"\begin{array}{lc} a & b \end{array}",
            ),
            (
                r"\begin{array}{>{$}c<{$}} a \end{array}",
                r"\begin{array}{c} a \end{array}",
            ),
            (
                r"\begin{array}{*{3}{c}} a & b & c \end{array}",
                r"\begin{array}{ccc} a & b & c \end{array}",
            ),
            (
                r"\begin{array}[t]{l} a \end{array}",
                r"\begin{array}{l} a \end{array}",
            ),
            (
                r"\begin{array}[b]{@{}lcr@{}} a & b & c \end{array}",
                r"\begin{array}{lcr} a & b & c \end{array}",
            ),
            (
                r"\begin{array}[c]{p{2cm}c} a & b \end{array}",
                r"\begin{array}{lc} a & b \end{array}",
            ),
            (
                r"\begin{array}[t] {*{3}{c}} a & b & c \end{array}",
                r"\begin{array}{ccc} a & b & c \end{array}",
            ),
            (
                r"\begin{aligned}[t] a &= b \\ c &= d \end{aligned}",
                r"\begin{aligned} a &= b \\ c &= d \end{aligned}",
            ),
            (
                r"\begin{alignedat}[b]{2} a &= b \end{alignedat}",
                r"\begin{aligned} a &= b \end{aligned}",
            ),
            (
                r"\begin{gathered}[t] a \\ b \end{gathered}",
                r"\begin{gather} a \\ b \end{gather}",
            ),
            (r"\overparen{a+b}", r"\overset{\frown}{a+b}"),
            (r"\wideparen{x}", r"\overset{\frown}{x}"),
            (r"\underparen{x}", r"\underset{\smile}{x}"),
            (r"\underbracket{x}", r"\underbrace{x}"),
            (r"\overbracket{x}", r"\overbrace{x}"),
            (r"\xRightarrow{f}", r"\overset{f}{\Longrightarrow}"),
            (
                r"\xRightarrow[g]{f}",
                r"\underset{g}{\overset{f}{\Longrightarrow}}",
            ),
            (r"\xleftrightarrow{f}", r"\overset{f}{\longleftrightarrow}"),
            (
                r"\xLeftrightarrow[g]{f}",
                r"\underset{g}{\overset{f}{\Longleftrightarrow}}",
            ),
            (r"\xmapsto{f}", r"\overset{f}{\longmapsto}"),
            (r"\href{https://example.com}{x}", r"{x}"),
            (r"\href{https://example.com}{\text{link}}", r"{\text{link}}"),
            (
                r"\url{https://example.com/a_b}",
                r"\text{https://example.com/a\_b}",
            ),
            (
                r"\url{https://example.com/a#b~c}",
                r"\text{https://example.com/a\#b\~c}",
            ),
            (r"\url{C:\foo\bar}", r"\text{C:\\foo\\bar}"),
            (r"\eqref{eq:1}", r"(\text{eq:1})"),
            (r"\eqref{eq_a}", r"(\text{eq\_a})"),
            (r"\eqref{eq#1~a}", r"(\text{eq\#1\~a})"),
            ("a~b", r"a\ b"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_math_latex(input), expected, "input: {input}");
        }
    }

    #[test]
    fn math_normalizer_keeps_latex_color_names_before_css_names() {
        let cases = [
            (r"\textcolor{red}{x}", r"\textcolor{red}{x}"),
            (r"\textcolor{blue}{x}", r"\textcolor{blue}{x}"),
            (r"\textcolor{Red}{x}", r"\textcolor{Red}{x}"),
            (r"\textcolor{Green}{x}", r"\textcolor{Green}{x}"),
            (r"\textcolor{Gray}{x}", r"\textcolor{Gray}{x}"),
            (r"\textcolor{Purple}{x}", r"\textcolor{Purple}{x}"),
            (
                r"\textcolor{CornflowerBlue}{x}",
                r"\textcolor{CornflowerBlue}{x}",
            ),
            (r"\color{red} x", r"\color{red} x"),
            (r"\color[HTML]{112233}x", r"\color[HTML]{112233}x"),
            (r"\textcolor[named]{red}{x}", r"\textcolor[named]{red}{x}"),
            (
                r"\textcolor[HTML]{663399}{x}",
                r"\textcolor[HTML]{663399}{x}",
            ),
            (r"\textcolor{teal}{x}", r"\textcolor[HTML]{008080}{x}"),
            (
                r"\textcolor{rebeccapurple}{x}",
                r"\textcolor[HTML]{663399}{x}",
            ),
            (r"\textcolor{orange}{x}", r"\textcolor[HTML]{ffa500}{x}"),
            (r"\textcolor{gray}{x}", r"\textcolor[HTML]{808080}{x}"),
            (r"\textcolor{purple}{x}", r"\textcolor[HTML]{800080}{x}"),
            (
                r"\textcolor{cornflowerblue}{x}",
                r"\textcolor[HTML]{6495ed}{x}",
            ),
            (r"\color{teal}x", r"\color[HTML]{008080}x"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_math_latex(input), expected, "input: {input}");
        }
    }

    #[test]
    fn math_normalizer_keeps_text_group_contents_raw() {
        let cases = [
            (r"\text{\textcolor{teal}{x}}", r"\text{\textcolor{teal}{x}}"),
            (r"\text{\color{teal} x}", r"\text{\color{teal} x}"),
            (r"\text{\pmod n}", r"\text{\pmod n}"),
            (r"\text{a \pod{n} b}", r"\text{a \pod{n} b}"),
            (
                r"\text{a \textcolor{teal}{x} $y$ b}",
                r"\text{a \textcolor{teal}{x} }{y}\text{ b}",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_math_latex(input), expected, "input: {input}");
        }
    }

    #[test]
    fn math_normalizer_handles_quad_operator_names_safely() {
        let cases = [
            (r"\operatorname{\quad}", r"\operatorname{  }"),
            (r"\operatorname{\qquad}", r"\operatorname{    }"),
            (r"\operatorname{\quad x}", r"\operatorname{   x}"),
            (r"\operatorname{\quadα}", r"\operatorname{  α}"),
            (r"\operatorname{\quadx}", r"\operatorname{\quadx}"),
            (r"\operatorname{\qquadx}", r"\operatorname{\qquadx}"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_math_latex(input), expected, "input: {input}");
        }
    }

    #[test]
    fn math_normalizer_preserves_malformed_and_empty_input() {
        for input in [
            "",
            "   ",
            r"\\",
            r"\frac{1}{",
            r"\{ \}",
            r"\~",
            r"\begin{align*",
            r"\href{https://example.com}",
            r"\href{https://example.com}{ }",
            r"\url",
            r"\eqref",
            r"\overparen",
            r"\xRightarrow",
            r"\pmod",
            r"\pod",
            r"\pmod ",
            r"\pmod{",
            r"\pmod}",
            r"\pmod{}",
            r"\pod{}",
            r"\pmod ^2",
            r"\text{a $x}",
            r"\text{a $$x$$ b}",
            r"\text{a {$x$} b}",
            r"\text{$ $}",
            r"\textcolor{notacolor}{x}",
            r"\textcolor{transparent}{x}",
            r"\begin{array}{@l} a \end{array}",
            r"\begin{array}{*{999}{c}} a \end{array}",
            r"\begin{array}[x]{l} a \end{array}",
            r"\begin{array}[tb]{l} a \end{array}",
            r"\begin{array}[t] a \end{array}",
            r"\begin{array}[t]{@l} a \end{array}",
            r"\begin{array}[t]{l a \end{array}",
        ] {
            assert_eq!(normalize_math_latex(input), input, "input: {input}");
        }
        assert_eq!(
            normalize_math_latex(r"\pmod{\thinspace n}"),
            r"\quad(\operatorname{mod}\ {\, n})"
        );
        let deeply_nested = format!("{}x{}", r"\pmod{".repeat(40), "}".repeat(40));
        assert!(!normalize_math_latex(&deeply_nested).is_empty());
    }

    #[test]
    fn normalized_math_constructs_render_to_svg() {
        let font = latex_rust::MathFont::stix_two_math().expect("STIX Two Math");
        let body = math_font_size(false, None);
        let renderable = [
            r"\begin{align*} a &= b \\[4pt] c &= d \end{align*}",
            r"\operatorname*{arg\,max}_{x} f(x)",
            r"\bm{x} \in \mathbb{R}^n",
            r"\left( a \middle| b \right)",
            r"\pmod{n}",
            r"\pmod n",
            r"\pod n",
            r"\textnormal{rank}(A)",
            r"\text{value is $x^2 + 1$ today}",
            r"\text{a $x$ b $y$ c}",
            r"\textcolor{rebeccapurple}{x}",
            r"\textcolor{orange}{\frac{a}{b}}",
            r"\color{teal} x",
            r"90\degree",
            r"\begin{eqnarray*} a &=& b \\ c &=& d \end{eqnarray*}",
            r"\begin{array}[t]{lcr} a & b & c \end{array}",
            r"\begin{aligned}[t] a &= b \end{aligned}",
            r"\begin{alignat*}{2} a &= b & c &= d \end{alignat*}",
            r"\begin{alignedat}{2} a &= b \end{alignedat}",
            r"\begin{rcases} x & x>0 \\ -x & x\le 0 \end{rcases}",
            r"\begin{smallmatrix} a & b \\ c & d \end{smallmatrix}",
            r"\begin{psmallmatrix} a & b \end{psmallmatrix}",
            r"\begin{array}{@{}lcr@{}} a & b & c \end{array}",
            r"\begin{array}{p{2cm}c} a & b \end{array}",
            r"\begin{array}{>{$}c<{$}} a \end{array}",
            r"\begin{array}{*{3}{c}} a & b & c \end{array}",
            r"\overparen{a+b}",
            r"\underbracket{x}",
            r"\xRightarrow{f}",
            r"\xRightarrow[g]{f}",
            r"\xleftrightarrow{f}",
            r"\xLeftrightarrow[g]{f}",
            r"\href{https://example.com}{\text{link}}",
            r"\url{https://example.com/a_b}",
            r"\url{https://example.com/a#b}",
            r"\url{https://example.com/a~b}",
            r"\url{C:\foo\bar}",
            r"\eqref{eq:1}",
            r"\eqref{eq#1~a}",
        ];
        for input in renderable {
            let svg = render_math_svg(&font, input, false, 0, body)
                .unwrap_or_else(|| panic!("expected SVG for {input}"));
            assert!(svg.contains("<svg"), "missing svg root for {input}");
            assert!(svg.contains("<path"), "missing glyph paths for {input}");
        }
        for invalid in [
            "",
            "   ",
            r"\\",
            r"\frac{1}{",
            r"\href{https://example.com}",
            r"\text{中文}",
            r"\pmod",
            r"\pmod{",
            r"\text{a $x}",
            r"\textcolor{notacolor}{x}",
        ] {
            assert!(
                render_math_svg(&font, invalid, false, 0, body).is_none(),
                "expected fallback for {invalid:?}"
            );
        }
        let first = math_image(r"\begin{align*} a &= b \end{align*}", false, 0, body)
            .expect("normalized math image");
        let second = math_image(r"\begin{align*} a &= b \end{align*}", false, 0, body)
            .expect("cached normalized math image");
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn heading_math_font_size_follows_heading_scale() {
        assert_eq!(math_font_size(false, None), MathFontSize::new(10, 1));
        assert_eq!(math_font_size(true, None), MathFontSize::new(15, 1));
        assert_eq!(math_font_size(true, Some(1)), MathFontSize::new(15, 1));
        let expected = [
            (1, MathFontSize::new(120, 7)),
            (2, MathFontSize::new(100, 7)),
            (3, MathFontSize::new(85, 7)),
            (4, MathFontSize::new(75, 7)),
            (5, MathFontSize::new(10, 1)),
            (6, MathFontSize::new(10, 1)),
        ];
        for (level, size) in expected {
            assert_eq!(math_font_size(false, Some(level)), size, "h{level}");
            assert_eq!(
                heading_px(level),
                px(heading_px_value(level) as f32),
                "h{level}"
            );
            assert!(
                size.to_dim()
                    .eq_dim(&latex_rust::Dim::ratio(10 * heading_px_value(level), 14))
            );
        }
        assert_eq!(math_font_size(false, Some(0)), MathFontSize::new(10, 1));
    }

    #[test]
    fn heading_math_uses_separate_cache_entries_and_scaled_svg() {
        let body = math_font_size(false, None);
        let h1 = math_font_size(false, Some(1));
        let h2 = math_font_size(false, Some(2));
        assert_ne!(body, h1);
        assert_ne!(h1, h2);
        let body_img = math_image(r"x^2+\alpha", false, 0, body).expect("body math");
        let h1_img = math_image(r"x^2+\alpha", false, 0, h1).expect("h1 math");
        let h2_img = math_image(r"x^2+\alpha", false, 0, h2).expect("h2 math");
        assert!(!Arc::ptr_eq(&body_img, &h1_img));
        assert!(!Arc::ptr_eq(&h1_img, &h2_img));
        let h1_again = math_image(r"x^2+\alpha", false, 0, h1).expect("cached h1 math");
        assert!(Arc::ptr_eq(&h1_img, &h1_again));
        let body_again = math_image(r"x^2+\alpha", false, 0, body).expect("cached body math");
        assert!(Arc::ptr_eq(&body_img, &body_again));

        let font = latex_rust::MathFont::stix_two_math().expect("STIX Two Math");
        let body_svg = render_math_svg(&font, r"x^2", false, 0, body).expect("body svg");
        let h1_svg = render_math_svg(&font, r"x^2", false, 0, h1).expect("h1 svg");
        assert_ne!(body_svg, h1_svg);
    }

    #[test]
    fn heading_with_multiple_inline_math_keeps_runs_and_anchor() {
        let blocks = parse_markdown("## Area $\\pi r^2$ and $a^2+b^2$ end\n");
        let MdBlock::Heading { level, runs, .. } = &blocks[0] else {
            panic!("expected heading, got {blocks:?}");
        };
        assert_eq!(*level, 2);
        let maths: Vec<&str> = runs
            .iter()
            .filter_map(|run| run.math.as_ref().map(|math| math.latex.as_str()))
            .collect();
        assert_eq!(maths, vec![r"\pi r^2", "a^2+b^2"]);
        assert!(
            !runs
                .iter()
                .any(|run| run.math.as_ref().is_some_and(|m| m.display))
        );
        assert!(
            runs.iter()
                .any(|run| run.math.is_none() && run.text.contains("Area"))
        );
        assert!(
            runs.iter()
                .any(|run| run.math.is_none() && run.text.contains("end"))
        );
        let anchors = build_anchor_map(&blocks);
        assert_eq!(anchors.get("area-pi-r2-and-a2b2-end"), Some(&0));
    }

    #[test]
    fn latex_code_fence_uses_command_optional_argument_lookahead() {
        let segments = highlight_code_segments(Some("latex"), "\\cmd\n[opt]");
        assert!(
            segments.iter().any(|(start, end, kind, _)| {
                *kind == TokenKind::CommandOptionalArgument && *start == 5 && *end == 10
            }),
            "{segments:?}"
        );
        let invalid = highlight_code_segments(Some("latex"), "\\cmd[\nbad#]");
        assert!(
            !invalid
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::CommandOptionalArgument),
            "{invalid:?}"
        );
    }

    #[test]
    fn code_fences_map_aliases_and_highlight_tokens() {
        assert_eq!(
            language_for_fence("js").map(|l| l.name()),
            Some("javascript.js")
        );
        let js = language_for_fence("js").expect("js fence");
        assert_eq!(js.lexer(), "javascript");
        let js_segments = highlight_code_segments(Some("js"), "const s = `hi`;");
        assert!(
            js_segments
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::TemplateString),
            "{js_segments:?}"
        );
        let js_style = StyleTable::embedded()
            .lexer(js.lexer())
            .expect("javascript style");
        assert_eq!(
            js_style
                .style_for_kind(TokenKind::TemplateString)
                .map(|style| style.name.as_str()),
            Some("TEMPLATE LIT. (CLIENT)")
        );
        assert_eq!(
            js_style
                .style_for_kind(TokenKind::Operator)
                .map(|style| style.name.as_str()),
            Some("SYMBOLS")
        );
        let html_segments =
            highlight_code_segments(Some("html"), "<style>.top { color: red; }</style>");
        assert!(
            html_segments.iter().any(|(_, _, kind, embedded)| {
                *kind == TokenKind::Class && *embedded == Embedded::Style
            }),
            "{html_segments:?}"
        );
        assert!(html_segments.iter().any(|(_, _, kind, embedded)| {
            *kind == TokenKind::TagEnd && *embedded == Embedded::None
        }));
        let php = language_for_fence("php").expect("php fence");
        assert_eq!(code_fence_style_lexer(php), "php");
        let php_segments = highlight_code_segments(Some("php"), "$x = 1; // c\necho \"hi\";");
        for expected in [
            TokenKind::Variable,
            TokenKind::CommentLine,
            TokenKind::Keyword,
        ] {
            assert!(
                php_segments.iter().any(|(_, _, kind, _)| *kind == expected),
                "{expected:?}: {php_segments:?}"
            );
        }
        let php_style = StyleTable::embedded().lexer("php").expect("php style");
        let php_styles = SyntaxStyles::new(Some(php_style), None);
        let php_variable = php_style
            .style_by_name("VARIABLE")
            .and_then(|style| style.fg_color)
            .expect("php VARIABLE color");
        let (color, _, _) =
            code_token_format(Some(TokenKind::Variable), Embedded::None, &php_styles, 0);
        assert_eq!(color, theme::adapt_syntax_color(php_variable));
        // PHP string interpolation in a Markdown php fence.
        let php_interp = highlight_code_segments(Some("php"), "echo \"hi $name {$obj->x}\";");
        for expected in [TokenKind::StringVariable, TokenKind::ComplexVariable] {
            assert!(
                php_interp.iter().any(|(_, _, kind, _)| *kind == expected),
                "{expected:?}: {php_interp:?}"
            );
        }
        for (kind, style) in [
            (TokenKind::StringVariable, "STRING VARIABLE"),
            (TokenKind::ComplexVariable, "COMPLEX VARIABLE"),
        ] {
            assert_eq!(
                php_style
                    .style_for_kind(kind)
                    .map(|style| style.name.as_str()),
                Some(style)
            );
        }
        assert_eq!(language_for_fence("py").map(|l| l.name()), Some("python"));
        assert_eq!(language_for_fence("rust").map(|l| l.name()), Some("rust"));
        assert_eq!(language_for_fence("klingon"), None);
        assert_eq!(language_for_fence("text"), None);
        let text = "fn main() {\n    let x = 42; // note\n}\n";
        let segments = highlight_code_segments(Some("rust"), text);
        assert!(
            segments
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::Keyword)
        );
        assert!(
            segments
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::Number)
        );
        assert!(
            segments
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::CommentLine)
        );
        assert!(highlight_code_segments(None, text).is_empty());
        assert!(highlight_code_segments(Some("text"), text).is_empty());
        let lua_segments = highlight_code_segments(Some("lua"), "local s = [[x]]");
        assert!(
            lua_segments
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::LiteralString)
        );
        let sql_segments = highlight_code_segments(Some("sql"), "SELECT q'[x]' -- note");
        for expected in [
            TokenKind::Keyword,
            TokenKind::QOperator,
            TokenKind::CommentLine,
        ] {
            assert!(
                sql_segments.iter().any(|(_, _, kind, _)| *kind == expected),
                "{expected:?}: {sql_segments:?}"
            );
        }

        // Markdown fences tokenize headings, inline code and emphasis
        // markers, and use the built-in fallback colors when no style table
        // entry exists.
        assert!(StyleTable::embedded().lexer("markdown").is_none());
        let md_text = "# Title\n`code` *x*";
        let md_segments = highlight_code_segments(Some("md"), md_text);
        assert!(
            md_segments
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::Keyword)
        );
        assert!(
            md_segments
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::String)
        );
        assert!(
            md_segments
                .iter()
                .any(|(_, _, kind, _)| *kind == TokenKind::Operator)
        );
        let rich_md = "# H\n\n> quote\n- item\n1. item\n\n---\n\n[x](y)\n~~s~~\n\\*\n```rs\ncode\n```\n<!-- c -->\n<div a=\"b\"></div>";
        let rich_segments = highlight_code_segments(Some("md"), rich_md);
        for expected in [
            TokenKind::Keyword,
            TokenKind::MarkdownQuote,
            TokenKind::MarkdownUlistMarker,
            TokenKind::MarkdownOlistMarker,
            TokenKind::MarkdownHrule,
            TokenKind::MarkdownLink,
            TokenKind::MarkdownStrikeout,
            TokenKind::MarkdownEscape,
            TokenKind::MarkdownCodeBlock,
            TokenKind::MarkdownFenceInfo,
            TokenKind::Comment,
            TokenKind::Tag,
            TokenKind::TagEnd,
        ] {
            assert!(
                rich_segments
                    .iter()
                    .any(|(_, _, kind, _)| *kind == expected),
                "{expected:?}: {rich_segments:?}"
            );
        }
        assert_ne!(
            theme::adapt_syntax_color(fallback_token_color(TokenKind::Keyword, 0)),
            theme::adapt_syntax_color(fallback_token_color(TokenKind::String, 0))
        );
        for (kind, color) in [
            (TokenKind::MarkdownCodeBlock, 0x008080),
            (TokenKind::MarkdownFenceInfo, 0x804000),
            (TokenKind::MarkdownQuote, 0x008000),
            (TokenKind::MarkdownUlistMarker, 0xFF8000),
            (TokenKind::MarkdownOlistMarker, 0xFF8000),
            (TokenKind::MarkdownHrule, 0x808080),
            (TokenKind::MarkdownLink, 0x0080FF),
            (TokenKind::MarkdownStrikeout, 0x880000),
            (TokenKind::MarkdownEscape, 0xAA6600),
        ] {
            assert_eq!(fallback_token_color(kind, 0), color, "{kind:?}");
        }
        assert_eq!(fallback_token_color(TokenKind::Default, 0x123456), 0x123456);
        assert_eq!(fallback_token_color(TokenKind::QuestionMark, 0), 0xFF0000);
        assert_eq!(fallback_token_color(TokenKind::String2, 0), 0x808080);
        assert_eq!(fallback_token_color(TokenKind::LiteralString, 0), 0x808080);
        assert_eq!(
            fallback_token_color(TokenKind::QuotedIdentifier, 0),
            0x8080C0
        );
        assert_eq!(fallback_token_color(TokenKind::QOperator, 0), 0x808080);
        assert_eq!(fallback_token_color(TokenKind::SqlPlus, 0), 0x0000FF);
        assert_eq!(fallback_token_color(TokenKind::SqlPlusPrompt, 0), 0x808080);
        assert_eq!(fallback_token_color(TokenKind::SqlPlusComment, 0), 0x008000);
        assert_eq!(fallback_token_color(TokenKind::Operator2, 0), 0x808080);
        assert_eq!(fallback_token_color(TokenKind::Continuation, 0), 0x008000);
        assert_eq!(
            fallback_token_color(TokenKind::CommentFunction, 0),
            0x3F5FBF
        );
        assert_eq!(fallback_token_color(TokenKind::CommentModule, 0), 0x3F5FBF);
        assert_eq!(
            fallback_token_color(TokenKind::CommentLineBang, 0),
            0x008080
        );
        assert_eq!(fallback_token_color(TokenKind::Atom, 0), 0x7F7F00);
        assert_eq!(fallback_token_color(TokenKind::AtomQuoted, 0), 0x7F7F00);
        assert_eq!(fallback_token_color(TokenKind::Record, 0), 0x7F7F00);
        assert_eq!(fallback_token_color(TokenKind::RecordQuoted, 0), 0x7F7F00);
        assert_eq!(fallback_token_color(TokenKind::NodeName, 0), 0x007F7F);
        assert_eq!(fallback_token_color(TokenKind::NodeNameQuoted, 0), 0x007F7F);
        assert_eq!(fallback_token_color(TokenKind::FunctionName, 0), 0x00007F);
        assert_eq!(fallback_token_color(TokenKind::MacroQuoted, 0), 0x7F007F);
        assert_eq!(fallback_token_color(TokenKind::CommentBox, 0), 0x008080);
        assert_eq!(fallback_token_color(TokenKind::Substitution, 0), 0x808080);
        assert_eq!(fallback_token_color(TokenKind::SubBrace, 0), 0x808080);
        assert_eq!(fallback_token_color(TokenKind::InQuote, 0), 0x808080);
        assert_eq!(fallback_token_color(TokenKind::Modifier, 0), 0x804000);
        assert_eq!(fallback_token_color(TokenKind::Substyle(7), 0), 0x3333FF);
        assert_eq!(fallback_token_color(TokenKind::Param, 0), 0x008080);
        assert_eq!(fallback_token_color(TokenKind::Scalar, 0), 0xFF8040);
        assert_eq!(fallback_token_color(TokenKind::HereDelim, 0), 0x000000);
        assert_eq!(fallback_token_color(TokenKind::HereQ, 0), 0xFF0000);
        assert_eq!(fallback_token_color(TokenKind::Lifetime, 0), 0x007F7F);
        assert_eq!(fallback_token_color(TokenKind::Macro, 0), 0x7F7F00);
        for kind in [
            TokenKind::RustString,
            TokenKind::RustByteString,
            TokenKind::RustCString,
            TokenKind::RustByteCharacter,
        ] {
            assert_eq!(fallback_token_color(kind, 0), 0x7F007F, "{kind:?}");
        }
        for kind in [
            TokenKind::RustRawString,
            TokenKind::RustRawByteString,
            TokenKind::RustRawCString,
        ] {
            assert_eq!(fallback_token_color(kind, 0), 0xB090B0, "{kind:?}");
        }
        assert_eq!(fallback_token_color(TokenKind::RustLexError, 0), 0xCC0000);
        assert_eq!(fallback_token_color(TokenKind::PerlScalar, 0), 0xFF8000);
        assert_eq!(fallback_token_color(TokenKind::PerlArray, 0), 0xCF34CF);
        assert_eq!(fallback_token_color(TokenKind::PerlHash, 0), 0x8080C0);
        assert_eq!(
            fallback_token_color(TokenKind::PerlSymbolTable, 0),
            0xFF0000
        );
        assert_eq!(
            fallback_token_color(TokenKind::PerlDataSection, 0),
            0x808080
        );
        assert_eq!(
            fallback_token_color(TokenKind::PerlVarInString, 0),
            0x808080
        );
        assert_eq!(
            fallback_token_color(TokenKind::PerlVarInBackticks, 0),
            0xFFFF00
        );
        assert_eq!(
            fallback_token_color(TokenKind::PerlVarInHeredocDoubleQuote, 0),
            0x7F007F
        );
        assert_eq!(
            fallback_token_color(TokenKind::PerlVarInHeredocBacktick, 0),
            0x8000FF
        );
        assert_eq!(
            fallback_token_color(TokenKind::PerlVarInStringQq, 0),
            0x804080
        );
        assert_eq!(
            fallback_token_color(TokenKind::PerlVarInStringQx, 0),
            0x8000FF
        );
        assert_eq!(
            fallback_token_color(TokenKind::PerlVarInStringQr, 0),
            0x8080FF
        );
        assert_eq!(fallback_token_color(TokenKind::PerlVarInRegex, 0), 0x8080FF);
        assert_eq!(
            fallback_token_color(TokenKind::PerlVarInRegexSubstitution, 0),
            0x8080C0
        );
        assert_eq!(fallback_token_color(TokenKind::PropertyName, 0), 0x8000FF);
        for kind in [
            TokenKind::EscapeSequence,
            TokenKind::Uri,
            TokenKind::CompactIri,
        ] {
            assert_eq!(fallback_token_color(kind, 0), 0x0000FF, "{kind:?}");
        }
        assert_eq!(fallback_token_color(TokenKind::StringEol, 0), 0x808080);
        assert_eq!(fallback_token_color(TokenKind::Inactive, 0), 0x808080);
        for kind in [
            TokenKind::PortInput,
            TokenKind::PortOutput,
            TokenKind::PortInout,
        ] {
            assert_eq!(fallback_token_color(kind, 0), 0x0000FF, "{kind:?}");
        }
        assert_eq!(fallback_token_color(TokenKind::PortConnect, 0), 0x8080C0);
        assert_eq!(
            fallback_token_color(TokenKind::DoubleQuoteString, 0),
            0x808080
        );
        assert_eq!(fallback_token_color(TokenKind::Error, 0), 0xCC0000);
        for (kind, color) in [
            (TokenKind::Table, 0x804000),
            (TokenKind::Key, 0x0000FF),
            (TokenKind::Section, 0x8000FF),
            (TokenKind::Assignment, 0xFF0000),
            (TokenKind::DefVal, 0xFF0000),
            (TokenKind::Datetime, 0xFF8040),
            (TokenKind::Date, 0x00FF00),
            (TokenKind::EscapeChar, 0x8080FF),
            (TokenKind::Label, 0xFF0000),
            (TokenKind::HideSymbol, 0xFF00FF),
            (TokenKind::Command, 0x0080FF),
            (TokenKind::AfterLabel, 0x008000),
            (TokenKind::Target, 0xFF0000),
            (TokenKind::Ideol, 0x000000),
            (TokenKind::Parameter, 0x8000FF),
            (TokenKind::UserDefined, 0x000080),
            (TokenKind::WhileDef, 0x0080FF),
            (TokenKind::ForeachDef, 0x008080),
            (TokenKind::IfDef, 0x8000FF),
            (TokenKind::MacroDef, 0xFF0000),
            (TokenKind::StringD, 0x808080),
            (TokenKind::StringL, 0x808080),
            (TokenKind::StringR, 0x808080),
            (TokenKind::CommentStream, 0x008000),
            (TokenKind::CommentDocKeyword, 0x008000),
            (TokenKind::CommentDocKeywordError, 0xCC0000),
            (TokenKind::HereString, 0x808080),
            (TokenKind::HereCharacter, 0x808080),
            (TokenKind::Header, 0x8000FF),
            (TokenKind::Position, 0xFF8000),
            (TokenKind::Deleted, 0x808040),
            (TokenKind::Added, 0x0080FF),
            (TokenKind::TagOpening, 0x880088),
            (TokenKind::TagClosing, 0x880088),
            (TokenKind::MathInline, 0x0000FF),
            (TokenKind::MathBlock, 0x0000FF),
            (TokenKind::CommentBlock, 0x008000),
            (TokenKind::VerbatimSegment, 0x666666),
            (TokenKind::ShortCommand, 0xAA6600),
            (TokenKind::SpecialChar, 0xAAAA00),
            (TokenKind::CommandOptionalArgument, 0xFF9900),
        ] {
            assert_eq!(fallback_token_color(kind, 0), color, "{kind:?}");
        }
        for kind in [
            TokenKind::Type5,
            TokenKind::Type6,
            TokenKind::Type7,
            TokenKind::Type8,
        ] {
            assert_eq!(fallback_token_color(kind, 0), 0x8000FF, "{kind:?}");
        }

        // Known languages with unresolved token kinds keep the default color.
        let rust_style = StyleTable::embedded().lexer("rust").expect("rust style");
        let rust_styles = SyntaxStyles::new(Some(rust_style), None);
        let (color, _, _) = code_token_format(
            Some(TokenKind::Function),
            Embedded::None,
            &rust_styles,
            0x123456,
        );
        assert_eq!(color, 0x123456);
        let (keyword, _, _) = code_token_format(
            Some(TokenKind::Keyword),
            Embedded::None,
            &rust_styles,
            0x123456,
        );
        let rust_keyword = rust_style
            .style_for_kind(TokenKind::Keyword)
            .and_then(|style| style.fg_color)
            .expect("rust keyword color");
        assert_eq!(keyword, theme::adapt_syntax_color(rust_keyword));

        // Embedded HTML fence tokens resolve against the CSS / JavaScript
        // style tables rather than the enclosing HTML table.
        let html_style = StyleTable::embedded().lexer("html").expect("html style");
        let html_styles = SyntaxStyles::new(Some(html_style), None);
        let css_class = StyleTable::embedded()
            .lexer("css")
            .and_then(|style| style.style_by_name("CLASS"))
            .and_then(|style| style.fg_color)
            .expect("css CLASS color");
        let (color, _, _) =
            code_token_format(Some(TokenKind::Class), Embedded::Style, &html_styles, 0);
        assert_eq!(color, theme::adapt_syntax_color(css_class));
        let js_keyword = StyleTable::embedded()
            .lexer("javascript")
            .and_then(|style| style.style_by_name("KEYWORD"))
            .and_then(|style| style.fg_color)
            .expect("javascript KEYWORD color");
        let (color, _, _) =
            code_token_format(Some(TokenKind::Keyword), Embedded::Script, &html_styles, 0);
        assert_eq!(color, theme::adapt_syntax_color(js_keyword));

        // CRLF and non-ASCII offsets stay aligned with char indices.
        let crlf = "// コメント\r\nlet 名前 = \"値\";";
        let segments = highlight_code_segments(Some("rust"), crlf);
        let chars: Vec<char> = crlf.chars().collect();
        let total = chars.len();
        assert!(
            segments
                .iter()
                .all(|(start, end, _, _)| *end <= total && start <= end)
        );
        let comment = segments
            .iter()
            .find(|(_, _, kind, _)| *kind == TokenKind::CommentLine)
            .expect("comment token");
        let comment_text: String = chars[comment.0..comment.1].iter().collect();
        assert_eq!(comment_text, "// コメント");
        let string = segments
            .iter()
            .find(|(_, _, kind, _)| *kind == TokenKind::RustString)
            .expect("string token");
        let string_text: String = chars[string.0..string.1].iter().collect();
        assert!(string_text.contains("値"), "{string_text:?}");
    }

    #[test]
    fn html_code_fence_paints_explicit_entity_background() {
        let _guard = theme::theme_test_lock();
        theme::apply(npp_core::config::ThemeMode::Light, false);
        let fallbacks = crate::editor_view::fallback_fonts();
        let loc = npp_core::Localization::english();
        let env = RenderEnv {
            family: "monospace",
            fallbacks: &fallbacks,
            base_dir: None,
            user_styles: None,
            loc: &loc,
            anchors: Arc::new(HashMap::new()),
            on_image_click: None,
            on_anchor_click: None,
            text_system: None,
        };
        let text = "<p>&amp;</p>";
        let (out, runs) = build_code_text_runs(&env, Some("html"), text);
        assert_eq!(out, text);
        let entity_start = text.find("&amp;").expect("entity");
        let entity_end = entity_start + "&amp;".len();
        let mut offset = 0usize;
        let mut colored = Vec::new();
        for run in &runs {
            let end = offset + run.len;
            if let Some(background) = run.background_color {
                colored.push((offset, end, background, run.color));
            }
            offset = end;
        }
        assert_eq!(offset, text.len());
        assert_eq!(colored.len(), 1, "{colored:?}");
        let (start, end, background, foreground) = colored[0];
        assert_eq!((start, end), (entity_start, entity_end));
        assert_eq!(background, Hsla::from(rgb(0xFEFDE0)));
        let html = StyleTable::embedded().lexer("html").expect("html style");
        let entity_fg = html
            .style_for_kind(TokenKind::Entity)
            .and_then(|style| style.fg_color)
            .expect("ENTITY foreground");
        assert_eq!(
            foreground,
            Hsla::from(rgb(theme::adapt_syntax_color_on_background(entity_fg)))
        );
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

    #[test]
    fn slugifies_heading_text_like_github() {
        assert_eq!(slugify_heading("Hello, World!"), "hello-world");
        assert_eq!(
            slugify_heading("  Multiple   Spaces  "),
            "multiple---spaces"
        );
        assert_eq!(slugify_heading("日本語 の 見出し"), "日本語-の-見出し");
        assert_eq!(slugify_heading("C++ & Rust_v2"), "c--rust_v2");
        assert_eq!(slugify_heading("Section 1.2 / API"), "section-12--api");
        assert_eq!(slugify_heading("Über Café"), "über-café");
        assert_eq!(slugify_heading("!!!"), "");
        assert_eq!(slugify_heading("!!! 😀"), "-");
    }

    #[test]
    fn explicit_heading_ids_override_display_and_anchor_map() {
        let blocks = parse_markdown(
            "# Hello {#greeting}\n\n## 日本語 見出し {#日本語-id}\n\n### Spaced{#tight}   \n",
        );
        let MdBlock::Heading {
            level,
            runs,
            explicit_id,
        } = &blocks[0]
        else {
            panic!("expected heading, got {:?}", blocks[0]);
        };
        assert_eq!(*level, 1);
        assert_eq!(heading_plain_text(runs), "Hello");
        assert_eq!(explicit_id.as_deref(), Some("greeting"));
        let MdBlock::Heading {
            runs, explicit_id, ..
        } = &blocks[1]
        else {
            panic!("expected heading, got {:?}", blocks[1]);
        };
        assert_eq!(heading_plain_text(runs), "日本語 見出し");
        assert_eq!(explicit_id.as_deref(), Some("日本語-id"));
        let MdBlock::Heading {
            runs, explicit_id, ..
        } = &blocks[2]
        else {
            panic!("expected heading, got {:?}", blocks[2]);
        };
        assert_eq!(heading_plain_text(runs), "Spaced");
        assert_eq!(explicit_id.as_deref(), Some("tight"));

        let anchors = build_anchor_map(&blocks);
        assert_eq!(anchors.get("greeting"), Some(&0));
        assert_eq!(anchors.get("hello"), None, "explicit ID replaces auto slug");
        assert_eq!(anchors.get("日本語-id"), Some(&1));
        assert_eq!(resolve_anchor_url("#greeting", &anchors), Some(0));
        assert_eq!(resolve_anchor_url("#GREETING", &anchors), Some(0));
        assert_eq!(resolve_anchor_url("#日本語-id", &anchors), Some(1));
        assert_eq!(
            resolve_anchor_url("#%E6%97%A5%E6%9C%AC%E8%AA%9E-id", &anchors),
            Some(1)
        );
        assert_eq!(resolve_anchor_url("#tight", &anchors), Some(2));
        assert_eq!(resolve_anchor_url("#spaced", &anchors), None);
    }

    #[test]
    fn explicit_heading_id_collisions_and_duplicates_are_deterministic() {
        let blocks = parse_markdown(
            "# Intro\n\
             # Details {#intro}\n\
             # First {#dup}\n\
             # Second {#dup}\n\
             # Same Normalized {#DUP}\n\
             # C++ & Rust {#C++_v2!}\n\
             # Foo\n\
             # Foo\n\
             # Reserved Suffix {#foo-1}\n",
        );
        let anchor_index = |predicate: &str| {
            blocks
                .iter()
                .position(|block| {
                    matches!(
                        block,
                        MdBlock::Heading { runs, .. }
                            if heading_plain_text(runs) == predicate
                    )
                })
                .unwrap_or_else(|| panic!("missing heading {predicate}"))
        };
        let anchors = build_anchor_map(&blocks);
        // Explicit IDs are reserved before auto slugs, so the explicit heading
        // wins `#intro` and the earlier auto heading moves to `#intro-1`.
        assert_eq!(anchors.get("intro"), Some(&anchor_index("Details")));
        assert_eq!(anchors.get("intro-1"), Some(&anchor_index("Intro")));
        // Duplicate explicit IDs: the first wins, later ones fall back to their
        // own auto slug (including normalization collisions like `DUP`).
        assert_eq!(anchors.get("dup"), Some(&anchor_index("First")));
        assert_eq!(anchors.get("dup-1"), None);
        assert_eq!(anchors.get("second"), Some(&anchor_index("Second")));
        assert_eq!(
            anchors.get("same-normalized"),
            Some(&anchor_index("Same Normalized"))
        );
        // Symbols and case in explicit IDs are preserved after normalization.
        assert_eq!(anchors.get("c++_v2!"), Some(&anchor_index("C++ & Rust")));
        assert_eq!(
            resolve_anchor_url("#c%2B%2B_v2%21", &anchors),
            Some(anchor_index("C++ & Rust"))
        );
        // Reserved explicit suffix forces auto duplicates past it.
        assert_eq!(anchors.get("foo"), Some(&anchor_index("Foo")));
        let foo_indices: Vec<usize> = blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| match block {
                MdBlock::Heading { runs, .. } if heading_plain_text(runs) == "Foo" => Some(index),
                _ => None,
            })
            .collect();
        assert_eq!(foo_indices.len(), 2);
        assert_eq!(anchors.get("foo-2"), Some(&foo_indices[1]));
        assert_eq!(anchors.get("foo-1"), Some(&anchor_index("Reserved Suffix")));
    }

    #[test]
    fn empty_or_invalid_explicit_heading_ids_fall_back_to_auto_slugs() {
        assert_eq!(normalize_explicit_heading_id(""), None);
        assert_eq!(normalize_explicit_heading_id("   "), None);
        assert_eq!(normalize_explicit_heading_id("bad\nid"), None);
        assert_eq!(
            normalize_explicit_heading_id("  Custom-ID  ").as_deref(),
            Some("Custom-ID")
        );

        let blocks =
            parse_markdown("# Empty {#}\n\n# Blank {#   }\n\n# Invalid {# id}\n\n# Valid {#ok}\n");
        for (index, expected) in [(0, "Empty"), (1, "Blank"), (2, "Invalid")] {
            let MdBlock::Heading {
                runs, explicit_id, ..
            } = &blocks[index]
            else {
                panic!("expected heading at {index}");
            };
            assert_eq!(heading_plain_text(runs), expected);
            assert_eq!(explicit_id, &None, "malformed ID at {index} is ignored");
        }
        let anchors = build_anchor_map(&blocks);
        assert_eq!(anchors.get("empty"), Some(&0));
        assert_eq!(anchors.get("blank"), Some(&1));
        assert_eq!(anchors.get("invalid"), Some(&2));
        assert_eq!(anchors.get("ok"), Some(&3));
        assert_eq!(anchors.get("valid"), None);
    }

    #[test]
    fn heading_explicit_ids_coexist_with_containers_math_links_and_images() {
        let blocks = parse_markdown(
            "> # Quoted {#quoted}\n\
             - # List {#listed}\n\
             ## Area $\\pi r^2$ and [Docs](https://example.com) {#formula}\n\
             ### ![logo](img.png) {#logo}\n",
        );
        let heading = |needle: &str| {
            blocks
                .iter()
                .position(|block| {
                    matches!(
                        block,
                        MdBlock::Heading { runs, .. }
                            if heading_plain_text(runs) == needle
                    )
                })
                .unwrap_or_else(|| panic!("missing heading {needle}: {blocks:?}"))
        };
        let anchors = build_anchor_map(&blocks);
        assert_eq!(anchors.get("quoted"), Some(&heading("Quoted")));
        assert_eq!(anchors.get("listed"), Some(&heading("List")));
        assert_eq!(
            anchors.get("formula"),
            Some(&heading("Area \\pi r^2 and Docs"))
        );
        assert_eq!(anchors.get("logo"), Some(&heading("logo")));

        let formula = heading("Area \\pi r^2 and Docs");
        let MdBlock::Heading { runs, .. } = &blocks[formula] else {
            panic!("expected formula heading");
        };
        assert!(runs.iter().any(|run| {
            run.math
                .as_ref()
                .is_some_and(|math| math.latex == r"\pi r^2")
        }));
        assert!(
            runs.iter()
                .any(|run| run.url.as_deref() == Some("https://example.com") && run.text == "Docs")
        );

        let logo = heading("logo");
        let MdBlock::Heading { runs, .. } = &blocks[logo] else {
            panic!("expected logo heading");
        };
        assert!(runs.iter().any(|run| {
            run.image
                .as_ref()
                .is_some_and(|image| image.alt == "logo" && image.src == "img.png")
        }));
    }

    #[test]
    fn explicit_heading_id_links_resolve_to_scroll_target_blocks() {
        let blocks = parse_markdown(
            "[go](#custom-id) [enc](#%E6%97%A5%E6%9C%AC%E8%AA%9E) [image](#custom-id)\n\n\
             # One\n\n## Two {#custom-id}\n\n### 日本語 {#日本語}\n",
        );
        let anchors = build_anchor_map(&blocks);
        assert_eq!(resolve_anchor_url("#custom-id", &anchors), Some(2));
        assert_eq!(resolve_anchor_url("#CUSTOM-ID", &anchors), Some(2));
        assert_eq!(resolve_anchor_url("#日本語", &anchors), Some(3));
        assert_eq!(
            classify_link_target("#custom-id", &anchors),
            LinkAction::Anchor(2)
        );
        assert_eq!(
            classify_link_target("#%E6%97%A5%E6%9C%AC%E8%AA%9E", &anchors),
            LinkAction::Anchor(3)
        );
        assert_eq!(
            image_click_action(Some("#custom-id"), &anchors),
            ImageClickAction::Anchor(2)
        );
        let MdBlock::Paragraph(runs) = &blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(
            runs.iter()
                .find(|run| run.text == "go")
                .and_then(|run| run.url.as_deref()),
            Some("#custom-id")
        );
    }

    #[test]
    fn heading_anchors_handle_duplicates_and_nested_containers() {
        let blocks = parse_markdown("# Foo\n\n# Foo\n\n# Foo-1\n\n# Foo\n");
        let anchors = build_anchor_map(&blocks);
        assert_eq!(anchors.get("foo"), Some(&0));
        assert_eq!(anchors.get("foo-1"), Some(&1));
        assert_eq!(anchors.get("foo-1-1"), Some(&2));
        assert_eq!(anchors.get("foo-2"), Some(&3));

        let blocks = parse_markdown("> # Quoted Heading\n\n- # List Heading\n");
        let heading_index = |needle: &str| {
            blocks
                .iter()
                .position(|block| {
                    matches!(block, MdBlock::Heading { runs, .. } if heading_plain_text(runs) == needle)
                })
                .unwrap_or_else(|| panic!("missing heading {needle}: {blocks:?}"))
        };
        let anchors = build_anchor_map(&blocks);
        assert_eq!(
            anchors.get("quoted-heading"),
            Some(&heading_index("Quoted Heading"))
        );
        assert_eq!(
            anchors.get("list-heading"),
            Some(&heading_index("List Heading"))
        );
    }

    #[test]
    fn resolves_internal_anchor_urls_and_rejects_relative_or_unsafe() {
        let blocks = parse_markdown(
            "# Hello, World!\n\n## 日本語 見出し\n\n### Foo\n\n### Foo\n\n[jump](#hello-world)\n",
        );
        let anchors = build_anchor_map(&blocks);
        assert_eq!(resolve_anchor_url("#hello-world", &anchors), Some(0));
        assert_eq!(resolve_anchor_url("#HELLO-WORLD", &anchors), Some(0));
        assert_eq!(resolve_anchor_url("#日本語-見出し", &anchors), Some(1));
        assert_eq!(
            resolve_anchor_url(
                "#%E6%97%A5%E6%9C%AC%E8%AA%9E-%E8%A6%8B%E5%87%BA%E3%81%97",
                &anchors
            ),
            Some(1)
        );
        assert_eq!(resolve_anchor_url("#foo", &anchors), Some(2));
        assert_eq!(resolve_anchor_url("#foo-1", &anchors), Some(3));
        assert_eq!(resolve_anchor_url("#missing", &anchors), None);
        assert_eq!(resolve_anchor_url("#", &anchors), None);
        assert_eq!(resolve_anchor_url("hello-world", &anchors), None);
        assert_eq!(resolve_anchor_url("#%E6%97", &anchors), None);
        assert_eq!(
            resolve_anchor_url("https://example.com/#hello-world", &anchors),
            None
        );

        assert_eq!(
            classify_link_target("#hello-world", &anchors),
            LinkAction::Anchor(0)
        );
        assert_eq!(
            classify_link_target("#missing", &anchors),
            LinkAction::AnchorMissing
        );
        assert_eq!(
            classify_link_target("https://example.com", &anchors),
            LinkAction::External
        );
        assert_eq!(
            classify_link_target("mailto:a@b.example", &anchors),
            LinkAction::External
        );
        assert_eq!(
            classify_link_target("hello-world", &anchors),
            LinkAction::Ignore
        );
        assert_eq!(
            classify_link_target("javascript:alert(1)", &anchors),
            LinkAction::Ignore
        );
        assert_eq!(
            classify_link_target("file:///etc/passwd", &anchors),
            LinkAction::Ignore
        );
        assert_eq!(
            classify_link_target("data:text/html,hi", &anchors),
            LinkAction::Ignore
        );
        assert_eq!(
            classify_link_target("//example.com/x", &anchors),
            LinkAction::Ignore
        );

        let jump = blocks
            .iter()
            .find_map(|block| match block {
                MdBlock::Paragraph(runs) => runs
                    .iter()
                    .find(|run| run.text == "jump")
                    .map(|run| run.url.clone()),
                _ => None,
            })
            .expect("jump link");
        assert_eq!(jump.as_deref(), Some("#hello-world"));
    }

    #[test]
    fn internal_anchor_image_links_keep_link_priority_over_zoom() {
        let mut anchors = HashMap::new();
        anchors.insert("hello".to_string(), 2);
        assert_eq!(image_click_action(None, &anchors), ImageClickAction::Zoom);
        assert_eq!(
            image_click_action(Some("#hello"), &anchors),
            ImageClickAction::Anchor(2)
        );
        assert_eq!(
            image_click_action(Some("#missing"), &anchors),
            ImageClickAction::AnchorMissing
        );
        assert_eq!(
            image_click_action(Some("https://example.com"), &anchors),
            ImageClickAction::OpenLink
        );
        assert_eq!(
            image_click_action(Some("javascript:alert(1)"), &anchors),
            ImageClickAction::Zoom
        );
        assert_eq!(
            image_click_action(Some("relative.png"), &anchors),
            ImageClickAction::Zoom
        );
    }

    #[test]
    fn computes_and_clamps_anchor_scroll_offsets() {
        assert_eq!(compute_anchor_scroll_offset(100.0, 500.0, 1000.0), -400.0);
        assert_eq!(compute_anchor_scroll_offset(100.0, 50.0, 1000.0), 0.0);
        assert_eq!(compute_anchor_scroll_offset(100.0, 2000.0, 300.0), -300.0);
        assert_eq!(compute_anchor_scroll_offset(0.0, 25.0, 80.0), -25.0);
        assert_eq!(compute_anchor_scroll_offset(0.0, 25.0, -5.0), 0.0);
        assert_eq!(compute_anchor_scroll_offset(0.0, f32::NAN, 80.0), 0.0);
    }

    #[test]
    fn preview_scroll_state_keeps_position_on_edits_and_resets_on_document_change() {
        let path_a = Path::new("/doc/a.md");
        let path_b = Path::new("/doc/b.md");
        let mut state = MarkdownScrollState::default();
        assert!(!state.sync_document(Some(path_a), 1));
        assert!(!state.scroll_to_block(0));

        state.handle().set_offset(point(px(0.0), px(-120.0)));
        assert_eq!(state.offset_y(), -120.0);
        // Plain re-renders with the same document path and version keep scroll.
        assert!(!state.sync_document(Some(path_a), 1));
        assert_eq!(state.offset_y(), -120.0);

        // Editing bumps the buffer version but keeps the scroll offset.
        assert!(!state.sync_document(Some(path_a), 2));
        assert_eq!(state.offset_y(), -120.0);

        // Switching documents resets scroll.
        state.handle().set_offset(point(px(0.0), px(-80.0)));
        assert!(state.sync_document(Some(path_b), 2));
        assert_eq!(state.offset_y(), 0.0);

        // Explicit reset (preview off / reload) clears the document key too.
        state.handle().set_offset(point(px(0.0), px(-50.0)));
        state.reset();
        assert_eq!(state.offset_y(), 0.0);
        assert!(!state.sync_document(Some(path_b), 2));
    }

    fn applied_top(
        layout: &InlineBaselineLayout,
        item: InlineVerticalMetrics,
        index: usize,
    ) -> f32 {
        layout.line_height - layout.bottom_margins[index] - item.height
    }

    #[test]
    fn inline_baseline_aligns_text_and_inline_math() {
        let font_px = 14.0;
        let line_height = markdown_line_height_px(font_px);
        assert_eq!(line_height, 20.0);
        let text = InlineVerticalMetrics::text(font_px, line_height);
        assert_approx(text.height, 20.0);
        assert!(text.baseline > 0.0 && text.baseline < text.height);
        let text_baseline = text.baseline;
        let text_descent = text.descent();
        assert_approx(text_baseline + text_descent, text.height);

        // A fraction is taller than a body line and has a deeper descent.
        let math = InlineVerticalMetrics::math(25.0, 17.0);
        let layout = layout_inline_baseline(&[text, math]);
        assert_approx(layout.baseline_from_top, 17.0);
        assert_approx(layout.line_height, 25.0);
        assert_approx(layout.bottom_margins[0], 8.0 - text_descent);
        assert_approx(layout.bottom_margins[1], 0.0);

        let text_top = applied_top(&layout, text, 0);
        let math_top = applied_top(&layout, math, 1);
        assert_approx(text_top + text.baseline, math_top + math.baseline);
        assert_approx(text_top + text.baseline, layout.baseline_from_top);
    }

    #[test]
    fn inline_baseline_aligns_image_only_and_mixed_size_images() {
        let single = InlineVerticalMetrics::image(40.0);
        let layout = layout_inline_baseline(&[single]);
        assert_eq!(layout.baseline_from_top, 40.0);
        assert_eq!(layout.line_height, 40.0);
        assert_eq!(layout.bottom_margins, vec![0.0]);

        let small = InlineVerticalMetrics::image(16.0);
        let large = InlineVerticalMetrics::image(48.0);
        let layout = layout_inline_baseline(&[small, large]);
        assert_eq!(layout.baseline_from_top, 48.0);
        assert_eq!(layout.line_height, 48.0);
        assert_eq!(layout.bottom_margins, vec![0.0, 0.0]);
        // With items_end, both image bottoms land on the same line.
        assert_approx(applied_top(&layout, small, 0), 32.0);
        assert_approx(applied_top(&layout, large, 1), 0.0);

        // A small inline image aligns its bottom with the text baseline while
        // keeping its 4px bottom padding below it.
        let text = InlineVerticalMetrics::text(14.0, markdown_line_height_px(14.0));
        let image =
            InlineVerticalMetrics::image(16.0).with_vertical_padding(INLINE_IMAGE_VERTICAL_PADDING);
        assert_approx(image.descent(), INLINE_IMAGE_VERTICAL_PADDING);
        let layout = layout_inline_baseline(&[text, image]);
        let text_top = applied_top(&layout, text, 0);
        let image_top = applied_top(&layout, image, 1);
        let image_bottom = image_top + image.height - INLINE_IMAGE_VERTICAL_PADDING;
        assert_approx(text_top + text.baseline, image_bottom);
    }

    #[test]
    fn inline_baseline_heading_math_tracks_heading_text() {
        let font = latex_rust::MathFont::stix_two_math().expect("STIX Two Math");
        let body_size = math_font_size(false, None);
        let h1_size = math_font_size(false, Some(1));
        let body_tree =
            layout_math_tree(&font, r"x^2+\frac{1}{2}", false, body_size).expect("body tree");
        let h1_tree = layout_math_tree(&font, r"x^2+\frac{1}{2}", false, h1_size).expect("h1 tree");
        let body_math = math_metrics_from_box(&body_tree, body_size).expect("body metrics");
        let h1_math = math_metrics_from_box(&h1_tree, h1_size).expect("h1 metrics");
        assert!(body_math.height_px > body_math.baseline_px);
        assert!(body_math.baseline_px > 0.0);
        assert!(h1_math.height_px > body_math.height_px);
        assert_approx(h1_math.baseline_px / body_math.baseline_px, 24.0 / 14.0);
        assert_approx(h1_math.height_px / body_math.height_px, 24.0 / 14.0);
        assert!(layout_math_tree(&font, r"\frac{1}{", false, body_size).is_none());

        let h1_text = InlineVerticalMetrics::text(24.0, markdown_line_height_px(24.0));
        let h1_inline_math = InlineVerticalMetrics::math(h1_math.height_px, h1_math.baseline_px);
        let layout = layout_inline_baseline(&[h1_text, h1_inline_math]);
        let text_top = applied_top(&layout, h1_text, 0);
        let math_top = applied_top(&layout, h1_inline_math, 1);
        assert_approx(
            text_top + h1_text.baseline,
            math_top + h1_inline_math.baseline,
        );
    }

    type TestLineMetricsFn = fn(&str) -> Option<(f32, f32)>;

    struct TestPlatformTextSystem {
        inner: gpui::NoopTextSystem,
        ascent_em: f32,
        descent_em: f32,
        line_metrics: Option<TestLineMetricsFn>,
    }

    impl gpui::PlatformTextSystem for TestPlatformTextSystem {
        fn add_fonts(&self, fonts: Vec<std::borrow::Cow<'static, [u8]>>) -> anyhow::Result<()> {
            self.inner.add_fonts(fonts)
        }

        fn all_font_names(&self) -> Vec<String> {
            self.inner.all_font_names()
        }

        fn font_id(&self, descriptor: &Font) -> anyhow::Result<gpui::FontId> {
            self.inner.font_id(descriptor)
        }

        fn font_metrics(&self, font_id: gpui::FontId) -> gpui::FontMetrics {
            self.inner.font_metrics(font_id)
        }

        fn typographic_bounds(
            &self,
            font_id: gpui::FontId,
            glyph_id: gpui::GlyphId,
        ) -> anyhow::Result<gpui::Bounds<f32>> {
            self.inner.typographic_bounds(font_id, glyph_id)
        }

        fn advance(
            &self,
            font_id: gpui::FontId,
            glyph_id: gpui::GlyphId,
        ) -> anyhow::Result<gpui::Size<f32>> {
            self.inner.advance(font_id, glyph_id)
        }

        fn glyph_for_char(&self, font_id: gpui::FontId, ch: char) -> Option<gpui::GlyphId> {
            self.inner.glyph_for_char(font_id, ch)
        }

        fn glyph_raster_bounds(
            &self,
            params: &gpui::RenderGlyphParams,
        ) -> anyhow::Result<gpui::Bounds<gpui::DevicePixels>> {
            self.inner.glyph_raster_bounds(params)
        }

        fn rasterize_glyph(
            &self,
            params: &gpui::RenderGlyphParams,
            raster_bounds: gpui::Bounds<gpui::DevicePixels>,
        ) -> anyhow::Result<(gpui::Size<gpui::DevicePixels>, Vec<u8>)> {
            self.inner.rasterize_glyph(params, raster_bounds)
        }

        fn layout_line(
            &self,
            text: &str,
            font_size: Pixels,
            runs: &[gpui::FontRun],
        ) -> gpui::LineLayout {
            let mut layout = self.inner.layout_line(text, font_size, runs);
            let size = font_size.as_f32();
            let (ascent_em, descent_em) = self
                .line_metrics
                .and_then(|metrics| metrics(text))
                .unwrap_or((self.ascent_em, self.descent_em));
            layout.ascent = px(size * ascent_em);
            layout.descent = px(size * descent_em);
            layout
        }

        fn recommended_rendering_mode(
            &self,
            font_id: gpui::FontId,
            font_size: Pixels,
        ) -> gpui::TextRenderingMode {
            self.inner.recommended_rendering_mode(font_id, font_size)
        }
    }

    fn test_window_text_system(ascent_em: f32, descent_em: f32) -> WindowTextSystem {
        test_window_text_system_with_line_metrics(ascent_em, descent_em, None)
    }

    fn test_window_text_system_with_line_metrics(
        ascent_em: f32,
        descent_em: f32,
        line_metrics: Option<TestLineMetricsFn>,
    ) -> WindowTextSystem {
        let platform = Arc::new(TestPlatformTextSystem {
            inner: gpui::NoopTextSystem::new(),
            ascent_em,
            descent_em,
            line_metrics,
        });
        WindowTextSystem::new(Arc::new(gpui::TextSystem::new(platform)))
    }

    fn test_render_env<'a>(
        fallbacks: &'a FontFallbacks,
        loc: &'a npp_core::Localization,
        text_system: Option<&'a WindowTextSystem>,
    ) -> RenderEnv<'a> {
        RenderEnv {
            family: "monospace",
            fallbacks,
            base_dir: None,
            user_styles: None,
            loc,
            anchors: Arc::new(HashMap::new()),
            on_image_click: None,
            on_anchor_click: None,
            text_system,
        }
    }

    #[test]
    fn inline_baseline_uses_gpui_measured_text_metrics() {
        let fallbacks = crate::editor_view::fallback_fonts();
        let loc = npp_core::Localization::english();
        let text_system = test_window_text_system(0.8, 0.2);
        let measured_env = test_render_env(&fallbacks, &loc, Some(&text_system));
        let text_color = Hsla::from(rgb(0));
        let font_px = 14.0;
        let line_height = markdown_line_height_px(font_px);
        let text = text_metrics_for_runs(
            &measured_env,
            &[Run::plain("mixed text")],
            text_color,
            false,
            font_px,
            line_height,
        );
        assert_approx(text.height, line_height);
        // (20 - 14 * 0.8 - 14 * 0.2) / 2 + 14 * 0.8
        assert_approx(text.baseline, 14.2);
        let approximate = InlineVerticalMetrics::text(font_px, line_height);
        assert!((text.baseline - approximate.baseline).abs() > 0.1);

        // Mixed text, inline math and image align on the measured baseline.
        let math = InlineVerticalMetrics::math(25.0, 17.0);
        let image =
            InlineVerticalMetrics::image(16.0).with_vertical_padding(INLINE_IMAGE_VERTICAL_PADDING);
        let layout = layout_inline_baseline(&[text, math, image]);
        let text_top = applied_top(&layout, text, 0);
        let math_top = applied_top(&layout, math, 1);
        let image_top = applied_top(&layout, image, 2);
        let image_bottom = image_top + image.height - INLINE_IMAGE_VERTICAL_PADDING;
        assert_approx(text_top + text.baseline, math_top + math.baseline);
        assert_approx(text_top + text.baseline, image_bottom);
        assert_approx(text_top + text.baseline, layout.baseline_from_top);
        // Measured descent is 20 - 14.2 = 5.8, so the text bottom margin is
        // 8.0 - 5.8 rather than the approximate 8.0 - text.descent().
        assert_approx(layout.bottom_margins[0], 2.2);
        assert!((layout.bottom_margins[0] - (8.0 - approximate.descent())).abs() > 0.1);

        // Without a text system the renderer keeps the approximate fallback.
        let fallback_env = test_render_env(&fallbacks, &loc, None);
        assert_eq!(
            text_metrics_for_runs(
                &fallback_env,
                &[Run::plain("mixed text")],
                text_color,
                false,
                font_px,
                line_height,
            ),
            approximate
        );

        // Explicit newlines shape each line and report the last line's box.
        let multiline = text_metrics_for_runs(
            &measured_env,
            &[Run::plain("first\nsecond")],
            text_color,
            false,
            font_px,
            line_height,
        );
        assert_approx(multiline.height, line_height * 2.0);
        assert_approx(multiline.baseline, line_height + 14.2);

        // Without a text system explicit newlines keep the single-line
        // approximate fallback.
        assert_eq!(
            text_metrics_for_runs(
                &fallback_env,
                &[Run::plain("first\nsecond")],
                text_color,
                false,
                font_px,
                line_height,
            ),
            approximate
        );
    }

    #[test]
    fn inline_baseline_multiline_text_uses_last_line_metrics() {
        fn metrics_for_line(text: &str) -> Option<(f32, f32)> {
            match text {
                "first" => Some((0.9, 0.3)),
                "second" => Some((0.6, 0.25)),
                "" => Some((0.5, 0.2)),
                _ => None,
            }
        }

        let fallbacks = crate::editor_view::fallback_fonts();
        let loc = npp_core::Localization::english();
        let text_system =
            test_window_text_system_with_line_metrics(0.8, 0.2, Some(metrics_for_line));
        let measured_env = test_render_env(&fallbacks, &loc, Some(&text_system));
        let text_color = Hsla::from(rgb(0));
        let font_px = 14.0;
        let line_height = markdown_line_height_px(font_px);
        assert_eq!(line_height, 20.0);

        let multiline = text_metrics_for_runs(
            &measured_env,
            &[Run::plain("first\nsecond")],
            text_color,
            false,
            font_px,
            line_height,
        );
        assert_approx(multiline.height, 40.0);
        // The last line shapes to ascent 14 * 0.6 = 8.4 and descent
        // 14 * 0.25 = 3.5, giving a baseline offset of
        // (20 - 8.4 - 3.5) / 2 + 8.4 = 12.45 after the first line box.
        assert_approx(multiline.baseline, 32.45);

        // The first line's metrics do not determine the final baseline.
        let first_line = text_metrics_for_runs(
            &measured_env,
            &[Run::plain("first")],
            text_color,
            false,
            font_px,
            line_height,
        );
        assert!((multiline.baseline - line_height - first_line.baseline).abs() > 0.5);

        // Styled runs spanning the hard break are sliced by GPUI's shaping.
        let styled = text_metrics_for_runs(
            &measured_env,
            &[
                Run::styled(
                    "first",
                    InlineStyle {
                        bold: true,
                        ..InlineStyle::default()
                    },
                ),
                Run::plain("\nsecond"),
            ],
            text_color,
            false,
            font_px,
            line_height,
        );
        assert_approx(styled.height, 40.0);
        assert_approx(styled.baseline, 32.45);

        // A trailing newline creates an empty final line whose shaped metrics
        // determine the final baseline while both line boxes count in height.
        let trailing = text_metrics_for_runs(
            &measured_env,
            &[Run::plain("first\n")],
            text_color,
            false,
            font_px,
            line_height,
        );
        assert_approx(trailing.height, 40.0);
        let empty_offset = (20.0 - 14.0 * 0.5 - 14.0 * 0.2) / 2.0 + 14.0 * 0.5;
        assert_approx(trailing.baseline, 20.0 + empty_offset);

        // A mixed row aligns math with the multiline text's final baseline.
        let math = InlineVerticalMetrics::math(25.0, 17.0);
        let layout = layout_inline_baseline(&[multiline, math]);
        let text_top = applied_top(&layout, multiline, 0);
        let math_top = applied_top(&layout, math, 1);
        assert_approx(text_top + multiline.baseline, math_top + math.baseline);
        assert_approx(text_top + multiline.baseline, layout.baseline_from_top);
        assert_approx(layout.baseline_from_top, 32.45);
        assert_approx(layout.line_height, 40.45);

        // Without a text system explicit newlines keep the approximate fallback.
        let fallback_env = test_render_env(&fallbacks, &loc, None);
        assert_eq!(
            text_metrics_for_runs(
                &fallback_env,
                &[Run::plain("first\nsecond")],
                text_color,
                false,
                font_px,
                line_height,
            ),
            InlineVerticalMetrics::text(font_px, line_height)
        );
    }

    #[test]
    fn inline_baseline_handles_empty_and_invalid_metrics() {
        let empty = layout_inline_baseline(&[]);
        assert_eq!(empty.baseline_from_top, 0.0);
        assert_eq!(empty.line_height, 0.0);
        assert!(empty.bottom_margins.is_empty());
        assert!(inline_baseline_bottom_margins(&[]).is_empty());
        assert_eq!(markdown_line_height_px(0.0), 0.0);
        assert_eq!(text_baseline_offset(0.0, 0.0), 0.0);
        assert_eq!(text_baseline_offset(14.0, f32::NAN), 0.0);

        let invalid = layout_inline_baseline(&[InlineVerticalMetrics {
            height: f32::NAN,
            baseline: f32::INFINITY,
        }]);
        assert_eq!(invalid.line_height, 0.0);
        assert_eq!(invalid.bottom_margins, vec![0.0]);

        // Empty text chunks are not emitted as layout items; zero-height
        // metrics must still produce valid, non-negative alignment values.
        let zero = layout_inline_baseline(&[InlineVerticalMetrics::text(14.0, 0.0)]);
        assert_eq!(zero.line_height, 0.0);
        assert_eq!(zero.bottom_margins, vec![0.0]);
    }
}
