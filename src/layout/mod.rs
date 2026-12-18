mod frontmatter;
pub mod html;
mod math;
pub mod mermaid;
mod scripts;
pub mod table;

use crate::image::ImageMode;
use crate::theme::{parse_color, ColorSpec, Theme};
use crate::Spacing;
use comrak::nodes::{AstNode, ListType, NodeValue};
use std::sync::Arc;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;
// SyntaxSet/ThemeSet are shared singletons; see crate::highlight.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// A rendered line of styled text, ready for display.
#[derive(Debug, Clone)]
pub struct StyledLine {
    pub spans: Vec<StyledSpan>,
}

impl Default for StyledLine {
    fn default() -> Self {
        Self::new()
    }
}

impl StyledLine {
    pub fn new() -> Self {
        Self { spans: Vec::new() }
    }

    pub fn push(&mut self, span: StyledSpan) {
        self.spans.push(span);
    }

    pub fn plain(text: &str) -> Self {
        Self {
            spans: vec![StyledSpan {
                text: text.to_string(),
                style: SpanStyle::default(),
            }],
        }
    }

    pub fn empty() -> Self {
        Self { spans: Vec::new() }
    }

    pub fn width(&self) -> usize {
        self.spans.iter().map(|s| s.text.width()).sum()
    }
}

#[derive(Debug, Clone)]
pub struct StyledSpan {
    pub text: String,
    pub style: SpanStyle,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpanStyle {
    /// Parsed once, when the line is laid out: a document keeps its lines
    /// for as long as it is open, and a colour string per span was most of
    /// what a table or a long list held.
    pub fg: Option<ColorSpec>,
    pub bg: Option<ColorSpec>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub dim: bool,
    /// Shared: a link wrapped over several lines (or a table cell's
    /// fragments) holds one copy of its destination.
    pub link_url: Option<Arc<str>>,
    /// On a footnote reference: the footnote's name, whose text
    /// [`LayoutResult::footnotes`] holds.
    pub footnote: Option<Arc<str>>,
}

/// Merge adjacent spans that share a style into one, so a run of same-styled
/// words stays a contiguous string (keeps `--plain` output greppable and cuts
/// redundant escape sequences).
///
/// Merged in place, then trimmed to size: a document's lines are kept for as
/// long as it is open, and the room left over from merging was most of what
/// they held.
fn coalesce_line(line: &mut StyledLine) {
    line.spans.dedup_by(|span, last| {
        let same = last.style == span.style;
        if same {
            last.text.push_str(&span.text);
        }
        same
    });
    line.spans.shrink_to_fit();
    for span in &mut line.spans {
        span.text.shrink_to_fit();
    }
}

/// A heading recorded during layout, with the exact display-line index where
/// it lands. Used to build the TOC without a fragile substring reverse-scan.
#[derive(Debug, Clone)]
pub struct LayoutHeading {
    pub level: u8,
    pub text: String,
    /// The heading's text as GitHub sees it when it builds the anchor: inline
    /// code included, `--` not turned into a dash, `:rocket:` kept as written.
    /// `text` is what the TOC shows; this is what `#fragment` links match.
    pub anchor: String,
    pub line_index: usize,
    /// 1-based line in the (frontmatter-stripped) markdown source this heading
    /// was written on. Lets `Y` copy a section's *source* rather than its
    /// rendered form.
    pub source_line: usize,
}

/// A block image reserved in the text flow for graphics-protocol rendering.
/// The `image` is decoded once here; `build_tab` turns it into a protocol.
pub struct ImageSpec {
    pub line_index: usize,
    pub col_offset: u16,
    pub cols: u16,
    pub rows: u16,
    pub image: std::sync::Arc<image::DynamicImage>,
}

/// A fenced code block located in the rendered output, carrying the raw source
/// that `c` (code-hint mode) copies — the rendered rows are wrapped in box
/// borders and syntax colors, so they are useless as clipboard content.
#[derive(Debug, Clone)]
pub struct CodeBlockSpec {
    /// Display line of the block's top border.
    pub line_index: usize,
    /// Rows the block occupies, borders included.
    pub rows: usize,
    /// Fence info string's first word; empty when the fence was bare.
    pub lang: String,
    /// The block's literal text, tabs expanded, without a trailing newline.
    pub source: String,
}

/// Result of laying out a document: the display lines plus the headings and
/// their line positions.
pub struct LayoutResult {
    pub lines: Vec<StyledLine>,
    pub headings: Vec<LayoutHeading>,
    pub images: Vec<ImageSpec>,
    pub code_blocks: Vec<CodeBlockSpec>,
    /// Every footnote's text, laid out to be shown on its own (a popup)
    /// rather than at the end of the document.
    pub footnotes: Vec<FootnoteSpec>,
}

/// A footnote's text, laid out [`FOOTNOTE_INSET`] columns narrower than the
/// document, with no margin, so it fits a box drawn across the text column.
#[derive(Debug, Clone)]
pub struct FootnoteSpec {
    pub name: String,
    pub lines: Vec<StyledLine>,
}

/// How much narrower than the document a footnote is laid out: a border and
/// a space each side.
pub const FOOTNOTE_INSET: usize = 4;

/// Convert a comrak AST into a flat list of styled lines for rendering.
///
/// `graphics_font`: when `Some((cell_w, cell_h))`, block images are reserved as
/// blank rows and collected into `LayoutResult.images` for graphics-protocol
/// rendering; when `None`, images render inline as Unicode half-blocks.
#[allow(clippy::too_many_arguments)]
pub fn layout_document<'a>(
    root: &'a AstNode<'a>,
    theme: &Theme,
    width: u16,
    spacing: Spacing,
    center_margin: usize,
    base_dir: Option<&std::path::Path>,
    images: ImageMode,
    graphics_font: Option<(u16, u16)>,
) -> LayoutResult {
    layout_document_with_source(
        root,
        None,
        theme,
        width,
        spacing,
        center_margin,
        base_dir,
        images,
        graphics_font,
        None,
    )
}

/// `layout_document`, given the markdown `root` was parsed from. Heading
/// anchors then see the text exactly as written where smart punctuation
/// rewrote it (`--` stays `--`, a literal `–` stays `–`); without the source
/// they fall back to mapping dashes back to hyphens.
#[allow(clippy::too_many_arguments)]
pub fn layout_document_with_source<'a>(
    root: &'a AstNode<'a>,
    source: Option<&str>,
    theme: &Theme,
    width: u16,
    spacing: Spacing,
    center_margin: usize,
    base_dir: Option<&std::path::Path>,
    images: ImageMode,
    graphics_font: Option<(u16, u16)>,
    wide_tables: Option<WideTables>,
) -> LayoutResult {
    layout_document_opts(
        root,
        source,
        theme,
        width,
        spacing,
        center_margin,
        base_dir,
        images,
        graphics_font,
        wide_tables,
        true,
    )
}

/// `layout_document_with_source`, choosing whether code blocks are
/// syntax-highlighted. Colourless output passes `false`: highlighting is most
/// of the layout cost of a code-heavy document and its colours would be
/// dropped. The text is the same either way.
#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_document_opts<'a>(
    root: &'a AstNode<'a>,
    source: Option<&str>,
    theme: &Theme,
    width: u16,
    spacing: Spacing,
    center_margin: usize,
    base_dir: Option<&std::path::Path>,
    images: ImageMode,
    graphics_font: Option<(u16, u16)>,
    wide_tables: Option<WideTables>,
    highlight: bool,
) -> LayoutResult {
    if highlight {
        prewarm_code(root, &theme.code_theme);
    }
    let mut lines: Vec<StyledLine> = Vec::new();
    let headings = std::cell::RefCell::new(Vec::new());
    let image_specs = std::cell::RefCell::new(Vec::new());
    let code_blocks = std::cell::RefCell::new(Vec::new());
    let footnotes = std::cell::RefCell::new(Vec::new());
    let ctx = LayoutContext {
        theme,
        width: width as usize,
        indent: 0,
        list_depth: 0,
        block_depth: 0,
        spacing,
        margin: center_margin,
        syntax_set: crate::highlight::syntax_set(),
        highlight,
        theme_set: crate::highlight::theme_set(),
        base_dir,
        images,
        graphics_font,
        headings: &headings,
        image_specs: &image_specs,
        code_blocks: &code_blocks,
        footnotes: &footnotes,
        record_headings: true,
        in_note: false,
        source,
        wide_tables,
    };
    layout_node(root, &ctx, &mut lines);
    sanitize_lines(&mut lines);
    let mut footnotes = footnotes.into_inner();
    for f in &mut footnotes {
        sanitize_lines(&mut f.lines);
        f.name = crate::sanitize::sanitize_text(&f.name).into_owned();
    }
    LayoutResult {
        lines,
        headings: headings.into_inner(),
        images: image_specs.into_inner(),
        code_blocks: code_blocks.into_inner(),
        footnotes,
    }
}

/// Final pass over everything headed for the terminal: strip control bytes
/// from text and drop link destinations with disallowed schemes or embedded
/// controls. Untrusted markdown must not be able to emit escape sequences.
fn sanitize_lines(lines: &mut [StyledLine]) {
    use crate::sanitize::{sanitize_text, sanitize_url};
    use std::borrow::Cow;
    for line in lines.iter_mut() {
        for span in line.spans.iter_mut() {
            if let Cow::Owned(clean) = sanitize_text(&span.text) {
                span.text = clean;
            }
            if let Some(url) = span.style.link_url.take() {
                // Nearly always clean: keep the shared copy then.
                span.style.link_url =
                    sanitize_url(&url).map(|clean| if *clean == *url { url } else { clean.into() });
            }
            // A footnote's name is shown (the popup's title, its hint), so
            // it is cleaned like text; `FootnoteSpec::name` gets the same.
            if let Some(name) = &mut span.style.footnote {
                if let Cow::Owned(clean) = sanitize_text(name) {
                    *name = clean.into();
                }
            }
        }
    }
}

struct LayoutContext<'a> {
    theme: &'a Theme,
    width: usize,
    indent: usize,
    list_depth: usize,
    /// How many blockquotes/lists enclose this walk. Layout recurses once per
    /// level, so it is capped at `MAX_BLOCK_DEPTH` (see `layout_flattened`).
    block_depth: usize,
    spacing: Spacing,
    margin: usize,
    syntax_set: &'a SyntaxSet,
    /// Syntax-highlight code blocks. Off for colourless output, where the
    /// colours would be thrown away: each code line is then one span.
    highlight: bool,
    theme_set: &'a ThemeSet,
    base_dir: Option<&'a std::path::Path>,
    images: ImageMode,
    /// `Some((cell_w, cell_h))` → graphics mode: reserve rows + collect specs.
    graphics_font: Option<(u16, u16)>,
    headings: &'a std::cell::RefCell<Vec<LayoutHeading>>,
    image_specs: &'a std::cell::RefCell<Vec<ImageSpec>>,
    code_blocks: &'a std::cell::RefCell<Vec<CodeBlockSpec>>,
    footnotes: &'a std::cell::RefCell<Vec<FootnoteSpec>>,
    // Only the top-level walk writes into the shared `lines`, so only it can
    // record correct absolute line indices. Nested walks (blockquotes, list
    // items) build into their own buffers, so they don't record headings.
    record_headings: bool,
    /// Laying out a footnote's text for its popup: a definition met here is
    /// not recorded again (the document walk records each one once), or a
    /// note nested in a note would be laid out twice per level.
    in_note: bool,
    /// The parsed markdown, when the caller has it; see `heading_anchor_text`.
    source: Option<&'a str>,
    /// Room a top-level table may take beyond `width`; see [`WideTables`].
    wide_tables: Option<WideTables>,
}

/// Room for a table or diagram wider than the text column. The reader keeps
/// prose to a readable width, but a table or mermaid diagram that needs more
/// columns than that can use the whole window: it is laid out against
/// `width` columns instead, centred in them, starting no further left than
/// column `left`. Only top-level ones do; one inside a list or quote keeps
/// the width of what holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WideTables {
    pub width: usize,
    pub left: usize,
}

impl<'a> LayoutContext<'a> {
    /// Add left margin to a line for content centering.
    fn add_margin(&self, line: &mut StyledLine) {
        if self.margin > 0 {
            line.spans.insert(
                0,
                StyledSpan {
                    text: " ".repeat(self.margin),
                    style: SpanStyle::default(),
                },
            );
        }
    }

    fn spacing_lines(&self) -> usize {
        match self.spacing {
            Spacing::Compact => 0,
            Spacing::Normal => 1,
            Spacing::Relaxed => 2,
        }
    }
}

fn add_spacing(ctx: &LayoutContext, lines: &mut Vec<StyledLine>) {
    for _ in 0..ctx.spacing_lines() {
        lines.push(StyledLine::empty());
    }
}

/// Drop trailing blank lines (all-whitespace spans) from a buffer. Used before
/// wrapping child content in a bar/indent so trailing spacing doesn't become a
/// stray `│ ` bar line or an indented run of spaces.
fn trim_trailing_blank(lines: &mut Vec<StyledLine>) {
    while lines
        .last()
        .is_some_and(|l| l.spans.iter().all(|s| s.text.trim().is_empty()))
    {
        lines.pop();
    }
}

