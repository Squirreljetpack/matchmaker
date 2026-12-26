//! CommonMark event-stream renderer built on `pulldown-cmark`.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use unicode_width::UnicodeWidthStr;

use crate::{
    ImageDimension, RenderedDocument, RenderedImage,
    ext::{CodeBlockHandler, DefaultImagePlaceholder, ImagePlaceholderFormatter},
    ir::{DocumentIr, StyledLine, StyledSpan, trim_trailing_space, wrap_spans},
    table::TableBuilder,
    theme::{Style, Theme},
};

/// How table cells behave when a table exceeds [`RenderOptions::width`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TableOverflow {
    /// Wrap cell contents onto multiple lines within each column's width budget.
    #[default]
    Wrap,
    /// Truncate cell contents to a single line with a trailing `…`.
    Truncate,
    /// Ignore the width budget and render tables at their natural width.
    Overflow,
}

/// Rendering configuration passed to [`Renderer::render`].
#[derive(Debug, Clone, Default)]
pub struct RenderOptions {
    /// Available terminal width in columns for tables, horizontal rules, code
    /// diagrams, and optional prose wrapping.
    pub width: Option<usize>,
    /// Wrap prose paragraphs to [`RenderOptions::width`] when set.
    pub wrap_prose: bool,
    /// How table cells behave when a table exceeds [`RenderOptions::width`].
    pub table_overflow: TableOverflow,
}

/// CommonMark terminal renderer producing ANSI text (or `DocumentIr`) plus
/// exact image byte/line locations.
pub struct Renderer<'a> {
    theme: Theme,
    code_handlers: Vec<&'a dyn CodeBlockHandler>,
    placeholder: &'a dyn ImagePlaceholderFormatter,
}

impl<'a> Renderer<'a> {
    #[must_use]
    pub fn new(theme: Theme) -> Self {
        static DEFAULT_PLACEHOLDER: DefaultImagePlaceholder = DefaultImagePlaceholder;
        Self {
            theme,
            code_handlers: Vec::new(),
            placeholder: &DEFAULT_PLACEHOLDER,
        }
    }

    #[must_use]
    pub fn with_code_handler(mut self, handler: &'a dyn CodeBlockHandler) -> Self {
        self.code_handlers.push(handler);
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: &'a dyn ImagePlaceholderFormatter) -> Self {
        self.placeholder = placeholder;
        self
    }

    #[must_use]
    pub fn render(&self, md: &str, opts: &RenderOptions) -> RenderedDocument {
        self.render_ir(md, opts).into_rendered()
    }

    #[must_use]
    pub fn render_ir(&self, md: &str, opts: &RenderOptions) -> DocumentIr {
        let pm_opts =
            Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let parser = Parser::new_ext(md, pm_opts);
        let mut engine = RenderEngine {
            theme: &self.theme,
            code_handlers: &self.code_handlers,
            placeholder: self.placeholder,
            opts,
            lines: Vec::new(),
            images: Vec::new(),
            style_stack: Vec::new(),
            containers: Vec::new(),
            list_stack: Vec::new(),
            pending_item_prefix: None,
            in_paragraph: false,
            para_spans: Vec::new(),
            continuation: false,
            in_heading: false,
            heading_level: 1,
            in_code_block: false,
            code_lang: None,
            code_buf: String::new(),
            in_image: false,
            image_alt: String::new(),
            image_target: String::new(),
            image_title: String::new(),
            link_url: None,
            link_text: String::new(),
            table: None,
        };
        engine.drive(parser);
        DocumentIr {
            lines: engine.lines,
            images: engine.images,
        }
    }
}

enum ListKind {
    Unordered,
    Ordered(u64),
}

enum Container {
    BlockQuote(StyledSpan),
    ListItem(OpenItem),
}

struct OpenItem {
    /// Display width of the item's marker, used to indent continuation lines.
    indent: usize,
    /// The item's marker was emitted on its own line because its first content
    /// is a non-paragraph block construct; that block starts at the item's
    /// container column rather than indenting past the marker.
    block_after_marker: bool,
}

