//! CommonMark event-stream renderer built on `pulldown-cmark`.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use unicode_width::UnicodeWidthStr;

use crate::{
    DocumentIr, ImageDimension, RenderedDocument, RenderedImage,
    ext::{CodeBlockHandler, DefaultImagePlaceholder, ImagePlaceholderFormatter},
    ir::{IrBuilder, Span, wrap_spans},
    table::{TableBuilder, TableScratch},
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
            ir: IrBuilder::new(),
            style_stack: Vec::new(),
            containers: Vec::new(),
            list_stack: Vec::new(),
            pending_item_prefix: None,
            in_paragraph: false,
            para_spans: Vec::new(),
            first_prefix: Vec::new(),
            cont_prefix: Vec::new(),
            block_prefix: Vec::new(),
            table_scratch: TableScratch::default(),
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
        engine.ir.into_document()
    }
}

enum ListKind {
    Unordered,
    Ordered(u64),
}

enum Container {
    BlockQuote(Span),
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
    ir: IrBuilder,
    style_stack: Vec<Style>,
    containers: Vec<Container>,
    list_stack: Vec<ListKind>,
    pending_item_prefix: Option<Span>,
    in_paragraph: bool,
    para_spans: Vec<Span>,
    first_prefix: Vec<Span>,
    cont_prefix: Vec<Span>,
    block_prefix: Vec<Span>,
    table_scratch: TableScratch,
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

    fn clear_block_after_marker(&mut self) {
        if let Some(Container::ListItem(item)) = self.containers.last_mut() {
            item.block_after_marker = false;
        }
    }

    fn push_blank_line_if_needed(&mut self) {
        if self.ir.lines.last().is_some_and(|l| !l.blank) {
            let mark = self.ir.line_mark();
            for container in &self.containers {
                if let Container::BlockQuote(span) = container {
                    self.ir.push_span(*span);
                }
            }
            self.ir.finish_line(mark, None, true);
        }
    }

    fn fill_block_prefixes(&mut self) {
        self.block_prefix.clear();
        for container in &self.containers {
            match container {
                Container::BlockQuote(span) => self.block_prefix.push(*span),
                Container::ListItem(item) if !item.block_after_marker && item.indent > 0 => {
                    let pad = self.ir.space_span(item.indent);
                    self.block_prefix.push(pad);
                }
                Container::ListItem(_) => {}
            }
        }
    }

    fn take_prefixes(&mut self) {
        self.first_prefix.clear();
        self.cont_prefix.clear();
        let pending = self.pending_item_prefix.take();
        let last_list_idx = self
            .containers
            .iter()
            .rposition(|c| matches!(c, Container::ListItem(_)));

        for (idx, c) in self.containers.iter().enumerate() {
            match c {
                Container::BlockQuote(span) => {
                    self.first_prefix.push(*span);
                    self.cont_prefix.push(*span);
                }
                Container::ListItem(item) => {
                    if Some(idx) == last_list_idx
                        && let Some(item_pref) = pending
                    {
                        self.first_prefix.push(item_pref);
                        if item.indent > 0 {
                            let pad = self.ir.space_span(item.indent);
                            self.cont_prefix.push(pad);
                        }
                    } else if !item.block_after_marker && item.indent > 0 {
                        let pad = self.ir.space_span(item.indent);
                        self.first_prefix.push(pad);
                        self.cont_prefix.push(pad);
                    }
                }
            }
        }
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
        self.take_prefixes();
        let mark = self.ir.line_mark();
        self.ir.push_spans(&self.first_prefix);
        let prefix_len = self.first_prefix.len();
        let min_len = mark + prefix_len.saturating_sub(1);
        self.ir.trim_line(min_len);
        self.ir.finish_line(mark, None, false);
        if suppress_block_indent && let Some(Container::ListItem(item)) = self.containers.last_mut()
        {
            item.block_after_marker = true;
        }
    }

    fn push_inline_span(&mut self, span: Span) {
        if let Some(table) = self.table.as_mut() {
            table.push_cell_span(&mut self.ir, span);
        } else {
            self.para_spans.push(span);
        }
    }