fn layout_node<'a>(node: &'a AstNode<'a>, ctx: &LayoutContext, lines: &mut Vec<StyledLine>) {
    let data = node.data.borrow();
    match &data.value {
        NodeValue::Document => {
            drop(data);
            for child in node.children() {
                layout_node(child, ctx, lines);
            }
        }
        NodeValue::Heading(heading) => {
            let level = heading.level;
            drop(data);
            layout_heading(node, level, ctx, lines);
        }
        NodeValue::Paragraph => {
            drop(data);
            layout_paragraph(node, ctx, lines);
        }
        NodeValue::CodeBlock(cb) => {
            let info = cb.info.clone();
            let literal = cb.literal.clone();
            drop(data);
            layout_code_block(&info, &literal, ctx, lines);
        }
        NodeValue::BlockQuote => {
            drop(data);
            layout_blockquote(node, ctx, lines, 0);
        }
        NodeValue::List(list) => {
            let list_type = list.list_type;
            let start = list.start;
            drop(data);
            layout_list(node, list_type, start, ctx, lines);
        }
        NodeValue::Item(_) => {
            drop(data);
            for child in node.children() {
                layout_node(child, ctx, lines);
            }
        }
        NodeValue::ThematicBreak => {
            drop(data);
            layout_hr(ctx, lines);
        }
        NodeValue::DescriptionList => {
            drop(data);
            layout_description_list(node, ctx, lines);
        }
        NodeValue::Table(..) => {
            drop(data);
            table::layout_table(node, ctx, lines);
        }
        NodeValue::SoftBreak | NodeValue::LineBreak => {
            drop(data);
        }
        NodeValue::HtmlBlock(hb) => {
            let literal = hb.literal.clone();
            let first_line = data.sourcepos.start.line;
            drop(data);
            // Raw HTML is mapped onto ink's own blocks and styles (images,
            // headings, paragraphs, rules); tags are never shown raw.
            html::layout_html_block(&literal, first_line, ctx, lines);
        }
        NodeValue::FootnoteDefinition(ref fd) => {
            let name = fd.name.clone();
            drop(data);
            if !ctx.in_note {
                record_footnote(node, &name, ctx);
            }
            let label = StyledSpan {
                text: format!("[^{name}]: "),
                style: SpanStyle {
                    fg: Some(parse_color(&ctx.theme.colors.link)),
                    bold: true,
                    ..Default::default()
                },
            };
            let children: Vec<_> = node.children().collect();
            // Common case: a single paragraph. Render the label inline with the
            // text (was on its own line with a dangling colon).
            let single_para = children.len() == 1
                && matches!(children[0].data.borrow().value, NodeValue::Paragraph);
            if single_para {
                let mut spans = vec![label];
                spans.extend(collect_inline_spans(children[0], ctx));
                lines.extend(wrap_spans(spans, ctx.width, 0, ctx.margin));
            } else {
                let mut line = StyledLine::new();
                ctx.add_margin(&mut line);
                line.push(label);
                lines.push(line);
                for child in node.children() {
                    layout_node(child, ctx, lines);
                }
            }
            add_spacing(ctx, lines);
        }
        _ => {
            drop(data);
            for child in node.children() {
                layout_node(child, ctx, lines);
            }
        }
    }
}

/// Lay out a footnote definition's blocks again on their own, narrower and
/// with no margin, so the reader can show the note in a box over the text.
fn record_footnote<'a>(node: &'a AstNode<'a>, name: &str, ctx: &LayoutContext) {
    let body_ctx = LayoutContext {
        theme: ctx.theme,
        width: ctx.width.saturating_sub(FOOTNOTE_INSET).max(8),
        indent: 0,
        list_depth: 0,
        block_depth: ctx.block_depth + 1,
        spacing: ctx.spacing,
        margin: 0,
        syntax_set: ctx.syntax_set,
        highlight: ctx.highlight,
        theme_set: ctx.theme_set,
        base_dir: ctx.base_dir,
        // Pictures belong in the document; in a note their alt text shows.
        images: ImageMode::Off,
        headings: ctx.headings,
        image_specs: ctx.image_specs,
        code_blocks: ctx.code_blocks,
        footnotes: ctx.footnotes,
        graphics_font: None,
        record_headings: false,
        in_note: true,
        // A note's tables fit the popup, not the window.
        wide_tables: None,
        source: ctx.source,
    };
    let mut body = Vec::new();
    for child in node.children() {
        layout_node(child, &body_ctx, &mut body);
    }
    while body
        .last()
        .is_some_and(|l| l.spans.iter().all(|s| s.text.trim().is_empty()))
    {
        body.pop();
    }
    ctx.footnotes.borrow_mut().push(FootnoteSpec {
        name: name.to_string(),
        lines: body,
    });
}

fn layout_heading<'a>(
    node: &'a AstNode<'a>,
    level: u8,
    ctx: &LayoutContext,
    lines: &mut Vec<StyledLine>,
) {
    let source_line = node.data.borrow().sourcepos.start.line;
    let spans = collect_inline_spans(node, ctx);
    layout_heading_spans(
        level,
        spans,
        &collect_child_text(node),
        &heading_anchor_text(node, ctx.source),
        source_line,
        ctx,
        lines,
    );
}

/// A heading's text the way GitHub reads it to build the anchor: markup
/// removed, but inline code kept, emoji shortcodes kept as `:name:`, and
/// smart punctuation undone (`--` was turned into `–`). Only dashes need
/// undoing: curly quotes and ellipses are punctuation the slug drops anyway.
fn heading_anchor_text<'a>(node: &'a AstNode<'a>, source: Option<&str>) -> String {
    let mut text = String::new();
    for inner in node.descendants().skip(1) {
        let data = inner.data.borrow();
        match data.value {
            NodeValue::Text(ref t) => {
                if !t.contains(['\u{2013}', '\u{2014}']) {
                    text.push_str(t);
                } else if let Some(raw) = source_slice(source, data.sourcepos) {
                    text.push_str(raw);
                } else {
                    text.push_str(&t.replace('\u{2014}', "---").replace('\u{2013}', "--"));
                }
            }
            NodeValue::Code(ref c) => text.push_str(&c.literal),
            NodeValue::ShortCode(ref s) => {
                text.push(':');
                text.push_str(&s.code);
                text.push(':');
            }
            _ => {}
        }
    }
    text
}

/// The source a single-line inline node was parsed from (comrak columns are
/// 1-based, inclusive, in bytes). `None` when it spans lines, falls outside
/// the source, or holds an entity reference (`&amp;` would slug as "amp").
fn source_slice(source: Option<&str>, pos: comrak::nodes::Sourcepos) -> Option<&str> {
    if pos.start.line != pos.end.line || pos.start.column == 0 {
        return None;
    }
    let line = source?.lines().nth(pos.start.line.checked_sub(1)?)?;
    let raw = line.get(pos.start.column - 1..pos.end.column)?;
    (!raw.contains('&')).then_some(raw)
}

/// Lay out a heading from its inline spans; `text` is its plain text for the
/// TOC, `anchor` its text for `#fragment` matching (see `LayoutHeading`), and
/// `source_line` the 1-based source line it was written on. Shared by
/// markdown headings and HTML `<h1>`..`<h6>`.
#[allow(clippy::too_many_arguments)]
fn layout_heading_spans(
    level: u8,
    mut spans: Vec<StyledSpan>,
    text: &str,
    anchor: &str,
    source_line: usize,
    ctx: &LayoutContext,
    lines: &mut Vec<StyledLine>,
) {
    let color = match level {
        1 => &ctx.theme.colors.heading1,
        2 => &ctx.theme.colors.heading2,
        3 => &ctx.theme.colors.heading3,
        4 => &ctx.theme.colors.heading4,
        5 => &ctx.theme.colors.heading5,
        _ => &ctx.theme.colors.heading6,
    };

    // Extra spacing before headings
    lines.push(StyledLine::empty());
    if level <= 2 {
        lines.push(StyledLine::empty());
    }

    let glyphs = crate::glyphs::current();
    let prefix = match level {
        1..=3 => glyphs.heading[level as usize - 1],
        _ => "  ",
    };
    let prefix_w = prefix.width();

    // Record the heading's exact display-line index for the TOC, and the
    // source line it came from so `Y` can slice the section out of the source.
    if ctx.record_headings {
        ctx.headings.borrow_mut().push(LayoutHeading {
            level,
            // Sanitized here, not by `sanitize_lines`: heading text reaches the
            // screen through the TOC sidebar and the copy status line, neither
            // of which is a `StyledLine`.
            text: crate::sanitize::sanitize_text(text).into_owned(),
            anchor: anchor.to_string(),
            line_index: lines.len(),
            source_line,
        });
    }

    // Wrap the heading text so long headings don't overflow; the colored
    // prefix goes on the first line, continuation lines align under the text.
    for span in &mut spans {
        span.style.fg = Some(parse_color(color));
        span.style.bold = true;
    }
    let content_lines = wrap_spans(spans, ctx.width.saturating_sub(prefix_w), 0, 0);
    for (i, cline) in content_lines.into_iter().enumerate() {
        let mut line = StyledLine::new();
        ctx.add_margin(&mut line);
        if i == 0 {
            line.push(StyledSpan {
                text: prefix.to_string(),
                style: SpanStyle {
                    fg: Some(parse_color(color)),
                    ..Default::default()
                },
            });
        } else {
            line.push(StyledSpan {
                text: " ".repeat(prefix_w),
                style: SpanStyle::default(),
            });
        }
        line.spans.extend(cline.spans);
        lines.push(line);
    }
    add_spacing(ctx, lines);
}

fn layout_paragraph<'a>(node: &'a AstNode<'a>, ctx: &LayoutContext, lines: &mut Vec<StyledLine>) {
    // Try to render standalone images as block-level elements (graphics
    // protocol when available, else half-block pixels).
    if ctx.images != ImageMode::Off {
        if let Some(image_lines) = try_render_image_block(node, ctx, lines.len()) {
            lines.extend(image_lines);
            add_spacing(ctx, lines);
            return;
        }
    }

    // `$$…$$` gets lines of its own: the paragraph is split around it.
    let is_display =
        |n: &'a AstNode<'a>| matches!(&n.data.borrow().value, NodeValue::Math(m) if m.display_math);
    if node.children().any(is_display) {
        let mut run: Vec<&'a AstNode<'a>> = Vec::new();
        let flush = |run: &mut Vec<&'a AstNode<'a>>, lines: &mut Vec<StyledLine>| {
            let mut spans = Vec::new();
            collect_inline_seq(run.drain(..), ctx, &mut spans, &SpanStyle::default(), 0);
            // The line breaks around the display block are not text.
            while spans.first().is_some_and(|s| s.text.trim().is_empty()) {
                spans.remove(0);
            }
            while spans.last().is_some_and(|s| s.text.trim().is_empty()) {
                spans.pop();
            }
            if let Some(first) = spans.first_mut() {
                first.text = first.text.trim_start().to_string();
            }
            if let Some(last) = spans.last_mut() {
                last.text = last.text.trim_end().to_string();
            }
            if !spans.is_empty() {
                lines.extend(wrap_spans(spans, ctx.width, ctx.indent, ctx.margin));
            }
        };
        for child in node.children() {
            if is_display(child) {
                flush(&mut run, lines);
                if let NodeValue::Math(ref m) = child.data.borrow().value {
                    layout_display_math(&m.literal, ctx, lines);
                }
            } else {
                run.push(child);
            }
        }
        flush(&mut run, lines);
        add_spacing(ctx, lines);
        return;
    }

    let spans = collect_inline_spans(node, ctx);
    let wrapped = wrap_spans(spans, ctx.width, ctx.indent, ctx.margin);
    lines.extend(wrapped);
    add_spacing(ctx, lines);
}

/// Display math (`$$…$$`, ```` ```math ````): the Unicode approximation on
/// lines of its own, indented, in the code colour. Lines too wide for the
/// view are broken, never clipped.
fn layout_display_math(latex: &str, ctx: &LayoutContext, lines: &mut Vec<StyledLine>) {
    const INDENT: usize = 4;
    let style = SpanStyle {
        fg: Some(parse_color(&ctx.theme.colors.code_fg)),
        ..Default::default()
    };
    let room = ctx.width.saturating_sub(INDENT).max(1);
    let ascii = crate::glyphs::current().ascii;
    let mut rows = math::render_display(latex, ascii);
    // A 2-D formula cut row by row would interleave numerator, bar and
    // denominator: when it is too wide, use the one-line forms, which wrap.
    if rows.len() > 1 && rows.iter().any(|r| r.width() > room) {
        rows = math::render_display_flat(latex, ascii);
    }
    for row in rows {
        for part in split_by_width(&row, room) {
            let mut line = StyledLine::new();
            ctx.add_margin(&mut line);
            line.push(StyledSpan {
                text: " ".repeat(INDENT),
                style: SpanStyle::default(),
            });
            line.push(StyledSpan {
                text: part,
                style: style.clone(),
            });
            lines.push(line);
        }
    }
}

/// An image a paragraph can render as a block: source, alt text, and the
/// link destination when the image is wrapped in one (`[![alt](img)](url)`
/// badges/linked screenshots).
struct BlockImage {
    url: String,
    alt: String,
    link: Option<String>,
}

/// Collect the paragraph's images when the paragraph is images and nothing
/// else — a single one, several in a row (galleries), or link-wrapped —
/// separated only by whitespace/breaks. Returns `None` when images mix with
/// text (those stay inline).
fn collect_block_images<'a>(node: &'a AstNode<'a>) -> Option<Vec<BlockImage>> {
    let mut images = Vec::new();
    for child in node.children() {
        let data = child.data.borrow();
        match data.value {
            NodeValue::Image(ref img) => {
                let url = img.url.clone();
                drop(data);
                images.push(BlockImage {
                    url,
                    alt: collect_child_text(child),
                    link: None,
                });
            }
            NodeValue::Link(ref l) => {
                let link = l.url.clone();
                drop(data);
                let inner: Vec<_> = child.children().collect();
                if inner.len() != 1 {
                    return None;
                }
                let inner_data = inner[0].data.borrow();
                let NodeValue::Image(ref img) = inner_data.value else {
                    return None;
                };
                let url = img.url.clone();
                drop(inner_data);
                images.push(BlockImage {
                    url,
                    alt: collect_child_text(inner[0]),
                    link: Some(link),
                });
            }
            NodeValue::SoftBreak | NodeValue::LineBreak => {}
            NodeValue::Text(ref t) if t.trim().is_empty() => {}
            _ => return None,
        }
    }
    (!images.is_empty()).then_some(images)
}