struct RenderEngine<'a, 'b> {
    theme: &'b Theme,
    code_handlers: &'b [&'a dyn CodeBlockHandler],
    placeholder: &'a dyn ImagePlaceholderFormatter,
    opts: &'b RenderOptions,
    lines: Vec<StyledLine>,
    images: Vec<RenderedImage>,
    style_stack: Vec<Style>,
    containers: Vec<Container>,
    list_stack: Vec<ListKind>,
    pending_item_prefix: Option<StyledSpan>,
    in_paragraph: bool,
    para_spans: Vec<StyledSpan>,
    /// The current block already emitted part of its inline run, so the next
    /// flush continues the same logical line and uses the continuation prefix.
    continuation: bool,
    in_heading: bool,
    heading_level: usize,
    in_code_block: bool,
    code_lang: Option<String>,
    code_buf: String,
    in_image: bool,
    image_alt: String,
    image_target: String,
    image_title: String,
    link_url: Option<String>,
    link_text: String,
    table: Option<TableBuilder>,
}

impl RenderEngine<'_, '_> {
    fn current_style(&self) -> Style {
        self.style_stack.last().copied().unwrap_or_default()
    }

    fn push_style(&mut self, style: Style) {
        let accumulated = self.current_style().patched(style);
        self.style_stack.push(accumulated);
    }

    fn blockquote_prefixes(&self) -> Vec<StyledSpan> {
        self.containers
            .iter()
            .filter_map(|c| match c {
                Container::BlockQuote(span) => Some(span.clone()),
                Container::ListItem(_) => None,
            })
            .collect()
    }

    fn container_block_prefixes(&self) -> Vec<StyledSpan> {
        self.containers
            .iter()
            .filter_map(|c| match c {
                Container::BlockQuote(span) => Some(span.clone()),
                Container::ListItem(item) if !item.block_after_marker && item.indent > 0 => {
                    Some(StyledSpan::new(" ".repeat(item.indent), Style::default()))
                }
                Container::ListItem(_) => None,
            })
            .collect()
    }

    fn clear_block_after_marker(&mut self) {
        if let Some(Container::ListItem(item)) = self.containers.last_mut() {
            item.block_after_marker = false;
        }
    }

    fn push_blank_line_if_needed(&mut self) {
        if self.lines.last().is_some_and(|l| !l.blank) {
            self.lines.push(StyledLine {
                spans: self.blockquote_prefixes(),
                full_image: None,
                blank: true,
            });
        }
    }

    fn take_prefixes(&mut self) -> (Vec<StyledSpan>, Vec<StyledSpan>) {
        let mut first = Vec::new();
        let mut cont = Vec::new();
        let pending = self.pending_item_prefix.take();
        let last_list_idx = self
            .containers
            .iter()
            .rposition(|c| matches!(c, Container::ListItem(_)));

        for (idx, c) in self.containers.iter().enumerate() {
            match c {
                Container::BlockQuote(span) => {
                    first.push(span.clone());
                    cont.push(span.clone());
                }
                Container::ListItem(item) => {
                    if Some(idx) == last_list_idx
                        && let Some(item_pref) = pending.as_ref()
                    {
                        first.push(item_pref.clone());
                        if item.indent > 0 {
                            cont.push(StyledSpan::new(" ".repeat(item.indent), Style::default()));
                        }
                    } else if !item.block_after_marker && item.indent > 0 {
                        let pad = StyledSpan::new(" ".repeat(item.indent), Style::default());
                        first.push(pad.clone());
                        cont.push(pad);
                    }
                }
            }
        }
        (first, cont)
    }

    /// Emit a pending list marker as its own line, for an item whose first
    /// content is a block construct rather than inline text.
    /// Flush any open inline run or pending list marker before entering a
    /// block-level child construct, then emit a separator blank line if needed.
    fn before_child_block(&mut self, suppress_marker_indent: bool) {
        if !self.para_spans.is_empty() {
            self.flush_inline_buffer(true);
            self.continuation = false;
            self.push_blank_line_if_needed();
        } else {
            self.push_blank_line_if_needed();
            self.flush_pending_marker(suppress_marker_indent);
        }
    }