    fn flush_inline_buffer(&mut self, allow_wrap: bool) {
        if self.para_spans.is_empty() && self.pending_item_prefix.is_none() {
            return;
        }

        let continuing = std::mem::take(&mut self.continuation);
        self.take_prefixes();
        if continuing {
            self.first_prefix.clone_from(&self.cont_prefix);
        }
        self.continuation = true;

        // Standalone block image detection: the inline run holds a single image
        // and optional whitespace.
        let image_count = self
            .para_spans
            .iter()
            .filter(|s| s.image_idx.is_some())
            .count();
        let has_non_ws_text = self
            .para_spans
            .iter()
            .any(|s| s.image_idx.is_none() && !s.text(&self.ir.text).trim().is_empty());
        if image_count == 1 && !has_non_ws_text {
            let img_idx = self
                .para_spans
                .iter()
                .find_map(|s| s.image_idx)
                .unwrap_or_default();
            let mark = self.ir.line_mark();
            self.ir.push_spans(&self.first_prefix);
            if let Some(img_span) = self
                .para_spans
                .iter()
                .find(|s| s.image_idx == Some(img_idx))
            {
                self.ir.push_span(*img_span);
            }
            self.ir.finish_line(mark, Some(img_idx), false);
            self.para_spans.clear();
            return;
        }

        let width = if allow_wrap && self.opts.wrap_prose {
            self.opts.width
        } else {
            None
        };
        wrap_spans(
            &mut self.ir,
            &self.para_spans,
            &self.first_prefix,
            &self.cont_prefix,
            width,
        );
        self.para_spans.clear();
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
        let idx = self.ir.images.len();
        self.ir.images.push(RenderedImage {
            byte_range: 0..0,
            line_index: 0,
            alt,
            target,
            title,
            width,
            height,
        });
        let style = self.current_style().patched(self.theme.image_placeholder);
        let (start, end) = self.ir.add_text(&placeholder_text);
        let span = Span {
            start,
            end,
            style,
            image_idx: Some(idx),
        };
        if self.image_is_inline() {
            self.push_inline_span(span);
        } else {
            self.take_prefixes();
            let mark = self.ir.line_mark();
            self.ir.push_spans(&self.first_prefix);
            self.ir.push_span(span);
            self.ir.finish_line(mark, Some(idx), false);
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
            let span = self.ir.text_span(text, style);
            self.push_inline_span(span);
            return;
        }
        self.before_child_block(true);
        self.fill_block_prefixes();
        let (base_start, _) = self.ir.add_text(text);
        let mut offset = 0usize;
        for raw_line in text.split('\n') {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            let start = base_start + offset as u32;
            let end = start + line.len() as u32;
            let mark = self.ir.line_mark();
            self.ir.push_spans(&self.block_prefix);
            self.ir.push_span(Span {
                start,
                end,
                style,
                image_idx: None,
            });
            self.ir.finish_line(mark, None, false);
            offset += raw_line.len() + 1;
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
                        let span = self.ir.text_span(text.as_ref(), style);
                        self.push_inline_span(span);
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
                        let span = self.ir.text_span(code.as_ref(), style);
                        self.push_inline_span(span);
                    }
                }
                Event::SoftBreak => {
                    if self.in_image {
                        self.image_alt.push(' ');
                    } else if self.table.is_some() || self.opts.wrap_prose {
                        let style = self.current_style();
                        let span = self.ir.text_span(" ", style);
                        self.push_inline_span(span);
                    } else {
                        self.flush_inline_buffer(false);
                    }
                }
                Event::HardBreak => {
                    if self.table.is_some() {
                        let style = self.current_style();
                        let span = self.ir.text_span(" ", style);
                        self.push_inline_span(span);
                    } else {
                        self.flush_inline_buffer(true);
                    }
                }
                Event::Rule => {
                    self.before_child_block(false);
                    self.fill_block_prefixes();
                    let prefix_w: usize = self
                        .block_prefix
                        .iter()
                        .map(|s| s.display_width(&self.ir.text))
                        .sum();
                    let w = self
                        .opts
                        .width
                        .unwrap_or(40)
                        .min(80)
                        .saturating_sub(prefix_w);
                    let start = self.ir.text.len() as u32;
                    for _ in 0..w {
                        self.ir.text.push(self.theme.horizontal_rule_char);
                    }
                    let end = self.ir.text.len() as u32;
                    let mark = self.ir.line_mark();
                    self.ir.push_spans(&self.block_prefix);
                    self.ir.push_span(Span {
                        start,
                        end,
                        style: self.theme.horizontal_rule_style,
                        image_idx: None,
                    });
                    self.ir.finish_line(mark, None, false);
                    self.push_blank_line_if_needed();
                }
                Event::TaskListMarker(checked) => {
                    let marker = if checked { "☑ " } else { "☐ " };
                    let span = self.ir.text_span(marker, self.theme.bullet_style);
                    self.push_inline_span(span);
                }
                Event::Html(html) => self.on_html(&html, true),
                Event::InlineHtml(html) => self.on_html(&html, false),
                Event::FootnoteReference(name) => {
                    let style = self.current_style();
                    let start = self.ir.text.len() as u32;
                    self.ir.text.push_str("[^");
                    self.ir.text.push_str(name.as_ref());
                    self.ir.text.push(']');
                    let end = self.ir.text.len() as u32;
                    let span = Span {
                        start,
                        end,
                        style,
                        image_idx: None,
                    };
                    self.push_inline_span(span);
                }
                Event::InlineMath(m) | Event::DisplayMath(m) => {
                    let style = self.current_style().patched(self.theme.inline_code);
                    let span = self.ir.text_span(m.as_ref(), style);
                    self.push_inline_span(span);
                }
            }
        }

        while self.ir.lines.last().is_some_and(|l| l.blank) {
            self.ir.lines.pop();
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
                let style = self.theme.blockquote_style;
                let prefix = self.theme.blockquote_prefix.as_str();
                let span = self.ir.text_span(prefix, style);
                self.containers.push(Container::BlockQuote(span));
                self.push_style(style);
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
                let bullet_style = self.theme.bullet_style;
                let start = self.ir.text.len() as u32;
                match self.list_stack.last_mut() {
                    Some(ListKind::Ordered(n)) => {
                        push_u64_dec(&mut self.ir.text, *n);
                        self.ir.text.push_str(". ");
                        *n += 1;
                    }
                    Some(ListKind::Unordered) | None => {
                        let bullets = &self.theme.bullet_chars;
                        let ch = bullets
                            .get(depth % bullets.len().max(1))
                            .map_or("•", String::as_str);
                        self.ir.text.push_str(ch);
                        self.ir.text.push(' ');
                    }
                }
                let end = self.ir.text.len() as u32;
                let prefix = Span {
                    start,
                    end,
                    style: bullet_style,
                    image_idx: None,
                };
                let indent = prefix.display_width(&self.ir.text);
                self.containers.push(Container::ListItem(OpenItem {
                    indent,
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
                let mut code = std::mem::take(&mut self.code_buf);
                let lang = self.code_lang.take();
                self.fill_block_prefixes();
                let prefix_w: usize = self
                    .block_prefix
                    .iter()
                    .map(|s| s.display_width(&self.ir.text))
                    .sum();
                let avail_w = self.opts.width.map(|w| w.saturating_sub(prefix_w + 2));

                let custom = self
                    .code_handlers
                    .iter()
                    .find_map(|h| h.format_block(lang.as_deref(), &code, avail_w));

                match custom {
                    Some(diagram_lines) => {
                        for line in diagram_lines {
                            let span = self.ir.text_span(&line, Style::new());
                            let mark = self.ir.line_mark();
                            self.ir.push_spans(&self.block_prefix);
                            self.ir.push_span(span);
                            self.ir.finish_line(mark, None, false);
                        }
                    }
                    None => {
                        let theme_code = self.theme.code_block;
                        let trimmed = code.trim_end_matches(['\r', '\n']);
                        let mut max_len = 0usize;
                        for raw in trimmed.split('\n') {
                            let line = raw.strip_suffix('\r').unwrap_or(raw);
                            max_len = max_len.max(line.width());
                        }
                        for raw in trimmed.split('\n') {
                            let line = raw.strip_suffix('\r').unwrap_or(raw);
                            let pad = max_len.saturating_sub(line.width());
                            let indent = self.ir.space_span(2);
                            let start = self.ir.text.len() as u32;
                            self.ir.text.push_str(line);
                            for _ in 0..pad {
                                self.ir.text.push(' ');
                            }
                            let end = self.ir.text.len() as u32;
                            let code_span = Span {
                                start,
                                end,
                                style: theme_code,
                                image_idx: None,
                            };
                            let mark = self.ir.line_mark();
                            self.ir.push_spans(&self.block_prefix);
                            self.ir.push_span(indent);
                            self.ir.push_span(code_span);
                            self.ir.finish_line(mark, None, false);
                        }
                    }
                }
                code.clear();
                self.code_buf = code;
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
                    let start = self.ir.text.len() as u32;
                    self.ir.text.push_str(" (");
                    self.ir.text.push_str(&url);
                    self.ir.text.push(')');
                    let end = self.ir.text.len() as u32;
                    let span = Span {
                        start,
                        end,
                        style,
                        image_idx: None,
                    };
                    self.push_inline_span(span);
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
                    self.fill_block_prefixes();
                    t.render(
                        &mut self.ir,
                        self.theme,
                        &self.block_prefix,
                        self.opts.width,
                        self.opts.table_overflow,
                        &mut self.table_scratch,
                    );
                    self.clear_block_after_marker();
                    self.push_blank_line_if_needed();
                }
            }
            _ => {}
        }
    }
}

fn push_u64_dec(out: &mut String, mut n: u64) {
    if n == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    out.push_str(std::str::from_utf8(&buf[i..]).unwrap());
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
    let bytes = html.as_bytes();
    let mut from = 0usize;
    let after = loop {
        let rel = find_img_tag(bytes, from)?;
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
    let alt = extract_html_attr(attrs, "alt").unwrap_or("");
    let width = extract_html_attr(attrs, "width")
        .and_then(parse_dim_token)
        .unwrap_or_default();
    let height = extract_html_attr(attrs, "height")
        .and_then(parse_dim_token)
        .unwrap_or_default();
    Some((alt.to_owned(), src.to_owned(), width, height))
}

/// Find `<img` (ASCII case-insensitive) at or after `from`, returning its
/// byte offset relative to `from`.
fn find_img_tag(bytes: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 4 <= bytes.len() {
        if bytes[i] == b'<' && bytes[i + 1..i + 4].eq_ignore_ascii_case(b"img") {
            return Some(i - from);
        }
        i += 1;
    }
    None
}

fn extract_html_attr<'a>(attrs: &'a str, target_name: &str) -> Option<&'a str> {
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
            return Some(val);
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