/// If the paragraph contains only images, render each as a block: in
/// graphics mode, reserve blank rows and record an `ImageSpec` (the draw loop
/// paints the pixels); otherwise render Unicode half-blocks. `start_line` is
/// the index the returned lines will occupy in the document.
fn try_render_image_block<'a>(
    node: &'a AstNode<'a>,
    ctx: &LayoutContext,
    start_line: usize,
) -> Option<Vec<StyledLine>> {
    let images = collect_block_images(node)?;
    let mut lines: Vec<StyledLine> = Vec::new();
    for img in &images {
        let block = image_block_lines(
            &img.url,
            &img.alt,
            img.link.as_deref(),
            ctx,
            start_line + lines.len(),
        );
        lines.extend(block);
    }
    Some(lines)
}

/// Render one image as block-level lines: pixels (graphics protocol or
/// half-blocks) plus caption, or a placeholder line that states why the
/// image could not be shown — a silently degraded image is indistinguishable
/// from a rendering bug (issue #3).
fn image_block_lines(
    url: &str,
    alt: &str,
    link: Option<&str>,
    ctx: &LayoutContext,
    start_line: usize,
) -> Vec<StyledLine> {
    let placeholder = |detail: String| {
        let alt_display = if alt.is_empty() { url } else { alt };
        let mut line = StyledLine::new();
        ctx.add_margin(&mut line);
        line.push(StyledSpan {
            text: format!(
                "{} {alt_display} ({detail})",
                crate::glyphs::current().image
            ),
            style: SpanStyle {
                fg: Some(parse_color(&ctx.theme.colors.link_url)),
                italic: true,
                link_url: link.map(Arc::from),
                ..Default::default()
            },
        });
        vec![line]
    };
    // Half-block pixels are block glyphs too: in ASCII mode the image is
    // named, not drawn.
    if crate::glyphs::current().ascii && ctx.graphics_font.is_none() {
        return placeholder("image; not drawn in ASCII mode".into());
    }
    let image_data =
        match crate::image::load_decoded(url, ctx.base_dir, ctx.images, Some(&ctx.theme.colors.fg))
        {
            Ok(data) => data,
            Err(crate::image::ImageUnavailable::RemoteBlocked) => {
                return placeholder(format!(
                    "remote image {} pass --remote-images to load",
                    crate::glyphs::current().dash
                ));
            }
            Err(crate::image::ImageUnavailable::NotFound) => {
                return placeholder(if alt.is_empty() {
                    "image not found".into()
                } else {
                    format!("image not found: {url}")
                });
            }
            Err(crate::image::ImageUnavailable::Failed) => {
                return placeholder(if alt.is_empty() {
                    "cannot decode image".into()
                } else {
                    format!("cannot decode image: {url}")
                });
            }
        };

    // Graphics mode (top-level only, like heading indices): reserve blank rows
    // sized to the image and record a spec for the draw loop to paint.
    if let Some(font) = ctx.graphics_font {
        if ctx.record_headings {
            use image::GenericImageView;
            let (iw, ih) = image_data.dimensions();
            // `ctx.width` is already the content width; the centering margin
            // is applied via `col_offset` (the half-block branch below uses
            // `ctx.width` the same way). Subtracting the margin here again
            // shrank graphics images by the margin.
            let max_cols = ctx.width.max(1) as u16;
            let (cols, rows) =
                crate::graphics::cell_dimensions(iw, ih, font, max_cols, MAX_IMAGE_ROWS);
            let mut image_lines: Vec<StyledLine> = Vec::with_capacity(rows as usize + 2);
            image_lines.push(StyledLine::empty()); // gap before
            let img_start = start_line + image_lines.len();
            for _ in 0..rows {
                image_lines.push(StyledLine::empty());
            }
            ctx.image_specs.borrow_mut().push(ImageSpec {
                line_index: img_start,
                col_offset: ctx.margin as u16,
                cols,
                rows,
                image: image_data,
            });
            push_image_caption(alt, link, ctx, &mut image_lines);
            return image_lines;
        }
        // Nested (blockquote/list) graphics images aren't positioned reliably;
        // fall through to half-blocks.
    }

    let Some(mut image_lines) = crate::image::render_halfblock(
        &image_data,
        ctx.width,
        ctx.margin,
        image_backdrop(ctx.theme),
    ) else {
        return placeholder("cannot decode image".into());
    };
    push_image_caption(alt, link, ctx, &mut image_lines);
    image_lines
}

/// The color transparent image regions composite over: the theme's own
/// background, or black/white matched to the theme's darkness when the theme
/// leaves the terminal background untouched. Half-block cells are opaque, so
/// somebody has to pick the "behind the image" color.
fn image_backdrop(theme: &Theme) -> (u8, u8, u8) {
    if let Some(bg) = &theme.colors.bg {
        return crate::theme::hex_to_rgb(bg);
    }
    // A `default` foreground says nothing about the theme's darkness; ask
    // the terminal instead.
    if parse_color(&theme.colors.fg) == ColorSpec::Default {
        return if crate::theme::detect::is_dark_background() {
            (0, 0, 0)
        } else {
            (255, 255, 255)
        };
    }
    let (r, g, b) = crate::theme::hex_to_rgb(&theme.colors.fg);
    let luminance = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
    // Light foreground → dark theme → composite over black; else white.
    if luminance > 128.0 {
        (0, 0, 0)
    } else {
        (255, 255, 255)
    }
}

/// Maximum rows a graphics-protocol image may occupy in the text flow.
const MAX_IMAGE_ROWS: u16 = 30;

/// Extract `(src, alt)` from every `<img>` tag in a raw HTML fragment.
/// Tolerant by design: any attribute order, single/double/no quotes,
/// self-closing or not. Tags without a `src` are skipped. Quote-aware:
/// `src=` inside another attribute's quoted value is never mistaken for the
/// real attribute, and a `>` inside quotes does not end the tag. Layout reads
/// images through `html::tokenize` directly; this is the scanner's test probe.
#[cfg(test)]
fn extract_html_images(html: &str) -> Vec<(String, String)> {
    html::tokenize(html)
        .into_iter()
        .filter_map(|token| match token {
            html::Token::Open { name, attrs, .. } if name == "img" => html::img_src_alt(&attrs),
            _ => None,
        })
        .collect()
}

/// Scan an HTML tag body (everything after the tag name) into attribute
/// `(name, value)` pairs, names ASCII-lowercased. Walks character by
/// character: attribute name, optional `=`, value in single/double quotes
/// (a `>` inside quotes does NOT end the tag) or unquoted. The tag ends at
/// the first unquoted `>`. Returns the attributes and the byte offset just
/// past that `>`, or `None` when the tag never closes.
fn scan_tag_attrs(rest: &str) -> Option<(Vec<(String, String)>, usize)> {
    let bytes = rest.as_bytes();
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Skip whitespace and the self-closing slash.
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'>' {
            return Some((attrs, i + 1));
        }
        // Attribute name: up to whitespace, `=`, `>`, or `/`.
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let name = rest[name_start..i].to_ascii_lowercase();
        // Optional `=` (whitespace allowed around it), then the value.
        let mut j = i;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        let mut value = String::new();
        if j < bytes.len() && bytes[j] == b'=' {
            j += 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= bytes.len() {
                return None;
            }
            match bytes[j] {
                quote @ (b'"' | b'\'') => {
                    // Unterminated quote ⇒ the tag never closes.
                    let close = rest[j + 1..].find(quote as char)?;
                    value = rest[j + 1..j + 1 + close].to_string();
                    i = j + 1 + close + 1;
                }
                _ => {
                    let value_start = j;
                    while j < bytes.len()
                        && !bytes[j].is_ascii_whitespace()
                        && !matches!(bytes[j], b'>' | b'/')
                    {
                        j += 1;
                    }
                    value = rest[value_start..j].to_string();
                    i = j;
                }
            }
        }
        if !name.is_empty() {
            attrs.push((name, value));
        }
    }
    None
}

/// Append the image's alt text as an italic caption line. A link-wrapped
/// image carries its destination on the caption so hint-mode/opening still
/// reach it (the pixels themselves aren't clickable); with a link but no alt,
/// the destination is the caption.
fn push_image_caption(
    alt: &str,
    link: Option<&str>,
    ctx: &LayoutContext,
    lines: &mut Vec<StyledLine>,
) {
    let text = match (alt.is_empty(), link) {
        (false, _) => alt.to_string(),
        (true, Some(url)) => url.to_string(),
        (true, None) => return,
    };
    let mut caption = StyledLine::new();
    ctx.add_margin(&mut caption);
    caption.push(StyledSpan {
        text: format!("  {text}"),
        style: SpanStyle {
            fg: Some(parse_color(&ctx.theme.colors.link_url)),
            italic: true,
            link_url: link.map(Arc::from),
            ..Default::default()
        },
    });
    lines.push(caption);
}

/// Expand tabs to spaces at 4-column tab stops, tracking the display column
/// per line. Terminal cells can't render `\t`; left unexpanded it breaks the
/// code-box borders and every downstream width calculation.
fn expand_tabs(text: &str) -> String {
    const TAB_STOP: usize = 4;
    let mut out = String::with_capacity(text.len());
    let mut col = 0usize;
    for ch in text.chars() {
        match ch {
            '\t' => {
                let spaces = TAB_STOP - (col % TAB_STOP);
                out.extend(std::iter::repeat_n(' ', spaces));
                col += spaces;
            }
            '\n' => {
                out.push('\n');
                col = 0;
            }
            _ => {
                out.push(ch);
                col += UnicodeWidthChar::width(ch).unwrap_or(0);
            }
        }
    }
    out
}

/// Highlight the document's code blocks on worker threads before the layout
/// walks it, so the walk finds them in the highlight cache (on a rebuild
/// they are there already). The blocks and their text are taken exactly as
/// [`layout_code_block`] takes them; one it ends up not drawing (inside an
/// HTML block, say) only costs the work.
fn prewarm_code<'a>(root: &'a AstNode<'a>, code_theme: &str) {
    let mut blocks: Vec<(String, String)> = Vec::new();
    for node in root.descendants() {
        if let NodeValue::CodeBlock(cb) = &node.data.borrow().value {
            let lang = cb.info.split_whitespace().next().unwrap_or("");
            if lang == crate::parser::frontmatter::FENCE_INFO || lang == "math" || lang == "mermaid"
            {
                continue;
            }
            blocks.push((lang.to_string(), expand_tabs(&cb.literal)));
        }
    }
    crate::highlight::prewarm(
        blocks
            .iter()
            .map(|(lang, literal)| (lang.as_str(), literal.as_str()))
            .collect(),
        code_theme,
    );
}

fn layout_code_block(info: &str, literal: &str, ctx: &LayoutContext, lines: &mut Vec<StyledLine>) {
    let lang = info.split_whitespace().next().unwrap_or("");
    let start_line = lines.len();

    // `--frontmatter`: the metadata box (see `parser::frontmatter::prepare`).
    if lang == crate::parser::frontmatter::FENCE_INFO {
        let format = info.split_whitespace().nth(1).unwrap_or("");
        frontmatter::layout_frontmatter(format, literal, ctx, lines);
        return;
    }

    // ```math: display math. `c` still copies the LaTeX source.
    if lang == "math" {
        let start_line = lines.len();
        layout_display_math(literal, ctx, lines);
        if ctx.record_headings && lines.len() > start_line {
            ctx.code_blocks.borrow_mut().push(CodeBlockSpec {
                line_index: start_line,
                rows: lines.len() - start_line,
                lang: "math".to_string(),
                source: literal.trim_end_matches('\n').to_string(),
            });
        }
        add_spacing(ctx, lines);
        return;
    }

    // Mermaid diagrams get special rendering. Like a table, a top-level
    // diagram that needs more than the text column may use the whole window
    // (see `WideTables`), centred there: a sequence diagram that would
    // otherwise be listed message by message gets drawn.
    if lang == "mermaid" {
        if let Some(wide) = ctx
            .wide_tables
            .filter(|w| ctx.record_headings && w.width > ctx.width)
        {
            let mut drawn =
                mermaid::render_mermaid_in(literal, ctx.theme, wide.width, 0, ctx.width);
            let need = drawn.iter().map(StyledLine::width).max().unwrap_or(0);
            if need > ctx.width {
                let margin = wide.left + wide.width.saturating_sub(need) / 2;
                for line in &mut drawn {
                    line.spans.insert(
                        0,
                        StyledSpan {
                            text: " ".repeat(margin),
                            style: SpanStyle::default(),
                        },
                    );
                }
                lines.extend(drawn);
                return;
            }
        }
        let mermaid_lines = mermaid::render_mermaid(literal, ctx.theme, ctx.width, ctx.margin);
        lines.extend(mermaid_lines);
        return;
    }

    // Expand tabs before highlighting and width math (tab-indented Go code
    // otherwise misaligns the box borders and loses its indentation).
    let literal = expand_tabs(literal);
    let literal = literal.as_str();

    // Match the code box to the content width (was capped at 80, making code
    // blocks narrower than paragraphs on wide layouts).
    let border_width = ctx.width.max(8);
    let content_w = border_width.saturating_sub(4); // │ + space + content + space + │
    let g = crate::glyphs::current();

    // Top border
    let mut header = StyledLine::new();
    ctx.add_margin(&mut header);
    if lang.is_empty() {
        header.push(StyledSpan {
            text: format!(
                "{}{}{}",
                g.tl,
                g.h.repeat(border_width.saturating_sub(2)),
                g.tr
            ),
            style: SpanStyle {
                fg: Some(parse_color(&ctx.theme.colors.table_border)),

                ..Default::default()
            },
        });
    } else {
        let label = format!(" {} ", lang);
        // ╭─ (2) + label + <remaining ─> + ╮ (1) == border_width
        let remaining = border_width.saturating_sub(label.width() + 3);
        header.push(StyledSpan {
            text: format!("{}{}", g.tl, g.h),
            style: SpanStyle {
                fg: Some(parse_color(&ctx.theme.colors.table_border)),

                ..Default::default()
            },
        });
        header.push(StyledSpan {
            text: label,
            style: SpanStyle {
                fg: Some(parse_color(&ctx.theme.colors.heading3)),

                ..Default::default()
            },
        });
        header.push(StyledSpan {
            text: format!("{}{}", g.h.repeat(remaining), g.tr),
            style: SpanStyle {
                fg: Some(parse_color(&ctx.theme.colors.table_border)),

                ..Default::default()
            },
        });
    }
    lines.push(header);

    // Syntax-highlighted code lines, from the cache when this code was
    // highlighted before in this code theme.
    let highlighted = ctx
        .highlight
        .then(|| crate::highlight::highlight_code(lang, &ctx.theme.code_theme, literal));
    let border_style = SpanStyle {
        fg: Some(parse_color(&ctx.theme.colors.table_border)),
        ..Default::default()
    };
    let plain_style = SpanStyle {
        fg: Some(parse_color(&ctx.theme.colors.code_fg)),
        ..Default::default()
    };

    for (i, code_line) in LinesWithEndings::from(literal).enumerate() {
        // Build the spans for this source line. Without highlighting (or
        // where syntect failed on the line) it is one span in the code
        // colour; wrapping counts columns across spans, so the text breaks
        // in the same places either way.
        let tokens = highlighted
            .as_ref()
            .and_then(|h| h.lines.get(i))
            .and_then(Option::as_ref);
        let content: Vec<StyledSpan> = match tokens {
            Some(tokens) => tokens
                .iter()
                .map(|(color, range)| StyledSpan {
                    text: code_line[range.start as usize..range.end as usize].to_string(),
                    style: SpanStyle {
                        fg: Some(
                            crate::highlight::token_color(*color)
                                .unwrap_or_else(|| parse_color(&ctx.theme.colors.fg)),
                        ),
                        ..Default::default()
                    },
                })
                .collect(),
            None => {
                let text = code_line.trim_end_matches('\n');
                if text.is_empty() {
                    Vec::new()
                } else {
                    vec![StyledSpan {
                        text: text.to_string(),
                        style: plain_style.clone(),
                    }]
                }
            }
        };

        // Wrap long lines to the box interior and draw a closed right border,
        // padding each visual line so the border stays aligned.
        for visual in wrap_code_spans(content, content_w) {
            let mut line = StyledLine::new();
            ctx.add_margin(&mut line);
            line.push(StyledSpan {
                text: format!("{} ", g.v),
                style: border_style.clone(),
            });
            let mut w = 0;
            for s in &visual {
                w += s.text.width();
                line.push(s.clone());
            }
            let pad = content_w.saturating_sub(w);
            line.push(StyledSpan {
                text: format!("{} {}", " ".repeat(pad), g.v),
                style: border_style.clone(),
            });
            lines.push(line);
        }
    }

    // Bottom border
    let mut footer = StyledLine::new();
    ctx.add_margin(&mut footer);
    footer.push(StyledSpan {
        text: format!(
            "{}{}{}",
            g.bl,
            g.h.repeat(border_width.saturating_sub(2)),
            g.br
        ),
        style: SpanStyle {
            fg: Some(parse_color(&ctx.theme.colors.table_border)),
            ..Default::default()
        },
    });
    lines.push(footer);

    // Only the top-level walk writes into the shared `lines`, so only it knows
    // absolute row numbers — a block nested in a list item or blockquote is
    // laid out into a sub-buffer and simply is not offered as a copy hint.
    if ctx.record_headings {
        ctx.code_blocks.borrow_mut().push(CodeBlockSpec {
            line_index: start_line,
            rows: lines.len() - start_line,
            // Same reasoning as heading text: the language label is shown in
            // the copy status line, which does not pass through the layout
            // sanitizer. `source` needs no cleaning — it only ever goes to the
            // clipboard, base64-encoded for OSC 52 or piped to a helper's stdin.
            lang: crate::sanitize::sanitize_text(lang).into_owned(),
            source: literal.trim_end_matches('\n').to_string(),
        });
    }

    add_spacing(ctx, lines);
}