    fn flush_pending_marker(&mut self, suppress_block_indent: bool) {
        if self.pending_item_prefix.is_none() {
            return;
        }
        let (mut spans, _) = self.take_prefixes();
        let min_len = spans.len().saturating_sub(1);
        trim_trailing_space(&mut spans, min_len);
        self.lines.push(StyledLine {
            spans,
            full_image: None,
            blank: false,
        });
        if suppress_block_indent && let Some(Container::ListItem(item)) = self.containers.last_mut()
        {
            item.block_after_marker = true;
        }
    }

    fn push_inline_span(&mut self, span: StyledSpan) {
        if let Some(table) = self.table.as_mut() {
            table.push_cell_span(span);
        } else {
            self.para_spans.push(span);
        }
    }

    fn flush_inline_buffer(&mut self, allow_wrap: bool) {
        let spans = std::mem::take(&mut self.para_spans);
        if spans.is_empty() && self.pending_item_prefix.is_none() {
            return;
        }

        let continuing = std::mem::take(&mut self.continuation);
        let (first_prefix, cont_prefix) = self.take_prefixes();
        let first_prefix = if continuing {
            cont_prefix.clone()
        } else {
            first_prefix
        };
        self.continuation = true;

        // Standalone block image detection: the inline run holds a single image
        // and optional whitespace.
        let image_count = spans.iter().filter(|s| s.image_idx.is_some()).count();
        let has_non_ws_text = spans
            .iter()
            .any(|s| s.image_idx.is_none() && !s.text.trim().is_empty());
        if image_count == 1 && !has_non_ws_text {
            let img_idx = spans.iter().find_map(|s| s.image_idx).unwrap_or_default();
            let mut out_spans = first_prefix;
            if let Some(img_span) = spans.into_iter().find(|s| s.image_idx == Some(img_idx)) {
                out_spans.push(img_span);
            }
            self.lines.push(StyledLine {
                spans: out_spans,
                full_image: Some(img_idx),
                blank: false,
            });
            return;
        }

        let width = if allow_wrap && self.opts.wrap_prose {
            self.opts.width
        } else {
            None
        };
        self.lines
            .extend(wrap_spans(&spans, &first_prefix, &cont_prefix, width));
    }

    /// Whether an image emitted right now joins an inline run rather than
    /// occupying its own block line.
    fn image_is_inline(&self) -> bool {
        self.in_paragraph
            || self.in_heading
            || self.table.is_some()
            || !self.para_spans.is_empty()
            || !self.list_stack.is_empty()
    }

    /// Register an image and emit its placeholder span, inline when inside a
    /// paragraph, heading, or table cell and as its own line otherwise.
    fn emit_image_span(
        &mut self,
        alt: String,
        target: String,
        title: Option<String>,
        width: ImageDimension,
        height: ImageDimension,
    ) {
        let placeholder_text = self.placeholder.format_placeholder(&alt, &target);
        let idx = self.images.len();
        self.images.push(RenderedImage {
            byte_range: 0..0,
            line_index: 0,
            alt,
            target,
            title,
            width,
            height,
        });
        let style = self.current_style().patched(self.theme.image_placeholder);
        let span = StyledSpan::image(placeholder_text, style, idx);
        if self.image_is_inline() {
            self.push_inline_span(span);
        } else {
            let (mut out_spans, _) = self.take_prefixes();
            out_spans.push(span);
            self.lines.push(StyledLine {
                spans: out_spans,
                full_image: Some(idx),
                blank: false,
            });
        }
    }

    fn emit_image(&mut self, alt: String, target: String, title: Option<String>) {
        let (width, height) = title.as_deref().map_or(
            (ImageDimension::Auto, ImageDimension::Auto),
            parse_image_title_dims,
        );
        self.emit_image_span(alt, target, title, width, height);
    }