/// Deepest blockquote/list nesting that gets its own bar or indent. Layout
/// recurses once per level, and a 20 KB file of `>` is 20000 levels — enough
/// to overflow the stack. Content nested deeper is still shown, flattened at
/// this depth.
const MAX_BLOCK_DEPTH: usize = 32;

/// Lay out a container's blocks without nesting any further: walks the
/// subtree with an explicit stack, descends through blockquotes and lists
/// (dropping their bars and markers) and lays out every other block as is.
fn layout_flattened<'a>(node: &'a AstNode<'a>, ctx: &LayoutContext, lines: &mut Vec<StyledLine>) {
    let mut stack: Vec<&'a AstNode<'a>> = node.reverse_children().collect();
    while let Some(child) = stack.pop() {
        let is_container = matches!(
            child.data.borrow().value,
            NodeValue::BlockQuote
                | NodeValue::List(_)
                | NodeValue::Item(_)
                | NodeValue::TaskItem(_)
                | NodeValue::FootnoteDefinition(_)
                | NodeValue::DescriptionList
                | NodeValue::DescriptionItem(_)
                | NodeValue::DescriptionTerm
                | NodeValue::DescriptionDetails
        );
        if is_container {
            stack.extend(child.reverse_children());
        } else {
            layout_node(child, ctx, lines);
        }
    }
}

fn layout_blockquote<'a>(
    node: &'a AstNode<'a>,
    ctx: &LayoutContext,
    lines: &mut Vec<StyledLine>,
    depth: usize,
) {
    if ctx.block_depth >= MAX_BLOCK_DEPTH {
        layout_flattened(node, ctx, lines);
        return;
    }
    // GitHub alert / Obsidian callout: `[!TYPE]` opening the first paragraph.
    let admonition = detect_admonition(node);

    // Choose bar color based on depth or admonition type
    let bar_color = if let Some(ref adm) = admonition {
        match adm.kind {
            AdmonitionKind::Note => &ctx.theme.colors.admonition_note,
            AdmonitionKind::Tip => &ctx.theme.colors.admonition_tip,
            AdmonitionKind::Important => &ctx.theme.colors.admonition_important,
            AdmonitionKind::Warning => &ctx.theme.colors.admonition_warning,
            AdmonitionKind::Caution => &ctx.theme.colors.admonition_caution,
            AdmonitionKind::Other => &ctx.theme.colors.blockquote_bar,
        }
    } else {
        // Different colors for nested blockquote depths
        match depth % 4 {
            0 => &ctx.theme.colors.blockquote_bar,
            1 => &ctx.theme.colors.heading2,
            2 => &ctx.theme.colors.heading3,
            _ => &ctx.theme.colors.heading4,
        }
    };

    // Render children into temporary buffer
    let inner_ctx = LayoutContext {
        theme: ctx.theme,
        width: ctx.width.saturating_sub(4),
        indent: 0,
        list_depth: ctx.list_depth,
        block_depth: ctx.block_depth + 1,
        spacing: ctx.spacing,
        margin: 0, // margin handled by parent
        syntax_set: ctx.syntax_set,
        highlight: ctx.highlight,
        theme_set: ctx.theme_set,
        base_dir: ctx.base_dir,
        images: ctx.images,
        headings: ctx.headings,
        image_specs: ctx.image_specs,
        code_blocks: ctx.code_blocks,
        footnotes: ctx.footnotes,
        graphics_font: ctx.graphics_font,
        record_headings: false,
        in_note: ctx.in_note,
        source: ctx.source,
        wide_tables: None,
    };
    let mut inner_lines = Vec::new();
    // Header: the icon and the custom title, or the type when there is none.
    if let Some(ref adm) = admonition {
        let icons = crate::glyphs::current().admonition;
        let icon = icons[adm.kind as usize];
        let header_style = SpanStyle {
            fg: Some(parse_color(bar_color)),
            bold: true,
            ..Default::default()
        };
        let mut spans = vec![StyledSpan {
            text: icon.to_string(),
            style: header_style.clone(),
        }];
        if adm.title_head.is_empty() && adm.title_nodes.is_empty() {
            spans.push(StyledSpan {
                text: adm.name.clone(),
                style: header_style.clone(),
            });
        } else {
            spans.push(StyledSpan {
                text: adm.title_head.clone(),
                style: header_style.clone(),
            });
            collect_inline_seq(
                adm.title_nodes.iter().copied(),
                &inner_ctx,
                &mut spans,
                &header_style,
                0,
            );
        }
        inner_lines.extend(wrap_spans(spans, inner_ctx.width, 0, 0));
    }
    let mut skip_first = admonition.is_some();
    for child in node.children() {
        let child_data = child.data.borrow();
        // Handle nested blockquotes with increased depth
        if let NodeValue::BlockQuote = &child_data.value {
            drop(child_data);
            layout_blockquote(child, &inner_ctx, &mut inner_lines, depth + 1);
        } else {
            drop(child_data);
            if skip_first {
                // For admonitions, we render first paragraph without the [!TYPE] prefix
                skip_first = false;
                if let (NodeValue::Paragraph, Some(adm)) =
                    (&child.data.borrow().value, admonition.as_ref())
                {
                    // The paragraph minus its first line (marker and title).
                    let mut spans = Vec::new();
                    collect_inline_seq(
                        child.children().skip(adm.body_skip),
                        &inner_ctx,
                        &mut spans,
                        &SpanStyle::default(),
                        0,
                    );
                    if !spans.is_empty() {
                        let wrapped = wrap_spans(spans, inner_ctx.width, 0, 0);
                        inner_lines.extend(wrapped);
                        add_spacing(&inner_ctx, &mut inner_lines);
                    }
                    continue;
                }
            }
            layout_node(child, &inner_ctx, &mut inner_lines);
        }
    }

    // Prepend blockquote bar to each line
    trim_trailing_blank(&mut inner_lines);
    for inner_line in inner_lines {
        let mut line = StyledLine::new();
        ctx.add_margin(&mut line);
        line.push(StyledSpan {
            text: crate::glyphs::current().quote_bar.to_string(),
            style: SpanStyle {
                fg: Some(parse_color(bar_color)),
                ..Default::default()
            },
        });
        for mut span in inner_line.spans {
            if span.style.fg.is_none() {
                span.style.fg = Some(parse_color(&ctx.theme.colors.blockquote_text));
                span.style.italic = true;
            }
            line.push(span);
        }
        lines.push(line);
    }

    // Spacing after the quote so consecutive blockquotes/admonitions and a
    // following block don't run together. Only at the top level — nested calls
    // build into a buffer the parent trims.
    if depth == 0 {
        add_spacing(ctx, lines);
    }
}

/// The colour and icon family of an admonition; the discriminant indexes
/// `Glyphs::admonition`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum AdmonitionKind {
    Note = 0,
    Tip = 1,
    Important = 2,
    Warning = 3,
    Caution = 4,
    Other = 5,
}

impl AdmonitionKind {
    /// GitHub's five alert types plus Obsidian's callout types and aliases.
    fn of(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "note" | "info" | "todo" | "abstract" | "summary" | "tldr" => Self::Note,
            "tip" | "hint" | "success" | "check" | "done" => Self::Tip,
            "important" => Self::Important,
            "warning" | "attention" | "question" | "help" | "faq" => Self::Warning,
            "caution" | "danger" | "error" | "failure" | "fail" | "missing" | "bug" => {
                Self::Caution
            }
            _ => Self::Other,
        }
    }
}

/// A blockquote opening with `[!TYPE]`: a GitHub alert (`> [!NOTE]`) or an
/// Obsidian callout (`> [!info]- Custom title`, the fold marker ignored).
struct Admonition<'a> {
    kind: AdmonitionKind,
    /// The type as written, upper-cased: the header when there is no title.
    name: String,
    /// The custom title's start: the marker's text node after the marker.
    title_head: String,
    /// The inlines after that on the marker's line (the rest of the title).
    title_nodes: Vec<&'a AstNode<'a>>,
    /// How many of the paragraph's inlines the header line used, its line
    /// break included: the body starts after them.
    body_skip: usize,
}

/// Detect `> [!TYPE]` / `> [!TYPE]+ Title` at the start of a blockquote.
fn detect_admonition<'a>(node: &'a AstNode<'a>) -> Option<Admonition<'a>> {
    let para = node.children().next()?;
    if !matches!(para.data.borrow().value, NodeValue::Paragraph) {
        return None;
    }
    let first = para.children().next()?;
    let text = match &first.data.borrow().value {
        NodeValue::Text(t) => t.clone(),
        _ => return None,
    };
    let rest = text.trim_start().strip_prefix("[!")?;
    let end = rest.find(']')?;
    let name = &rest[..end];
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    let after = rest[end + 1..]
        .strip_prefix(['+', '-'])
        .unwrap_or(&rest[end + 1..]);

    // The title is everything up to the paragraph's first line break.
    let mut title_nodes = Vec::new();
    let mut body_skip = 1;
    let title_head = after.trim_start().to_string();
    let mut siblings = para.children().skip(1);
    let mut ended = false;
    for sib in siblings.by_ref() {
        body_skip += 1;
        if matches!(
            sib.data.borrow().value,
            NodeValue::SoftBreak | NodeValue::LineBreak
        ) {
            ended = true;
            break;
        }
        title_nodes.push(sib);
    }
    if !ended {
        body_skip = usize::MAX;
    }
    Some(Admonition {
        kind: AdmonitionKind::of(name),
        name: name.to_uppercase(),
        title_head,
        title_nodes,
        body_skip,
    })
}

fn layout_list<'a>(
    node: &'a AstNode<'a>,
    list_type: ListType,
    start: usize,
    ctx: &LayoutContext,
    lines: &mut Vec<StyledLine>,
) {
    if ctx.block_depth >= MAX_BLOCK_DEPTH {
        layout_flattened(node, ctx, lines);
        add_spacing(ctx, lines);
        return;
    }
    let inner_ctx = LayoutContext {
        theme: ctx.theme,
        width: ctx.width.saturating_sub(4),
        indent: ctx.indent + 4,
        list_depth: ctx.list_depth + 1,
        block_depth: ctx.block_depth + 1,
        spacing: ctx.spacing,
        margin: 0,
        syntax_set: ctx.syntax_set,
        highlight: ctx.highlight,
        theme_set: ctx.theme_set,
        base_dir: ctx.base_dir,
        images: ctx.images,
        headings: ctx.headings,
        image_specs: ctx.image_specs,
        code_blocks: ctx.code_blocks,
        footnotes: ctx.footnotes,
        graphics_font: ctx.graphics_font,
        record_headings: false,
        in_note: ctx.in_note,
        source: ctx.source,
        wide_tables: None,
    };

    for (i, item) in node.children().enumerate() {
        let marker = match list_type {
            ListType::Bullet => crate::glyphs::current().bullet.to_string(),
            ListType::Ordered => format!("  {}. ", start + i),
        };

        let marker_color = match list_type {
            ListType::Bullet => &ctx.theme.colors.list_bullet,
            ListType::Ordered => &ctx.theme.colors.list_number,
        };

        let item_data = item.data.borrow();
        let is_checked = if let NodeValue::TaskItem(Some(c)) = &item_data.value {
            Some(*c)
        } else if let NodeValue::TaskItem(None) = &item_data.value {
            Some(' ')
        } else {
            None
        };
        drop(item_data);

        let mut item_lines: Vec<StyledLine> = Vec::new();
        for child in item.children() {
            let child_data = child.data.borrow();
            match &child_data.value {
                NodeValue::Paragraph => {
                    drop(child_data);
                    let spans = collect_inline_spans(child, &inner_ctx);
                    let wrapped = wrap_spans(spans, inner_ctx.width, 0, 0);
                    item_lines.extend(wrapped);
                }
                NodeValue::List(list) => {
                    let lt = list.list_type;
                    let s = list.start;
                    drop(child_data);
                    layout_list(child, lt, s, &inner_ctx, &mut item_lines);
                }
                _ => {
                    drop(child_data);
                    layout_node(child, &inner_ctx, &mut item_lines);
                }
            }
        }

        trim_trailing_blank(&mut item_lines);
        for (j, item_line) in item_lines.into_iter().enumerate() {
            let mut line = StyledLine::new();
            ctx.add_margin(&mut line);
            if j == 0 {
                if let Some(checked) = is_checked {
                    let g = crate::glyphs::current();
                    let (icon, color) = if checked != ' ' {
                        (g.task_done, &ctx.theme.colors.task_done)
                    } else {
                        (g.task_pending, &ctx.theme.colors.task_pending)
                    };
                    line.push(StyledSpan {
                        text: icon.to_string(),
                        style: SpanStyle {
                            fg: Some(parse_color(color)),
                            ..Default::default()
                        },
                    });
                } else {
                    line.push(StyledSpan {
                        text: marker.clone(),
                        style: SpanStyle {
                            fg: Some(parse_color(marker_color)),
                            ..Default::default()
                        },
                    });
                }
            } else {
                line.push(StyledSpan {
                    text: "    ".to_string(),
                    style: SpanStyle::default(),
                });
            }
            for span in item_line.spans {
                line.push(span);
            }
            lines.push(line);
        }
    }
    add_spacing(ctx, lines);
}

/// A definition list (`Term` / `: definition`): each term bold on its own
/// line, each definition indented under it, its first line marked with the
/// list pointer (`▸`, `>` in ASCII mode). Nests like a list: past
/// `MAX_BLOCK_DEPTH` it is flattened.
fn layout_description_list<'a>(
    node: &'a AstNode<'a>,
    ctx: &LayoutContext,
    lines: &mut Vec<StyledLine>,
) {
    if ctx.block_depth >= MAX_BLOCK_DEPTH {
        layout_flattened(node, ctx, lines);
        add_spacing(ctx, lines);
        return;
    }
    const INDENT: usize = 4;
    let inner_ctx = LayoutContext {
        theme: ctx.theme,
        width: ctx.width.saturating_sub(INDENT),
        indent: 0,
        list_depth: ctx.list_depth,
        block_depth: ctx.block_depth + 1,
        spacing: ctx.spacing,
        margin: 0,
        syntax_set: ctx.syntax_set,
        highlight: ctx.highlight,
        theme_set: ctx.theme_set,
        base_dir: ctx.base_dir,
        images: ctx.images,
        headings: ctx.headings,
        image_specs: ctx.image_specs,
        code_blocks: ctx.code_blocks,
        footnotes: ctx.footnotes,
        graphics_font: ctx.graphics_font,
        record_headings: false,
        in_note: ctx.in_note,
        source: ctx.source,
        wide_tables: None,
    };
    let term_style = SpanStyle {
        bold: true,
        fg: Some(parse_color(&ctx.theme.colors.bold)),
        ..Default::default()
    };
    let marker_style = SpanStyle {
        fg: Some(parse_color(&ctx.theme.colors.list_bullet)),
        ..Default::default()
    };
    let marker = format!("  {} ", crate::glyphs::current().pointer);
    let items: Vec<_> = node.children().collect();
    for (i, item) in items.iter().enumerate() {
        for part in item.children() {
            let is_term = match part.data.borrow().value {
                NodeValue::DescriptionTerm => true,
                NodeValue::DescriptionDetails => false,
                _ => continue,
            };
            if is_term {
                // The term's paragraph(s), bold, at the list's own indent.
                for para in part.children() {
                    let mut spans = Vec::new();
                    collect_inlines(para, ctx, &mut spans, &term_style, 0);
                    lines.extend(wrap_spans(spans, ctx.width, 0, ctx.margin));
                }
                continue;
            }
            let mut detail_lines = Vec::new();
            for child in part.children() {
                layout_node(child, &inner_ctx, &mut detail_lines);
            }
            trim_trailing_blank(&mut detail_lines);
            for (j, detail) in detail_lines.into_iter().enumerate() {
                if j > 0 && detail.spans.iter().all(|s| s.text.trim().is_empty()) {
                    lines.push(StyledLine::empty());
                    continue;
                }
                let mut line = StyledLine::new();
                ctx.add_margin(&mut line);
                line.push(if j == 0 {
                    StyledSpan {
                        text: marker.clone(),
                        style: marker_style.clone(),
                    }
                } else {
                    StyledSpan {
                        text: " ".repeat(INDENT),
                        style: SpanStyle::default(),
                    }
                });
                line.spans.extend(detail.spans);
                lines.push(line);
            }
        }
        if i + 1 < items.len() {
            add_spacing(ctx, lines);
        }
    }
    add_spacing(ctx, lines);
}

fn layout_hr(ctx: &LayoutContext, lines: &mut Vec<StyledLine>) {
    let width = ctx.width.min(60);
    let left_pad = (ctx.width.saturating_sub(width)) / 2;
    let mut line = StyledLine::new();
    ctx.add_margin(&mut line);
    if left_pad > 0 {
        line.push(StyledSpan {
            text: " ".repeat(left_pad),
            style: SpanStyle::default(),
        });
    }
    let half = width / 2;
    line.push(StyledSpan {
        text: {
            let g = crate::glyphs::current();
            let side = g.dashed.repeat(half.saturating_sub(3));
            format!("{side}{}{side}", g.hr_mid)
        },
        style: SpanStyle {
            fg: Some(parse_color(&ctx.theme.colors.hr)),
            ..Default::default()
        },
    });
    lines.push(StyledLine::empty());
    lines.push(line);
    lines.push(StyledLine::empty());
}

fn collect_inline_spans<'a>(node: &'a AstNode<'a>, ctx: &LayoutContext) -> Vec<StyledSpan> {
    let mut spans = Vec::new();
    collect_inlines(node, ctx, &mut spans, &SpanStyle::default(), 0);
    spans
}

/// Deepest inline nesting (emphasis in emphasis in ...) styled one level at
/// a time; past it the text is collected flat, so a line of 20000 `*` cannot
/// recurse the layout off the end of the stack.
const MAX_INLINE_DEPTH: usize = 64;

fn collect_inlines<'a>(
    node: &'a AstNode<'a>,
    ctx: &LayoutContext,
    spans: &mut Vec<StyledSpan>,
    outer_style: &SpanStyle,
    depth: usize,
) {
    if depth >= MAX_INLINE_DEPTH {
        for inner in node.descendants().skip(1) {
            let text = match &inner.data.borrow().value {
                NodeValue::Text(t) => t.clone(),
                NodeValue::Code(c) => c.literal.clone(),
                NodeValue::SoftBreak => " ".to_string(),
                NodeValue::LineBreak => "\n".to_string(),
                _ => continue,
            };
            spans.push(StyledSpan {
                text,
                style: outer_style.clone(),
            });
        }
        return;
    }
    collect_inline_seq(node.children(), ctx, spans, outer_style, depth);
}

/// `collect_inlines` over a run of sibling inlines (all of a node's children,
/// or the part of a paragraph after an admonition's title line).
fn collect_inline_seq<'a>(
    children: impl Iterator<Item = &'a AstNode<'a>>,
    ctx: &LayoutContext,
    spans: &mut Vec<StyledSpan>,
    outer_style: &SpanStyle,
    depth: usize,
) {
    // Inline HTML arrives one tag per node (`<kbd>`, text, `</kbd>`), so the
    // tags open among these siblings style the siblings that follow them.
    let mut html_styles = html::HtmlStyles::default();
    for child in children {
        let parent_style = &html_styles.style(outer_style).clone();
        let data = child.data.borrow();
        // Inside an unclosed inline <script>/<style>: show nothing.
        if html_styles.hidden() && !matches!(data.value, NodeValue::HtmlInline(_)) {
            continue;
        }
        match &data.value {
            NodeValue::Text(text) => {
                // Auto-detect bare URLs and make them hyperlinks
                split_text_with_urls(text, parent_style, ctx, spans);
            }
            NodeValue::SoftBreak => {
                spans.push(StyledSpan {
                    text: " ".to_string(),
                    style: parent_style.clone(),
                });
            }
            NodeValue::LineBreak => {
                spans.push(StyledSpan {
                    text: "\n".to_string(),
                    style: parent_style.clone(),
                });
            }
            NodeValue::Code(c) => {
                // No literal padding spaces: they produced doubled spaces before
                // the code and a stray space before following punctuation. The
                // background color alone marks the inline code.
                spans.push(StyledSpan {
                    text: c.literal.clone(),
                    style: SpanStyle {
                        fg: Some(parse_color(&ctx.theme.colors.code_fg)),
                        bg: Some(parse_color(&ctx.theme.colors.code_bg)),
                        ..parent_style.clone()
                    },
                });
            }
            NodeValue::Emph => {
                let style = SpanStyle {
                    italic: true,
                    ..parent_style.clone()
                };
                drop(data);
                collect_inlines(child, ctx, spans, &style, depth + 1);
                continue;
            }
            NodeValue::Strong => {
                let style = SpanStyle {
                    bold: true,
                    fg: Some(parse_color(&ctx.theme.colors.bold)),
                    ..parent_style.clone()
                };
                drop(data);
                collect_inlines(child, ctx, spans, &style, depth + 1);
                continue;
            }
            NodeValue::Strikethrough => {
                let style = SpanStyle {
                    strikethrough: true,
                    fg: Some(parse_color(&ctx.theme.colors.strikethrough)),
                    ..parent_style.clone()
                };
                drop(data);
                collect_inlines(child, ctx, spans, &style, depth + 1);
                continue;
            }
            NodeValue::Link(link) => {
                let url = Arc::from(link.url.as_str());
                let style = SpanStyle {
                    fg: Some(parse_color(&ctx.theme.colors.link)),
                    underline: true,
                    link_url: Some(url),
                    ..parent_style.clone()
                };
                drop(data);
                collect_inlines(child, ctx, spans, &style, depth + 1);
                continue;
            }
            NodeValue::WikiLink(wl) => {
                let target = wl.url.trim();
                let style = SpanStyle {
                    fg: Some(parse_color(&ctx.theme.colors.link)),
                    underline: true,
                    link_url: (!target.is_empty())
                        .then(|| crate::wikilink::resolve_target(target).into()),
                    ..parent_style.clone()
                };
                drop(data);
                collect_inlines(child, ctx, spans, &style, depth + 1);
                continue;
            }
            NodeValue::Image(img) => {
                let alt = collect_child_text(child);
                let alt_display = if alt.is_empty() { img.url.clone() } else { alt };
                spans.push(StyledSpan {
                    text: format!("{} {alt_display}", crate::glyphs::current().image),
                    style: SpanStyle {
                        fg: Some(parse_color(&ctx.theme.colors.link)),

                        ..Default::default()
                    },
                });
            }
            NodeValue::FootnoteReference(ref fr) => {
                spans.push(StyledSpan {
                    text: format!("[^{}]", fr.name),
                    style: SpanStyle {
                        fg: Some(parse_color(&ctx.theme.colors.link)),
                        footnote: Some(fr.name.as_str().into()),
                        ..Default::default()
                    },
                });
            }
            NodeValue::Math(ref math) => {
                // LaTeX approximated in Unicode (see `math`), in code colour.
                // Display math met here shares a line with text: one line.
                spans.push(StyledSpan {
                    text: math::render_inline(&math.literal, crate::glyphs::current().ascii),
                    style: SpanStyle {
                        fg: Some(parse_color(&ctx.theme.colors.code_fg)),
                        italic: true,
                        ..parent_style.clone()
                    },
                });
            }
            NodeValue::ShortCode(ref sc) => {
                // comrak resolves known emoji shortcodes to their glyph.
                spans.push(StyledSpan {
                    text: sc.emoji.clone(),
                    style: parent_style.clone(),
                });
            }
            NodeValue::HtmlInline(ref html) => {
                // Honor common inline tags (<kbd>, <b>, <a href>, <br>, ...);
                // never emit raw markup.
                html::inline_fragment(html, ctx, &mut html_styles, outer_style, spans);
            }
            _ => {
                drop(data);
                collect_inlines(child, ctx, spans, parent_style, depth + 1);
                continue;
            }
        }
        drop(data);
    }
}