    /// Raw HTML: `<img>` tags become image placeholders, everything else is
    /// echoed in the theme's html style. Block-level HTML keeps its own lines.
    fn on_html(&mut self, html: &str, block: bool) {
        if let Some((alt, src, width, height)) = parse_html_img(html) {
            let standalone = !self.image_is_inline();
            if standalone {
                self.push_blank_line_if_needed();
            }
            self.emit_image_span(alt, src, None, width, height);
            if standalone {
                self.push_blank_line_if_needed();
            }
            return;
        }
        if self.in_image {
            self.image_alt.push_str(html.trim());
            return;
        }
        let text = html.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            return;
        }
        let style = self.current_style().patched(self.theme.html);
        if !block || self.table.is_some() {
            self.push_inline_span(StyledSpan::new(text, style));
            return;
        }
        self.before_child_block(true);
        let pfx = self.container_block_prefixes();
        for html_line in text.lines() {
            let mut spans = pfx.clone();
            spans.push(StyledSpan::new(html_line, style));
            self.lines.push(StyledLine {
                spans,
                full_image: None,
                blank: false,
            });
        }
        self.clear_block_after_marker();
        self.push_blank_line_if_needed();
    }

    fn drive<'p>(&mut self, parser: Parser<'p>) {
        for event in parser {
            match event {
                Event::Start(tag) => self.on_start(tag),
                Event::End(tag_end) => self.on_end(tag_end),
                Event::Text(text) => {
                    if self.in_code_block {
                        self.code_buf.push_str(&text);
                    } else if self.in_image {
                        self.image_alt.push_str(&text);
                    } else {
                        if self.link_url.is_some() {
                            self.link_text.push_str(&text);
                        }
                        let style = self.current_style();
                        self.push_inline_span(StyledSpan::new(text.as_ref(), style));
                    }
                }
                Event::Code(code) => {
                    if self.in_image {
                        self.image_alt.push_str(&code);
                    } else {
                        if self.link_url.is_some() {
                            self.link_text.push_str(&code);
                        }
                        let style = self.current_style().patched(self.theme.inline_code);
                        self.push_inline_span(StyledSpan::new(code.as_ref(), style));
                    }
                }
                Event::SoftBreak => {
                    if self.in_image {
                        self.image_alt.push(' ');
                    } else if self.table.is_some() || self.opts.wrap_prose {
                        self.push_inline_span(StyledSpan::new(" ", self.current_style()));
                    } else {
                        self.flush_inline_buffer(false);
                    }
                }
                Event::HardBreak => {
                    if self.table.is_some() {
                        self.push_inline_span(StyledSpan::new(" ", self.current_style()));
                    } else {
                        self.flush_inline_buffer(true);
                    }
                }
                Event::Rule => {
                    self.before_child_block(false);
                    let pfx = self.container_block_prefixes();
                    let prefix_w: usize = pfx.iter().map(StyledSpan::display_width).sum();
                    let w = self
                        .opts
                        .width
                        .unwrap_or(40)
                        .min(80)
                        .saturating_sub(prefix_w);
                    let rule: String =
                        std::iter::repeat_n(self.theme.horizontal_rule_char, w).collect();
                    let mut spans = pfx;
                    spans.push(StyledSpan::new(rule, self.theme.horizontal_rule_style));
                    self.lines.push(StyledLine {
                        spans,
                        full_image: None,
                        blank: false,
                    });
                    self.push_blank_line_if_needed();
                }
                Event::TaskListMarker(checked) => {
                    let marker = if checked { "☑ " } else { "☐ " };
                    self.push_inline_span(StyledSpan::new(marker, self.theme.bullet_style));
                }
                Event::Html(html) => self.on_html(&html, true),
                Event::InlineHtml(html) => self.on_html(&html, false),
                Event::FootnoteReference(name) => {
                    let style = self.current_style();
                    self.push_inline_span(StyledSpan::new(format!("[^{name}]"), style));
                }
                Event::InlineMath(m) | Event::DisplayMath(m) => {
                    let style = self.current_style().patched(self.theme.inline_code);
                    self.push_inline_span(StyledSpan::new(m.as_ref(), style));
                }
            }
        }

        while self.lines.last().is_some_and(|l| l.blank) {
            self.lines.pop();
        }
    }

    fn on_start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.in_paragraph = true;
                self.continuation = false;
            }
            Tag::Heading { level, .. } => {
                self.push_blank_line_if_needed();
                self.in_heading = true;
                self.continuation = false;
                self.heading_level = (level as usize).clamp(1, 6);
                let style = self.theme.headers[self.heading_level - 1];
                self.push_style(style);
            }
            Tag::BlockQuote(_) => {
                self.before_child_block(true);
                self.containers.push(Container::BlockQuote(StyledSpan::new(
                    self.theme.blockquote_prefix.clone(),
                    self.theme.blockquote_style,
                )));
                self.push_style(self.theme.blockquote_style);
            }
            Tag::CodeBlock(kind) => {
                self.before_child_block(true);
                self.in_code_block = true;
                self.code_buf.clear();
                self.code_lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        let lang = info.split_whitespace().next().unwrap_or("");
                        (!lang.is_empty()).then(|| lang.to_string())
                    }
                    CodeBlockKind::Indented => None,
                };
            }
            Tag::List(start) => {
                if self.list_stack.is_empty() {
                    self.push_blank_line_if_needed();
                } else if !self.para_spans.is_empty() {
                    self.flush_inline_buffer(true);
                    self.continuation = false;
                } else {
                    self.flush_pending_marker(false);
                }
                let kind = match start {
                    Some(n) => ListKind::Ordered(n),
                    None => ListKind::Unordered,
                };
                self.list_stack.push(kind);
            }
            Tag::Item => {
                self.continuation = false;
                let depth = self.list_stack.len().saturating_sub(1);
                let prefix_str = match self.list_stack.last_mut() {
                    Some(ListKind::Ordered(n)) => {
                        let s = format!("{n}. ");
                        *n += 1;
                        s
                    }
                    Some(ListKind::Unordered) | None => {
                        let bullets = &self.theme.bullet_chars;
                        let ch = bullets
                            .get(depth % bullets.len().max(1))
                            .map_or("•", String::as_str);
                        format!("{ch} ")
                    }
                };
                let prefix = StyledSpan::new(prefix_str, self.theme.bullet_style);
                self.containers.push(Container::ListItem(OpenItem {
                    indent: prefix.display_width(),
                    block_after_marker: false,
                }));
                self.pending_item_prefix = Some(prefix);
            }
            Tag::Emphasis => self.push_style(self.theme.italic),
            Tag::Strong => self.push_style(self.theme.bold),
            Tag::Strikethrough => self.push_style(self.theme.strikethrough),
            Tag::Link { dest_url, .. } => {
                self.push_style(self.theme.link);
                self.link_url = Some(dest_url.into_string());
                self.link_text.clear();
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                self.in_image = true;
                self.image_alt.clear();
                self.image_target = dest_url.into_string();
                self.image_title = title.into_string();
            }
            Tag::Table(alignments) => {
                self.before_child_block(true);
                self.table = Some(TableBuilder::new(alignments));
            }
            Tag::TableHead => {
                if let Some(t) = self.table.as_mut() {
                    t.in_header = true;
                }
            }
            Tag::TableRow | Tag::TableCell => {}
            _ => {}
        }
    }

    fn on_end(&mut self, tag_end: TagEnd) {
        match tag_end {
            TagEnd::Paragraph => {
                self.flush_inline_buffer(true);
                self.in_paragraph = false;
                if self.list_stack.is_empty() {
                    self.push_blank_line_if_needed();
                }
            }
            TagEnd::Heading(_) => {
                self.flush_inline_buffer(false);
                self.style_stack.pop();
                self.in_heading = false;
                self.push_blank_line_if_needed();
            }
            TagEnd::BlockQuote(_) => {
                self.flush_inline_buffer(true);
                self.style_stack.pop();
                self.containers.pop();
                self.clear_block_after_marker();
                self.push_blank_line_if_needed();
            }
            TagEnd::CodeBlock => {
                self.in_code_block = false;
                let code = std::mem::take(&mut self.code_buf);
                let lang = self.code_lang.take();
                let pfx = self.container_block_prefixes();
                let prefix_w: usize = pfx.iter().map(StyledSpan::display_width).sum();
                let avail_w = self.opts.width.map(|w| w.saturating_sub(prefix_w + 2));

                let custom = self
                    .code_handlers
                    .iter()
                    .find_map(|h| h.format_block(lang.as_deref(), &code, avail_w));

                match custom {
                    Some(diagram_lines) => {
                        for line in diagram_lines {
                            let mut spans = pfx.clone();
                            spans.push(StyledSpan::new(line, Style::new()));
                            self.lines.push(StyledLine {
                                spans,
                                full_image: None,
                                blank: false,
                            });
                        }
                    }
                    None => {
                        let code_lines: Vec<&str> = code
                            .trim_end_matches(['\r', '\n'])
                            .split('\n')
                            .map(|l| l.strip_suffix('\r').unwrap_or(l))
                            .collect();
                        let max_len = code_lines.iter().map(|l| l.width()).max().unwrap_or(0);
                        for line in code_lines {
                            let pad = max_len.saturating_sub(line.width());
                            let mut spans = pfx.clone();
                            spans.push(StyledSpan::new("  ", Style::new()));
                            spans.push(StyledSpan::new(
                                format!("{line}{}", " ".repeat(pad)),
                                self.theme.code_block,
                            ));
                            self.lines.push(StyledLine {
                                spans,
                                full_image: None,
                                blank: false,
                            });
                        }
                    }
                }
                self.clear_block_after_marker();
                self.push_blank_line_if_needed();
            }
            TagEnd::List(_) => {
                self.list_stack.pop();
                self.clear_block_after_marker();
                if self.list_stack.is_empty() {
                    self.push_blank_line_if_needed();
                }
            }
            TagEnd::Item => {
                self.flush_inline_buffer(true);
                self.continuation = false;
                if matches!(self.containers.last(), Some(Container::ListItem(_))) {
                    self.containers.pop();
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.style_stack.pop();
            }
            TagEnd::Link => {
                self.style_stack.pop();
                let url = self.link_url.take();
                let text = std::mem::take(&mut self.link_text);
                if let Some(url) = url
                    && !url.is_empty()
                    && !url.starts_with('#')
                    && url != text
                {
                    let style = self.current_style().patched(self.theme.link_url);
                    self.push_inline_span(StyledSpan::new(format!(" ({url})"), style));
                }
            }
            TagEnd::Image => {
                self.in_image = false;
                let alt = std::mem::take(&mut self.image_alt);
                let target = std::mem::take(&mut self.image_target);
                let title_raw = std::mem::take(&mut self.image_title);
                let title = (!title_raw.is_empty()).then_some(title_raw);
                self.emit_image(alt, target, title);
            }
            TagEnd::TableCell => {
                if let Some(t) = self.table.as_mut() {
                    t.finish_cell();
                }
            }
            TagEnd::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    t.finish_row();
                }
            }
            TagEnd::TableHead => {
                if let Some(t) = self.table.as_mut() {
                    t.finish_row();
                    t.in_header = false;
                }
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    let pfx = self.container_block_prefixes();
                    let rendered =
                        t.render(self.theme, &pfx, self.opts.width, self.opts.table_overflow);
                    self.lines.extend(rendered);
                    self.clear_block_after_marker();
                    self.push_blank_line_if_needed();
                }
            }
            _ => {}
        }
    }
}