/// Split text into plain text and URL spans. Bare URLs become clickable hyperlinks.
fn split_text_with_urls(
    text: &str,
    parent_style: &SpanStyle,
    ctx: &LayoutContext,
    spans: &mut Vec<StyledSpan>,
) {
    let mut remaining = text;
    while !remaining.is_empty() {
        // Find the next URL
        let url_start = remaining
            .find("https://")
            .or_else(|| remaining.find("http://"));

        match url_start {
            Some(start) => {
                // Push text before the URL
                if start > 0 {
                    spans.push(StyledSpan {
                        text: remaining[..start].to_string(),
                        style: parent_style.clone(),
                    });
                }
                // Find URL end
                let url_part = &remaining[start..];
                let end = url_part
                    .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\''))
                    .unwrap_or(url_part.len());
                let url = url_part[..end].trim_end_matches(['.', ',', ';']);

                spans.push(StyledSpan {
                    text: url.to_string(),
                    style: SpanStyle {
                        fg: Some(parse_color(&ctx.theme.colors.link)),
                        underline: true,
                        link_url: Some(url.into()),
                        ..parent_style.clone()
                    },
                });

                // Advance only past the link text: punctuation trimmed off the
                // URL is not part of the link, but it is part of the sentence
                // and must remain in the rendered output as plain text.
                remaining = &remaining[start + url.len()..];
            }
            None => {
                // No more URLs, push remaining text
                spans.push(StyledSpan {
                    text: remaining.to_string(),
                    style: parent_style.clone(),
                });
                break;
            }
        }
    }
}

fn collect_child_text<'a>(node: &'a AstNode<'a>) -> String {
    // Iterative pre-order walk: inline nesting can be thousands deep.
    let mut text = String::new();
    for inner in node.descendants().skip(1) {
        if let NodeValue::Text(ref t) = inner.data.borrow().value {
            text.push_str(t);
        }
    }
    text
}

/// Hard-wrap styled code spans to a display width, preserving every character
/// exactly (including leading indentation). Returns one span list per visual
/// line; always at least one (possibly empty) line.
///
/// Walks grapheme clusters, not chars: renderers (`str::width`, ratatui)
/// measure clusters, and per-char sums disagree for emoji with VS16 or ZWJ
/// sequences. Never splits inside a cluster.
fn wrap_code_spans(spans: Vec<StyledSpan>, width: usize) -> Vec<Vec<StyledSpan>> {
    let width = width.max(1);
    let mut lines: Vec<Vec<StyledSpan>> = Vec::new();
    let mut cur: Vec<StyledSpan> = Vec::new();
    let mut col = 0usize;
    for span in spans {
        let mut piece = String::new();
        for grapheme in span.text.graphemes(true) {
            let gw = grapheme.width();
            if col + gw > width && (col > 0 || !piece.is_empty()) {
                if !piece.is_empty() {
                    cur.push(StyledSpan {
                        text: std::mem::take(&mut piece),
                        style: span.style.clone(),
                    });
                }
                lines.push(std::mem::take(&mut cur));
                col = 0;
            }
            piece.push_str(grapheme);
            col += gw;
        }
        if !piece.is_empty() {
            cur.push(StyledSpan {
                text: piece,
                style: span.style.clone(),
            });
        }
    }
    lines.push(cur);
    lines
}

/// Split a string into pieces whose display width is at most `width`, breaking
/// only between grapheme clusters (splitting inside one would change both the
/// rendered glyphs and the measured width). Used to hard-break tokens too long
/// to wrap on a space.
fn split_by_width(s: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut w = 0;
    for grapheme in s.graphemes(true) {
        let gw = grapheme.width();
        if w + gw > width && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            w = 0;
        }
        cur.push_str(grapheme);
        w += gw;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Append `text` in `style` to `line`: onto its last span when that has the
/// same style, so a run of words is one string from the start rather than a
/// span per word merged afterwards.
fn push_styled(line: &mut StyledLine, text: &str, style: &SpanStyle) {
    if let Some(last) = line.spans.last_mut() {
        if last.style == *style {
            last.text.push_str(text);
            return;
        }
    }
    line.spans.push(StyledSpan {
        text: text.to_string(),
        style: style.clone(),
    });
}

fn wrap_spans(
    spans: Vec<StyledSpan>,
    max_width: usize,
    indent: usize,
    margin: usize,
) -> Vec<StyledLine> {
    let effective_width = max_width.saturating_sub(indent);
    if effective_width == 0 || spans.is_empty() {
        // No room to wrap: a hard break degrades to a space rather than being
        // stripped by the sanitizer (which would glue the words together).
        let spans = spans
            .into_iter()
            .map(|mut s| {
                if s.text.contains('\n') {
                    s.text = s.text.replace('\n', " ");
                }
                s
            })
            .collect();
        let mut line = StyledLine { spans };
        if margin > 0 {
            line.spans.insert(
                0,
                StyledSpan {
                    text: " ".repeat(margin),
                    style: SpanStyle::default(),
                },
            );
        }
        return vec![line];
    }

    let indent_str = " ".repeat(indent);
    let margin_str = " ".repeat(margin);
    let mut lines: Vec<StyledLine> = Vec::new();
    let mut current = StyledLine::new();
    let mut col = 0;

    if margin > 0 {
        current.push(StyledSpan {
            text: margin_str.clone(),
            style: SpanStyle::default(),
        });
    }
    if indent > 0 {
        current.push(StyledSpan {
            text: indent_str.clone(),
            style: SpanStyle::default(),
        });
    }

    // Start a fresh line carrying the margin + indent prefix.
    let new_prefixed_line = || -> StyledLine {
        let mut l = StyledLine::new();
        if margin > 0 {
            l.push(StyledSpan {
                text: margin_str.clone(),
                style: SpanStyle::default(),
            });
        }
        if indent > 0 {
            l.push(StyledSpan {
                text: indent_str.clone(),
                style: SpanStyle::default(),
            });
        }
        l
    };

    // Set by a hard break, cleared by the next word: a break with nothing
    // after it must not leave a trailing blank line.
    let mut after_break = false;
    for span in spans {
        // A `\n` inside a span is a hard line break (`LineBreak` or `<br>`):
        // it ends the visual line no matter how much room is left.
        for (seg_idx, segment) in span.text.split('\n').enumerate() {
            if seg_idx > 0 {
                lines.push(std::mem::replace(&mut current, new_prefixed_line()));
                col = 0;
                after_break = true;
            }
            let words: Vec<&str> = segment.split(' ').collect();
            for (i, word) in words.iter().enumerate() {
                let w = word.width();
                if w == 0 && i > 0 {
                    // Empty word means a literal space here (trailing space of this
                    // span, or a run of consecutive spaces). Emit it so spacing is
                    // preserved across span boundaries — e.g. "word **bold**" must
                    // not collapse to "wordbold".
                    if col > 0 && col < effective_width {
                        push_styled(&mut current, " ", &span.style);
                        col += 1;
                    }
                    continue;
                }

                // A single token wider than the line can't be wrapped on a space —
                // hard-break it into width-sized chunks so it never overflows.
                if w > effective_width {
                    if col > 0 {
                        lines.push(std::mem::replace(&mut current, new_prefixed_line()));
                        col = 0;
                    }
                    for chunk in split_by_width(word, effective_width) {
                        if col > 0 {
                            lines.push(std::mem::replace(&mut current, new_prefixed_line()));
                            col = 0;
                        }
                        push_styled(&mut current, &chunk, &span.style);
                        col += chunk.width();
                    }
                    after_break = false;
                    continue;
                }

                let need_space = col > 0 && i > 0;
                let total = col + w + if need_space { 1 } else { 0 };

                if total > effective_width && col > 0 {
                    lines.push(std::mem::replace(&mut current, new_prefixed_line()));
                    col = 0;
                }

                if col > 0 && need_space {
                    push_styled(&mut current, " ", &span.style);
                    col += 1;
                }

                push_styled(&mut current, word, &span.style);
                col += w;
                if w > 0 {
                    after_break = false;
                }
            }
        }
    }

    if !current.spans.is_empty() && !(after_break && col == 0) {
        lines.push(current);
    }

    if lines.is_empty() {
        lines.push(StyledLine::empty());
    }

    for line in &mut lines {
        coalesce_line(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, bold: bool) -> StyledSpan {
        StyledSpan {
            text: text.to_string(),
            style: SpanStyle {
                bold,
                ..Default::default()
            },
        }
    }

    fn line_text(line: &StyledLine) -> String {
        line.spans.iter().map(|s| s.text.as_str()).collect()
    }

    // The `<img>` scanner is deliberately tolerant (any attribute order,
    // single/double/no quotes, self-closing or not); each tolerance is
    // asserted here, since real READMEs use all of them.
    #[test]
    fn extracts_html_images_in_every_quoting_style() {
        // Double quotes, alt before src, extra attributes, self-closing.
        assert_eq!(
            extract_html_images(r#"<img alt="Logo" width="200" src="a.png" />"#),
            vec![("a.png".to_string(), "Logo".to_string())]
        );
        // Single quotes and no quotes at all.
        assert_eq!(
            extract_html_images("<img src='b.png' alt='Chart'>"),
            vec![("b.png".to_string(), "Chart".to_string())]
        );
        assert_eq!(
            extract_html_images("<img src=c.png alt=Plain>"),
            vec![("c.png".to_string(), "Plain".to_string())]
        );
        // Uppercase tag/attribute names, and a missing alt.
        assert_eq!(
            extract_html_images(r#"<IMG SRC="d.png">"#),
            vec![("d.png".to_string(), String::new())]
        );
        // Several images in one fragment, e.g. a badge row.
        assert_eq!(
            extract_html_images(r#"<p><img src="1.png"><img src="2.png"></p>"#),
            vec![
                ("1.png".to_string(), String::new()),
                ("2.png".to_string(), String::new()),
            ]
        );
    }

    #[test]
    fn html_scanner_is_quote_aware() {
        // `src=` inside another attribute's quoted value must not be read as
        // the real attribute (the old scanner loaded `here` for this input).
        assert_eq!(
            extract_html_images(r#"<img alt="pass src=here to override" src="diagram.svg">"#),
            vec![(
                "diagram.svg".to_string(),
                "pass src=here to override".to_string()
            )]
        );
        // A `>` inside a quoted value does not end the tag.
        assert_eq!(
            extract_html_images(r#"<img alt="a > b" src="x.png">"#),
            vec![("x.png".to_string(), "a > b".to_string())]
        );
    }

    #[test]
    fn expand_tabs_uses_four_column_stops() {
        assert_eq!(expand_tabs("\tx"), "    x");
        assert_eq!(expand_tabs("ab\tx"), "ab  x");
        assert_eq!(expand_tabs("abc\tx"), "abc x");
        assert_eq!(expand_tabs("abcd\tx"), "abcd    x");
        // Column resets at each newline.
        assert_eq!(expand_tabs("a\n\tb"), "a\n    b");
    }

    #[test]
    fn split_by_width_measures_grapheme_clusters() {
        // 40 warning-sign emoji: 1 column per char but 2 per cluster — the
        // per-char accounting packed 76 columns into a 40-column budget.
        let s = "⚠️".repeat(40);
        let parts = split_by_width(&s, 40);
        for p in &parts {
            assert!(p.width() <= 40, "chunk {p:?} is {} cols", p.width());
        }
        assert_eq!(parts.concat(), s, "no character may be lost");

        // ZWJ family emoji: ~6 columns per-char but 2 per cluster; a split
        // inside the cluster would leave dangling ZWJ fragments.
        let fam = "👨‍👩‍👧‍👦".repeat(5);
        for p in split_by_width(&fam, 4) {
            assert!(p.width() <= 4);
            assert_eq!(
                p.chars().filter(|c| *c == '\u{200D}').count() % 3,
                0,
                "split inside a ZWJ cluster: {p:?}"
            );
        }
    }

    #[test]
    fn wrap_code_spans_measures_grapheme_clusters() {
        let spans = vec![span(&"⚠️".repeat(30), false)];
        for visual in wrap_code_spans(spans, 36) {
            let w: usize = visual.iter().map(|s| s.text.width()).sum();
            assert!(w <= 36, "visual line is {w} cols");
        }
    }

    #[test]
    fn html_image_scanner_rejects_lookalikes() {
        // `srcset`/`data-src` must not be mistaken for `src`: the first has a
        // different name, the second is not preceded by whitespace.
        assert_eq!(
            extract_html_images(r#"<img srcset="wide.png 2x" src="real.png">"#),
            vec![("real.png".to_string(), String::new())]
        );
        assert!(extract_html_images(r#"<img data-src="lazy.png">"#).is_empty());
        // A tag with no src yields nothing, and an unterminated tag does not
        // hang or panic.
        assert!(extract_html_images("<img>").is_empty());
        assert!(extract_html_images(r#"<img src="unterminated.png"#).is_empty());
        assert!(extract_html_images("<p>no images here</p>").is_empty());
    }

    #[test]
    fn keeps_space_before_styled_span() {
        // "roughly " (plain) + "17,800 km" (bold) must not collapse.
        let spans = vec![span("roughly ", false), span("17,800 km", true)];
        let lines = wrap_spans(spans, 80, 0, 0);
        assert_eq!(line_text(&lines[0]), "roughly 17,800 km");
    }

    #[test]
    fn keeps_space_after_styled_span() {
        // "17,800 km" (bold) + " logged" (plain leading space).
        let spans = vec![span("17,800 km", true), span(" logged", false)];
        let lines = wrap_spans(spans, 80, 0, 0);
        assert_eq!(line_text(&lines[0]), "17,800 km logged");
    }

    #[test]
    fn keeps_space_between_adjacent_styled_spans() {
        let spans = vec![span("touched ", false), span("44 bpm", true)];
        let lines = wrap_spans(spans, 80, 0, 0);
        assert_eq!(line_text(&lines[0]), "touched 44 bpm");
    }
}

/// Code-block discovery: what `c` (copy code block) is allowed to offer, and
/// what raw text it hands to the clipboard.
#[cfg(test)]
mod code_blocks {
    use super::*;
    use comrak::{parse_document, Arena};

    fn layout(src: &str) -> LayoutResult {
        let arena = Arena::new();
        let root = parse_document(&arena, src, &crate::parser::options());
        let theme = crate::theme::resolve_theme("dark");
        layout_document(
            root,
            &theme,
            60,
            Spacing::Normal,
            0,
            None,
            ImageMode::Off,
            None,
        )
    }

    #[test]
    fn fenced_blocks_are_recorded_with_their_language_and_raw_source() {
        let result =
            layout("# Title\n\n```bash\ncurl -fsSL x | sh\n```\n\ntext\n\n```\nplain\n```\n");
        assert_eq!(result.code_blocks.len(), 2);

        let bash = &result.code_blocks[0];
        assert_eq!(bash.lang, "bash");
        assert_eq!(bash.source, "curl -fsSL x | sh");
        // `line_index` points at the block's top border, which is where the
        // hint label gets painted.
        let border: String = result.lines[bash.line_index]
            .spans
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert!(border.starts_with('╭'), "not a top border: {border:?}");
        let bottom: String = result.lines[bash.line_index + bash.rows - 1]
            .spans
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert!(bottom.starts_with('╰'), "not a bottom border: {bottom:?}");

        let bare = &result.code_blocks[1];
        assert_eq!(bare.lang, "");
        assert_eq!(bare.source, "plain");
    }

    #[test]
    fn multi_line_source_keeps_its_indentation_and_drops_the_trailing_newline() {
        let result = layout("```rust\nfn main() {\n    println!();\n}\n```\n");
        assert_eq!(
            result.code_blocks[0].source,
            "fn main() {\n    println!();\n}"
        );
    }

    #[test]
    fn tabs_are_expanded_so_the_copy_matches_what_was_rendered() {
        let result = layout("```go\n\tx := 1\n```\n");
        assert!(!result.code_blocks[0].source.contains('\t'));
        assert!(result.code_blocks[0].source.ends_with("x := 1"));
    }

    #[test]
    fn a_block_nested_in_a_list_is_not_offered_because_its_rows_are_unknown() {
        // Nested walks render into a sub-buffer, so an absolute `line_index`
        // cannot be computed for them — better to skip than to label a row
        // that is not the block.
        let result = layout("- item\n\n  ```bash\n  echo hi\n  ```\n");
        assert!(result.code_blocks.is_empty());
    }

    /// The language label is printed in the status line when a block is
    /// copied — a path that never touches `sanitize_lines`, so the escape
    /// stripping has to happen where the spec is built.
    #[test]
    fn a_fence_info_string_cannot_smuggle_control_bytes_into_the_label() {
        let result = layout("```ba\u{1b}[31msh\ncode\n```\n");
        assert_eq!(result.code_blocks[0].lang, "ba[31msh");
        assert!(!result.code_blocks[0].lang.contains('\u{1b}'));
    }

    #[test]
    fn a_mermaid_fence_is_a_diagram_not_a_code_block() {
        let result = layout("```mermaid\ngraph TD;\nA-->B;\n```\n");
        assert!(result.code_blocks.is_empty());
    }
}

#[cfg(test)]
mod heading_sanitization {
    use super::*;
    use comrak::{parse_document, Arena};

    /// Heading text is shown in the TOC sidebar and in the "copied section"
    /// status line, neither of which is a `StyledLine` — so it cannot rely on
    /// `sanitize_lines` and is cleaned at the point it is recorded.
    #[test]
    fn heading_text_is_stripped_of_control_bytes() {
        let arena = Arena::new();
        let root = parse_document(&arena, "# He\u{1b}[2Jading\n", &crate::parser::options());
        let theme = crate::theme::resolve_theme("dark");
        let result = layout_document(
            root,
            &theme,
            60,
            Spacing::Normal,
            0,
            None,
            ImageMode::Off,
            None,
        );
        assert_eq!(result.headings[0].text, "He[2Jading");
        assert!(!result.headings[0].text.contains('\u{1b}'));
    }
}

/// Lay out a markdown source at `width` with the given image mode.
#[cfg(test)]
fn layout_src(src: &str, width: u16, images: ImageMode) -> LayoutResult {
    use comrak::{parse_document, Arena};
    let arena = Arena::new();
    let root = parse_document(&arena, src, &crate::parser::options());
    let theme = crate::theme::resolve_theme("dark");
    layout_document(root, &theme, width, Spacing::Normal, 0, None, images, None)
}

/// Run `f` with the context `layout_src` lays out in (dark theme, width 60,
/// images off), for unit tests of the per-block layout helpers.
#[cfg(test)]
fn with_test_ctx<R>(f: impl FnOnce(&LayoutContext) -> R) -> R {
    let theme = crate::theme::resolve_theme("dark");
    let headings = std::cell::RefCell::new(Vec::new());
    let image_specs = std::cell::RefCell::new(Vec::new());
    let code_blocks = std::cell::RefCell::new(Vec::new());
    let footnotes = std::cell::RefCell::new(Vec::new());
    let ctx = LayoutContext {
        theme: &theme,
        width: 60,
        indent: 0,
        list_depth: 0,
        block_depth: 0,
        spacing: Spacing::Normal,
        margin: 0,
        syntax_set: crate::highlight::syntax_set(),
        highlight: true,
        theme_set: crate::highlight::theme_set(),
        base_dir: None,
        images: ImageMode::Off,
        graphics_font: None,
        headings: &headings,
        image_specs: &image_specs,
        code_blocks: &code_blocks,
        footnotes: &footnotes,
        record_headings: true,
        in_note: false,
        source: None,
        wide_tables: None,
    };
    f(&ctx)
}

/// Display lines as plain strings, trailing whitespace trimmed.
#[cfg(test)]
fn line_strings(lines: &[StyledLine]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// Rendered text of a document (images off), one string per display line.
/// Shared by the behaviour tests below.
#[cfg(test)]
fn render_text_lines(src: &str, width: u16) -> Vec<String> {
    line_strings(&layout_src(src, width, ImageMode::Off).lines)
}

/// Hard line breaks (two trailing spaces, a trailing backslash, `<br>`) must
/// start a new visual line — they used to be emitted as a `\n` the wrapper
/// ignored and the sanitizer then stripped, gluing the words together.
#[cfg(test)]
mod hard_breaks {
    use super::render_text_lines;

    fn has_line(lines: &[String], want: &str) -> bool {
        lines.iter().any(|l| l.trim() == want)
    }

    fn assert_split(src: &str, first: &str, second: &str) {
        let lines = render_text_lines(src, 60);
        assert!(
            has_line(&lines, first) && has_line(&lines, second),
            "expected {first:?} and {second:?} on separate lines for {src:?}, got {lines:#?}"
        );
    }

    #[test]
    fn paragraph_trailing_spaces() {
        assert_split("hard  \nbreak\n", "hard", "break");
    }

    #[test]
    fn paragraph_trailing_backslash() {
        assert_split(
            "Roses are red\\\nViolets are blue\n",
            "Roses are red",
            "Violets are blue",
        );
    }

    #[test]
    fn soft_break_is_still_a_space() {
        let lines = render_text_lines("soft\nbreak\n", 60);
        assert!(has_line(&lines, "soft break"), "{lines:#?}");
    }

    #[test]
    fn list_item_both_syntaxes() {
        assert_split("- item  \n  two\n", "◦ item", "two");
        assert_split("- item\\\n  two\n", "◦ item", "two");
    }

    #[test]
    fn blockquote_both_syntaxes() {
        assert_split("> quote  \n> line\n", "│ quote", "│ line");
        assert_split("> quote\\\n> line\n", "│ quote", "│ line");
    }

    #[test]
    fn inline_br_tags_in_any_case() {
        for br in ["<br>", "<br/>", "<br />", "<BR>", "<Br />"] {
            assert_split(&format!("left{br}right\n"), "left", "right");
        }
    }

    #[test]
    fn heading_with_br() {
        let lines = render_text_lines("# top<br>bottom\n", 60);
        assert!(lines.iter().any(|l| l.ends_with("top")), "{lines:#?}");
        assert!(lines.iter().any(|l| l.trim() == "bottom"), "{lines:#?}");
    }

    #[test]
    fn table_cell_break_makes_a_multi_line_cell() {
        for br in ["<br>", "<br/>", "<BR />"] {
            let src = format!("| a | b |\n|---|---|\n| x{br}y | z |\n");
            let lines = render_text_lines(&src, 60);
            assert!(lines.iter().any(|l| l.contains("│ x │ z │")), "{lines:#?}");
            assert!(lines.iter().any(|l| l.contains("│ y │   │")), "{lines:#?}");
            assert!(!lines.iter().any(|l| l.contains("xy")), "{lines:#?}");
        }
    }

    #[test]
    fn a_trailing_br_leaves_no_blank_line() {
        let lines = render_text_lines("end<br>\n", 60);
        assert_eq!(lines[0], "end");
        assert!(lines[1..].iter().all(|l| l.is_empty()));
    }
}

/// Raw HTML (README headers, `<details>`, `<kbd>`) renders as ink's own blocks
/// and styles: text is kept, tags are never printed raw.
#[cfg(test)]
mod html_rendering {
    use super::{layout_src, line_strings, render_text_lines, ImageMode, StyledSpan};

    fn spans_of(src: &str) -> Vec<StyledSpan> {
        layout_src(src, 60, ImageMode::Off)
            .lines
            .into_iter()
            .flat_map(|l| l.spans)
            .collect()
    }

    fn no_raw_tags(lines: &[String]) {
        for l in lines {
            assert!(!l.contains("<p") && !l.contains("</"), "raw tag: {l:?}");
        }
    }

    #[test]
    fn readme_header_keeps_title_and_tagline_next_to_the_image() {
        let src = "<p align=\"center\"><img src=\"x.png\"></p>\n\
                   <h1 align=\"center\">Project</h1>\n\
                   <p>Tagline</p>\n";
        let result = layout_src(src, 60, ImageMode::LocalOnly);
        let lines = line_strings(&result.lines);
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("🖼 x.png (image not found")),
            "{lines:#?}"
        );
        assert!(lines.iter().any(|l| l == "█ Project"), "{lines:#?}");
        assert!(lines.iter().any(|l| l == "Tagline"), "{lines:#?}");
        no_raw_tags(&lines);
        // The HTML heading is a real heading: it is in the TOC, pointing at
        // the line it renders on and the source line it was written on.
        assert_eq!(result.headings.len(), 1);
        let h = &result.headings[0];
        assert_eq!((h.level, h.text.as_str(), h.source_line), (1, "Project", 2));
        assert_eq!(lines[h.line_index], "█ Project");

        // Images off: the inline placeholder, as for a markdown image.
        let lines = render_text_lines(src, 60);
        assert!(lines.iter().any(|l| l == "🖼 x.png"), "{lines:#?}");
        assert!(lines.iter().any(|l| l == "█ Project"), "{lines:#?}");
        assert!(lines.iter().any(|l| l == "Tagline"), "{lines:#?}");
    }

    #[test]
    fn comment_only_block_renders_nothing() {
        let lines = render_text_lines("<!-- a\nmulti-line comment -->\n", 60);
        assert!(lines.iter().all(|l| l.is_empty()), "{lines:#?}");
        let lines = render_text_lines("before\n\n<!-- hidden -->\n\nafter\n", 60);
        assert!(!lines.iter().any(|l| l.contains("hidden")), "{lines:#?}");
    }

    #[test]
    fn details_and_summary_keep_their_text() {
        let src = "<details><summary>More</summary>body</details>\n";
        let lines = render_text_lines(src, 60);
        assert!(lines.iter().any(|l| l == "More"), "{lines:#?}");
        assert!(lines.iter().any(|l| l == "body"), "{lines:#?}");
        no_raw_tags(&lines);
        let summary = spans_of(src)
            .into_iter()
            .find(|s| s.text == "More")
            .unwrap();
        assert!(summary.style.bold, "summary is styled bold");
    }

    #[test]
    fn inline_kbd_is_styled_as_code() {
        let lines = render_text_lines("Press <kbd>Ctrl</kbd>+<kbd>C</kbd> now\n", 60);
        assert_eq!(lines[0], "Press Ctrl+C now");
        let spans = spans_of("Press <kbd>Ctrl</kbd> now\n");
        let ctrl = spans.iter().find(|s| s.text == "Ctrl").unwrap();
        assert!(ctrl.style.bg.is_some(), "kbd gets the code background");
        let now = spans.iter().find(|s| s.text.contains("now")).unwrap();
        assert!(now.style.bg.is_none(), "style ends at </kbd>");
    }

    #[test]
    fn inline_sub_sup_and_unknown_tags_keep_their_text() {
        let lines = render_text_lines("H<sub>2</sub>O and x<sup>2</sup> <span>s</span>\n", 60);
        assert_eq!(lines[0], "H₂O and x² s");
        // No Unicode form for every character: shown as written.
        let lines = render_text_lines("y<sub>ab</sub> and x<sup>q</sup>\n", 60);
        assert_eq!(lines[0], "yab and xq");
        // In an HTML block too.
        let lines = render_text_lines("<p>H<sub>2</sub>O and x<sup>n+1</sup></p>\n", 60);
        assert_eq!(lines[0], "H₂O and xⁿ⁺¹");
        // Unclosed: the text stays as written.
        let lines = render_text_lines("H<sub>2 and more\n", 60);
        assert_eq!(lines[0], "H2 and more");
    }

    #[test]
    fn malformed_markup_is_literal_text() {
        assert_eq!(render_text_lines("a < b\n", 60)[0], "a < b");
        let lines = render_text_lines("<div>a < b and <img src=\"x</div>\n", 60);
        assert!(lines.iter().any(|l| l.starts_with("a < b")), "{lines:#?}");
    }

    #[test]
    fn inline_and_block_links_carry_their_destination() {
        let spans = spans_of("see <a href=\"https://e.com/?a=1&amp;b=2\">site</a> ok\n");
        let site = spans.iter().find(|s| s.text == "site").unwrap();
        assert_eq!(
            site.style.link_url.as_deref(),
            Some("https://e.com/?a=1&b=2")
        );
        let ok = spans.iter().find(|s| s.text.contains("ok")).unwrap();
        assert_eq!(ok.style.link_url, None, "link ends at </a>");

        let spans = spans_of("<p>go <a href=\"docs/x.md\">here</a></p>\n");
        let here = spans.iter().find(|s| s.text == "here").unwrap();
        assert_eq!(here.style.link_url.as_deref(), Some("docs/x.md"));
    }

    #[test]
    fn unsafe_link_schemes_are_dropped_like_markdown_links() {
        for src in [
            "<p><a href=\"javascript:alert(1)\">js</a></p>\n",
            "x <a href=\"javascript:alert(1)\">js</a>\n",
            "<p><a href=\"&#x6A;avascript:alert(1)\">js</a></p>\n",
        ] {
            let spans = spans_of(src);
            let js = spans.iter().find(|s| s.text == "js").unwrap();
            assert_eq!(js.style.link_url, None, "{src}");
        }
    }

    #[test]
    fn script_and_style_elements_are_dropped_with_their_content() {
        let lines = render_text_lines(
            "<script>alert(1)</script>\n\n<style>p { color: red }</style>\n\nkept\n",
            60,
        );
        assert!(
            !lines
                .iter()
                .any(|l| l.contains("alert") || l.contains("color")),
            "{lines:#?}"
        );
        assert!(lines.iter().any(|l| l == "kept"));
        let lines = render_text_lines("x <script>bad()</script> y\n", 60);
        assert_eq!(lines[0].split_whitespace().collect::<Vec<_>>(), ["x", "y"]);
    }

    #[test]
    fn entities_breaks_and_rules_in_blocks() {
        let lines = render_text_lines("<p>A &amp; B &lt;tag&gt; &#169;<br>next</p>\n<hr>\n", 60);
        assert!(lines.iter().any(|l| l == "A & B <tag> ©"), "{lines:#?}");
        assert!(lines.iter().any(|l| l == "next"), "{lines:#?}");
        assert!(lines.iter().any(|l| l.contains('◆')), "{lines:#?}");
    }

    #[test]
    fn pre_is_a_code_block_with_its_whitespace() {
        let result = layout_src("<pre>\n  indented\n    more\n</pre>\n", 60, ImageMode::Off);
        assert_eq!(result.code_blocks.len(), 1);
        assert_eq!(result.code_blocks[0].source, "  indented\n    more");
    }
}

/// A 20 KB file of `>` is 20000 nested blockquotes; layout used to recurse
/// once per level and abort with a stack overflow. Nesting is now capped at
/// `MAX_BLOCK_DEPTH` and deeper content is flattened, not dropped.
#[cfg(test)]
mod deep_nesting {
    use super::*;
    use comrak::{parse_document, Arena};

    fn layout_on_small_stack(src: String) -> Vec<String> {
        // 1 MB: well under the 2 MB default test-thread stack and the 8 MB
        // main-thread stack, so a per-level recursion cannot hide here.
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let arena = Arena::new();
                let root = parse_document(&arena, &src, &crate::parser::options_for(&src));
                let theme = crate::theme::resolve_theme("dark");
                let result = layout_document(
                    root,
                    &theme,
                    60,
                    Spacing::Normal,
                    0,
                    None,
                    ImageMode::Off,
                    None,
                );
                line_strings(&result.lines)
            })
            .unwrap()
            .join()
            .expect("layout overflowed or panicked")
    }

    #[test]
    fn twenty_thousand_nested_blockquotes() {
        for src in [
            format!("{} deep\n", ">".repeat(20000)),
            format!("{}deep\n", "> ".repeat(20000)),
        ] {
            let lines = layout_on_small_stack(src);
            let content = lines.iter().find(|l| l.contains("deep")).unwrap();
            // Bars stop at the cap; the text is still there.
            assert_eq!(content.matches('│').count(), MAX_BLOCK_DEPTH);
        }
    }

    #[test]
    fn five_thousand_nested_lists() {
        let lines = layout_on_small_stack(format!("{}deep\n", "- ".repeat(5000)));
        assert!(lines.iter().any(|l| l.contains("deep")), "content dropped");
    }

    #[test]
    fn twenty_thousand_nested_emphasis_markers() {
        let src = format!("{}deep{}\n", "*".repeat(20000), "*".repeat(20000));
        let lines = layout_on_small_stack(src);
        assert!(lines.iter().any(|l| l.contains("deep")), "content dropped");
    }

    /// Lay `src` out on a 1 MB stack and report whether its `[^1]` footnote
    /// was parsed as one: the definition label is drawn bold, while literal
    /// `[^1]: …` text would be a plain paragraph.
    fn footnote_rendered(src: String) -> bool {
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let arena = Arena::new();
                let root = parse_document(&arena, &src, &crate::parser::options_for(&src));
                let theme = crate::theme::resolve_theme("dark");
                let result = layout_document(
                    root,
                    &theme,
                    60,
                    Spacing::Normal,
                    0,
                    None,
                    ImageMode::Off,
                    None,
                );
                result
                    .lines
                    .iter()
                    .flat_map(|l| &l.spans)
                    .any(|s| s.text == "[^1]: " && s.style.bold)
            })
            .unwrap()
            .join()
            .expect("layout overflowed or panicked")
    }

    const NOTE: &str = "\n\nText[^1].\n\n[^1]: the note\n";

    #[test]
    fn footnotes_render_beside_long_lines_that_nest_nothing() {
        // Control: an ordinary document.
        assert!(footnote_rendered(format!("Hello{NOTE}")));
        // A fenced block holding a 5000-character line of `_[*~`.
        let code = format!("```\n{}\n```{NOTE}", "_[*~".repeat(1250));
        assert!(
            footnote_rendered(code),
            "fenced code switched footnotes off"
        );
        // A wide table row with 300 links.
        let row: String = (0..300)
            .map(|i| format!("[l{i}](https://e.com/{i}) "))
            .collect();
        let table = format!("| a | b |\n|---|---|\n| {row} | x |{NOTE}");
        assert!(footnote_rendered(table), "table row switched footnotes off");
        // Hostile nesting still turns them off, and still renders.
        assert!(!footnote_rendered(format!(
            "{} deep{NOTE}",
            ">".repeat(20000)
        )));
    }

    #[test]
    fn nesting_below_the_cap_is_unchanged() {
        let lines = render_text_lines("> a\n> > b\n> > > c\n", 60);
        assert!(lines.iter().any(|l| l.trim() == "│ a"), "{lines:#?}");
        assert!(lines.iter().any(|l| l.trim() == "│   │ b"), "{lines:#?}");
        assert!(
            lines.iter().any(|l| l.trim() == "│   │   │ c"),
            "{lines:#?}"
        );
    }
}

/// Footnotes: what the reader's footnote popup is given.
#[cfg(test)]
mod footnotes {
    use super::*;
    use comrak::{parse_document, Arena};

    fn layout(src: &str) -> LayoutResult {
        let arena = Arena::new();
        let root = parse_document(&arena, src, &crate::parser::options());
        let theme = crate::theme::resolve_theme("dark");
        layout_document(
            root,
            &theme,
            60,
            Spacing::Normal,
            2,
            None,
            ImageMode::Off,
            None,
        )
    }

    fn text(line: &StyledLine) -> String {
        line.spans.iter().map(|s| s.text.as_str()).collect()
    }

    const DOC: &str = "Read this[^a] and that[^b].\n\n[^a]: Short note.\n\n[^b]: First para.\n\n    ```sh\n    echo hi\n    ```\n\n    - item\n";

    #[test]
    fn a_reference_carries_its_footnote_even_when_wrapped() {
        let r = layout(DOC);
        let names: Vec<_> = r.lines[0]
            .spans
            .iter()
            .filter_map(|s| s.style.footnote.as_deref())
            .collect();
        assert_eq!(names, ["a", "b"]);
        // Ordinary text and the definitions' labels carry none.
        assert!(r.lines[0].spans[0].style.footnote.is_none());
    }

    #[test]
    fn each_note_is_laid_out_on_its_own_narrower_and_without_margin() {
        let r = layout(DOC);
        assert_eq!(r.footnotes.len(), 2);
        assert_eq!(r.footnotes[0].name, "a");
        assert_eq!(text(&r.footnotes[0].lines[0]), "Short note.");
        let b: Vec<String> = r.footnotes[1].lines.iter().map(text).collect();
        assert_eq!(b[0], "First para.");
        assert!(b.iter().any(|l| l.contains("echo hi")), "{b:?}");
        assert!(b.iter().any(|l| l.contains("item")), "{b:?}");
        for line in &r.footnotes[1].lines {
            assert!(line.width() <= 60 - FOOTNOTE_INSET, "{}", text(line));
        }
        // No trailing blank lines.
        assert!(!b.last().unwrap().trim().is_empty());
    }

    #[test]
    fn note_text_is_sanitized_like_the_document() {
        let r = layout("x[^e]\n\n[^e]: bad \u{1b}]0;title\u{7} \u{202E}rev\n");
        let t = text(&r.footnotes[0].lines[0]);
        assert!(
            !t.contains('\u{1b}') && !t.contains('\u{7}') && !t.contains('\u{202E}'),
            "{t:?}"
        );
    }

    #[test]
    fn a_document_without_footnotes_has_none() {
        assert!(layout("# Just text\n\nno notes\n").footnotes.is_empty());
    }

    #[test]
    fn notes_nested_in_notes_are_recorded_once_each_and_quickly() {
        let mut src = String::from("x[^d0]\n\n");
        for n in 0..24 {
            src.push_str(&format!("{}[^d{n}]: n{n}\n\n", " ".repeat(4 * n)));
        }
        let start = std::time::Instant::now();
        let r = layout(&src);
        assert!(r.footnotes.len() <= 24, "{} notes", r.footnotes.len());
        let mut names: Vec<_> = r.footnotes.iter().map(|f| f.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), r.footnotes.len(), "a note recorded twice");
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn a_footnote_name_is_sanitized_wherever_it_is_shown() {
        let r = layout("x[^a\u{202E}b]\n\n[^a\u{202E}b]: note\n");
        for f in &r.footnotes {
            assert!(!f.name.contains('\u{202E}'), "{:?}", f.name);
        }
        for span in r.lines.iter().flat_map(|l| &l.spans) {
            if let Some(n) = &span.style.footnote {
                assert!(!n.contains('\u{202E}'), "{n:?}");
            }
        }
    }
}

/// The highlight cache must never change what is drawn: not on a warm
/// layout, not after the parallel pre-pass, not after a theme change.
#[cfg(test)]
mod highlight_cache {
    use super::*;
    use comrak::{parse_document, Arena};

    type Drawn = Vec<Vec<(String, Option<ColorSpec>)>>;

    /// Each test's code is its own (`tag`), so no other test can have
    /// warmed the cache for it: the first layout here is a cold one.
    fn doc(tag: &str, blocks: usize) -> String {
        let mut src = String::from("# Code\n\n");
        for i in 0..blocks {
            src.push_str(&format!(
                "```rust\n/* {tag} {i}: a comment\n   over two lines */\nfn f{i}() -> &'static str {{\n\tlet s = \"{tag}\"; // {i}\n    s\n}}\n```\n\n"
            ));
            src.push_str(&format!(
                "```python\ndef g{i}():\n    \"\"\"{tag}\"\"\"\n    return [x for x in range({i})]\n```\n\n"
            ));
            src.push_str(&format!(
                "- in a list\n\n  ```sh\n  echo {tag}-{i} | tr a-z A-Z\n  ```\n\n"
            ));
        }
        src.push_str(&format!(
            "note[^n]\n\n[^n]: ```js\n    const n = '{tag}';\n    ```\n"
        ));
        src
    }

    /// Every display line as (text, colour) pairs, footnotes included.
    /// `bypass`: highlight from scratch, never touching the cache.
    fn layout(src: &str, theme: &str, bypass: bool) -> Drawn {
        crate::highlight::BYPASS_CACHE.set(bypass);
        let arena = Arena::new();
        let root = parse_document(&arena, src, &crate::parser::options());
        let theme = crate::theme::resolve_theme(theme);
        let r = layout_document(
            root,
            &theme,
            60,
            Spacing::Normal,
            2,
            None,
            ImageMode::Off,
            None,
        );
        crate::highlight::BYPASS_CACHE.set(false);
        r.lines
            .iter()
            .chain(r.footnotes.iter().flat_map(|f| &f.lines))
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| (s.text.clone(), s.style.fg))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_warm_layout_is_the_same_as_a_cold_one() {
        for theme in ["dark", "terminal"] {
            let src = doc(&format!("warm-{theme}"), 3);
            let reference = layout(&src, theme, true);
            assert_eq!(layout(&src, theme, false), reference, "{theme}: cold");
            assert_eq!(layout(&src, theme, false), reference, "{theme}: warm");
        }
    }

    /// Enough code for the parallel pre-pass to run.
    #[test]
    fn the_parallel_pre_pass_draws_what_a_serial_layout_draws() {
        for theme in ["dark", "terminal"] {
            let src = doc(&format!("parallel-{theme}"), 120);
            assert!(src.len() > 2 * crate::highlight::PARALLEL_MIN_BYTES);
            let reference = layout(&src, theme, true);
            assert_eq!(layout(&src, theme, false), reference, "{theme}: first");
            assert_eq!(layout(&src, theme, false), reference, "{theme}: again");
        }
    }

    #[test]
    fn a_theme_change_does_not_keep_the_old_colours() {
        let src = doc("theme-change", 2);
        let dark = layout(&src, "dark", false);
        let light = layout(&src, "light", false);
        let ansi = layout(&src, "terminal", false);
        assert_eq!(light, layout(&src, "light", true));
        assert_eq!(ansi, layout(&src, "terminal", true));
        assert_ne!(dark, light);
        // The terminal theme's code is in palette colours, the others' in RGB.
        let keyword_fgs = |drawn: &Drawn| -> Vec<ColorSpec> {
            drawn
                .iter()
                .flatten()
                .filter(|(t, _)| t == "fn")
                .filter_map(|(_, fg)| *fg)
                .collect()
        };
        assert!(!keyword_fgs(&ansi).is_empty());
        assert!(
            keyword_fgs(&ansi)
                .iter()
                .all(|c| matches!(c, ColorSpec::Ansi(_))),
            "{:?}",
            keyword_fgs(&ansi)
        );
        assert!(
            keyword_fgs(&dark)
                .iter()
                .all(|c| matches!(c, ColorSpec::Rgb(..))),
            "{:?}",
            keyword_fgs(&dark)
        );
        // Back to the first theme: its own colours again.
        assert_eq!(layout(&src, "dark", false), dark);
    }
}