fn parse_dim_token(token: &str) -> Option<ImageDimension> {
    let t = token.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(pct_str) = t.strip_suffix('%') {
        let pct = pct_str.trim().parse::<u8>().ok()?;
        return Some(ImageDimension::Percent(pct.clamp(1, 100)));
    }
    let cells = t.parse::<u16>().ok()?;
    (cells > 0).then_some(ImageDimension::Cells(cells))
}

fn parse_image_title_dims(title: &str) -> (ImageDimension, ImageDimension) {
    let mut width = ImageDimension::Auto;
    let mut height = ImageDimension::Auto;

    for part in title.split_whitespace() {
        if let Some(val) = part.strip_prefix("width=") {
            if let Some(d) = parse_dim_token(val) {
                width = d;
            }
        } else if let Some(val) = part.strip_prefix("height=") {
            if let Some(d) = parse_dim_token(val) {
                height = d;
            }
        } else if let Some((w_str, h_str)) = part.split_once('x') {
            if let Some(d) = parse_dim_token(w_str) {
                width = d;
            }
            if let Some(d) = parse_dim_token(h_str) {
                height = d;
            }
        } else if let Some(d) = parse_dim_token(part) {
            // A bare token (`"50%"`, `"40"`) constrains the width.
            width = d;
        }
    }

    (width, height)
}

fn parse_html_img(html: &str) -> Option<(String, String, ImageDimension, ImageDimension)> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0usize;
    let after = loop {
        let rel = lower[from..].find("<img")?;
        let rest = &html[from + rel + 4..];
        if rest
            .as_bytes()
            .first()
            .is_some_and(|&b| b.is_ascii_whitespace() || b == b'/' || b == b'>')
        {
            break rest;
        }
        from += rel + 4;
    };
    let end = after.find('>')?;
    let attrs = &after[..end];

    let src = extract_html_attr(attrs, "src")?;
    if src.is_empty() {
        return None;
    }
    let alt = extract_html_attr(attrs, "alt").unwrap_or_default();
    let width = extract_html_attr(attrs, "width")
        .and_then(|v| parse_dim_token(&v))
        .unwrap_or_default();
    let height = extract_html_attr(attrs, "height")
        .and_then(|v| parse_dim_token(&v))
        .unwrap_or_default();
    Some((alt, src, width, height))
}

fn extract_html_attr(attrs: &str, target_name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let val = if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
            let quote = bytes[i];
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let slice = &attrs[start..i];
            if i < bytes.len() {
                i += 1;
            }
            slice
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
            &attrs[start..i]
        };
        if name.eq_ignore_ascii_case(target_name) {
            return Some(val.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImageDimension::{Auto, Cells, Percent};

    #[test]
    fn image_titles_parse_cells_percent_and_keyed_dimensions() {
        assert_eq!(parse_image_title_dims("30x10"), (Cells(30), Cells(10)));
        assert_eq!(
            parse_image_title_dims("width=30 height=10"),
            (Cells(30), Cells(10))
        );
        assert_eq!(parse_image_title_dims("50%"), (Percent(50), Auto));
        assert_eq!(parse_image_title_dims("x10"), (Auto, Cells(10)));
        assert_eq!(parse_image_title_dims("120%"), (Percent(100), Auto));
        assert_eq!(parse_image_title_dims("0"), (Auto, Auto));
        assert_eq!(parse_image_title_dims("a screenshot"), (Auto, Auto));
        assert_eq!(parse_image_title_dims(""), (Auto, Auto));
    }

    #[test]
    fn html_img_attributes_are_case_insensitive() {
        let (alt, src, width, height) =
            parse_html_img("<IMG SRC=\"a.png\" Alt='logo' WIDTH=40 height=\"25%\">").unwrap();
        assert_eq!((alt.as_str(), src.as_str()), ("logo", "a.png"));
        assert_eq!((width, height), (Cells(40), Percent(25)));
        assert!(parse_html_img("<p>no image</p>").is_none());
        assert!(parse_html_img("<imgx src=\"a.png\">").is_none());
        assert!(parse_html_img("<img alt=\"no src\">").is_none());

        let (alt2, src2, _, _) =
            parse_html_img("<img alt=\"my src=bad.png\" src=\"real.png\">").unwrap();
        assert_eq!(
            (alt2.as_str(), src2.as_str()),
            ("my src=bad.png", "real.png")
        );
    }
}
