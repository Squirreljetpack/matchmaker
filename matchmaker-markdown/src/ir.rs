//! Intermediate styled-line representation and wrapping/serialization helpers.

use unicode_width::UnicodeWidthStr;

use crate::{RenderedDocument, RenderedImage, theme::Style};

/// A styled text fragment referencing a byte range inside [`DocumentIr::text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) start: u32,
    pub(crate) end: u32,
    pub(crate) style: Style,
    pub(crate) image_idx: Option<usize>,
}

impl Span {
    pub(crate) fn text<'a>(&self, arena: &'a str) -> &'a str {
        &arena[self.start as usize..self.end as usize]
    }

    pub(crate) fn display_width(&self, arena: &str) -> usize {
        self.text(arena).width()
    }
}

/// A single output line made of a range of [`Span`]s in [`DocumentIr::spans`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) spans: std::ops::Range<u32>,
    pub(crate) full_image: Option<usize>,
    /// True for block-separation lines that carry only container prefixes.
    pub(crate) blank: bool,
}

/// Complete intermediate rendered document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentIr {
    pub(crate) text: String,
    pub(crate) spans: Vec<Span>,
    pub(crate) lines: Vec<Line>,
    pub(crate) images: Vec<RenderedImage>,
}

impl DocumentIr {
    /// Serialize the IR into an ANSI string while populating exact UTF-8 byte
    /// ranges and line indices on every [`RenderedImage`].
    #[must_use]
    pub fn into_rendered(mut self) -> RenderedDocument {
        let mut ansi =
            String::with_capacity(self.text.len() + self.spans.len() * 16 + self.lines.len());
        let mut placed = vec![false; self.images.len()];
        for (line_idx, line) in self.lines.iter().enumerate() {
            let line_start = ansi.len();
            let line_spans = &self.spans[line.spans.start as usize..line.spans.end as usize];
            for span in line_spans {
                if span.image_idx.is_none() && span.start == span.end {
                    continue;
                }
                let span_start = ansi.len();
                if !span.style.is_empty() {
                    span.style.write_sgr(&mut ansi);
                }
                ansi.push_str(span.text(&self.text));
                if !span.style.is_empty() {
                    ansi.push_str("\x1b[0m");
                }
                if line.full_image.is_none()
                    && let Some(img_idx) = span.image_idx
                    && let Some(img) = self.images.get_mut(img_idx)
                {
                    img.byte_range = span_start..ansi.len();
                    img.line_index = line_idx;
                    placed[img_idx] = true;
                }
            }
            if let Some(img_idx) = line.full_image
                && let Some(img) = self.images.get_mut(img_idx)
            {
                img.byte_range = line_start..ansi.len();
                img.line_index = line_idx;
                placed[img_idx] = true;
            }
            ansi.push('\n');
        }

        let mut iter = placed.into_iter();
        self.images.retain(|_| iter.next().unwrap_or(false));

        RenderedDocument {
            ansi,
            images: self.images,
        }
    }

    /// Convert directly to `ratatui::text::Text<'_>` without ANSI parsing.
    #[cfg(feature = "ratatui")]
    #[must_use]
    pub fn to_ratatui_text(&self) -> ratatui::text::Text<'_> {
        use ratatui::text::{Line as RatLine, Span as RatSpan, Text};

        let arena = self.text.as_str();
        let lines = self
            .lines
            .iter()
            .map(|line| {
                let spans: Vec<RatSpan<'_>> = self.spans
                    [line.spans.start as usize..line.spans.end as usize]
                    .iter()
                    .map(|s| RatSpan::styled(s.text(arena), s.style.to_ratatui()))
                    .collect();
                RatLine::from(spans)
            })
            .collect::<Vec<_>>();
        Text::from(lines)
    }
}

/// Append-only arena + span/line builder used while rendering.
pub(crate) struct IrBuilder {
    pub(crate) text: String,
    pub(crate) spans: Vec<Span>,
    pub(crate) lines: Vec<Line>,
    pub(crate) images: Vec<RenderedImage>,
    spaces_start: u32,
    spaces_len: u32,
    table_seps: Option<[Span; 3]>,
    ellipsis: Option<(u32, u32)>,
}

impl IrBuilder {
    pub(crate) fn new() -> Self {
        Self {
            text: String::new(),
            spans: Vec::new(),
            lines: Vec::new(),
            images: Vec::new(),
            spaces_start: 0,
            spaces_len: 0,
            table_seps: None,
            ellipsis: None,
        }
    }

    pub(crate) fn into_document(self) -> DocumentIr {
        DocumentIr {
            text: self.text,
            spans: self.spans,
            lines: self.lines,
            images: self.images,
        }
    }

    pub(crate) fn add_text(&mut self, s: &str) -> (u32, u32) {
        let start = self.text.len() as u32;
        self.text.push_str(s);
        (start, self.text.len() as u32)
    }

    pub(crate) fn text_span(&mut self, s: &str, style: Style) -> Span {
        let (start, end) = self.add_text(s);
        Span {
            start,
            end,
            style,
            image_idx: None,
        }
    }

    /// Return a default-styled span referencing a shared run of spaces.
    pub(crate) fn space_span(&mut self, width: usize) -> Span {
        if width > self.spaces_len as usize {
            let new_len = width.max((self.spaces_len as usize).saturating_mul(2));
            let at_tail = self.spaces_len > 0
                && self.spaces_start + self.spaces_len == self.text.len() as u32;
            if at_tail {
                let delta = new_len - self.spaces_len as usize;
                self.text.reserve(delta);
                for _ in 0..delta {
                    self.text.push(' ');
                }
                self.spaces_len = new_len as u32;
            } else {
                let start = self.text.len() as u32;
                self.text.reserve(new_len);
                for _ in 0..new_len {
                    self.text.push(' ');
                }
                self.spaces_start = start;
                self.spaces_len = new_len as u32;
            }
        }
        Span {
            start: self.spaces_start,
            end: self.spaces_start + width as u32,
            style: Style::default(),
            image_idx: None,
        }
    }

    pub(crate) fn ellipsis_span(&mut self, style: Style) -> Span {
        let (start, end) = match self.ellipsis {
            Some(range) => range,
            None => {
                let range = self.add_text("…");
                self.ellipsis = Some(range);
                range
            }
        };
        Span {
            start,
            end,
            style,
            image_idx: None,
        }
    }

    pub(crate) fn table_separators(&mut self, style: Style) -> [Span; 3] {
        if let Some(seps) = self.table_seps {
            return seps;
        }
        let left = self.text_span("│ ", style);
        let mid = self.text_span(" │ ", style);
        let right = self.text_span(" │", style);
        let seps = [left, mid, right];
        self.table_seps = Some(seps);
        seps
    }

    pub(crate) fn line_mark(&self) -> usize {
        self.spans.len()
    }

    pub(crate) fn push_span(&mut self, span: Span) {
        self.spans.push(span);
    }

    pub(crate) fn push_spans(&mut self, spans: &[Span]) {
        self.spans.extend_from_slice(spans);
    }

    pub(crate) fn finish_line(&mut self, mark: usize, full_image: Option<usize>, blank: bool) {
        let end = self.spans.len() as u32;
        self.lines.push(Line {
            spans: mark as u32..end,
            full_image,
            blank,
        });
    }

    pub(crate) fn push_merged_content(
        &mut self,
        min_len: usize,
        style: Style,
        start: u32,
        end: u32,
    ) {
        push_merged_range(&mut self.spans, min_len, &mut self.text, style, start, end);
    }

    pub(crate) fn push_merged_span(
        &mut self,
        out: &mut Vec<Span>,
        style: Style,
        start: u32,
        end: u32,
    ) {
        push_merged_range(out, 0, &mut self.text, style, start, end);
    }

    pub(crate) fn trim_line(&mut self, min_len: usize) {
        trim_trailing_space_range(&mut self.spans, &self.text, min_len);
    }
}

/// Copy an existing arena range to the tail, returning its new range.
fn copy_range_to_tail(text: &mut String, start: u32, end: u32) -> (u32, u32) {
    let len = (end - start) as usize;
    let dst_start = text.len();
    if len == 0 {
        return (dst_start as u32, dst_start as u32);
    }
    text.reserve(len);
    // SAFETY: `start..end` is a valid UTF-8 slice of `text`, and the
    // destination is the tail of the same valid buffer, so the copied bytes
    // keep the string valid UTF-8.
    unsafe {
        let vec = text.as_mut_vec();
        let ptr = vec.as_mut_ptr();
        std::ptr::copy_nonoverlapping(ptr.add(start as usize), ptr.add(dst_start), len);
        vec.set_len(dst_start + len);
    }
    (dst_start as u32, (dst_start + len) as u32)
}

/// Merge `start..end` into `last`; extend in place when contiguous, otherwise
/// materialize the concatenation at the arena tail.
fn merge_range(text: &mut String, mut last: Span, start: u32, end: u32) -> Span {
    if last.end == start {
        last.end = end;
    } else if last.end as usize == text.len() {
        let (_, new_end) = copy_range_to_tail(text, start, end);
        last.end = new_end;
    } else {
        let (new_start, _) = copy_range_to_tail(text, last.start, last.end);
        let (_, new_end) = copy_range_to_tail(text, start, end);
        last.start = new_start;
        last.end = new_end;
    }
    last
}

fn push_merged_range(
    spans: &mut Vec<Span>,
    min_len: usize,
    text: &mut String,
    style: Style,
    start: u32,
    end: u32,
) {
    if start == end {
        return;
    }
    if spans.len() > min_len
        && let Some(last) = spans.last_mut()
        && last.image_idx.is_none()
        && last.style == style
    {
        *last = merge_range(text, *last, start, end);
    } else {
        spans.push(Span {
            start,
            end,
            style,
            image_idx: None,
        });
    }
}

/// Drop trailing whitespace from spans after index `min_len`, removing spans
/// that empty out without touching prefix spans.
pub(crate) fn trim_trailing_space_range(spans: &mut Vec<Span>, text: &str, min_len: usize) {
    while spans.len() > min_len {
        let Some(last) = spans.last_mut() else {
            return;
        };
        if last.image_idx.is_some() {
            return;
        }
        let len = (last.end - last.start) as usize;
        let trimmed_len = last.text(text).trim_end().len();
        if trimmed_len == len {
            return;
        }
        last.end = last.start + trimmed_len as u32;
        if last.start == last.end {
            spans.pop();
        } else {
            return;
        }
    }
}

/// Word-wrap `spans` to `max_width` display columns, prepending `first_prefix`
/// on the first emitted line and `cont_prefix` on subsequent wrapped lines,
/// appending resulting lines directly to `ir`.
pub(crate) fn wrap_spans(
    ir: &mut IrBuilder,
    spans: &[Span],
    first_prefix: &[Span],
    cont_prefix: &[Span],
    max_width: Option<usize>,
) {
    let Some(limit) = max_width.filter(|&w| w > 0) else {
        let mark = ir.line_mark();
        ir.push_spans(first_prefix);
        ir.push_spans(spans);
        ir.finish_line(mark, None, false);
        return;
    };

    let cont_prefix_w: usize = cont_prefix.iter().map(|s| s.display_width(&ir.text)).sum();
    let first_prefix_w: usize = first_prefix.iter().map(|s| s.display_width(&ir.text)).sum();

    let mut mark = ir.line_mark();
    ir.push_spans(first_prefix);
    let mut cur_prefix_len = first_prefix.len();
    let mut cur_w = first_prefix_w;
    let mut has_content = false;

    for span in spans {
        // Never split an inline image placeholder across lines.
        if span.image_idx.is_some() {
            let w = span.display_width(&ir.text);
            if has_content && cur_w + w > limit {
                ir.trim_line(mark + cur_prefix_len);
                ir.finish_line(mark, None, false);
                mark = ir.line_mark();
                ir.push_spans(cont_prefix);
                cur_prefix_len = cont_prefix.len();
                cur_w = cont_prefix_w;
            }
            ir.push_span(*span);
            cur_w += w;
            has_content = true;
            continue;
        }

        // Tokenize into alternating whitespace / non-whitespace chunks.
        let span_start = span.start as usize;
        let span_end = span.end as usize;
        let mut idx = span_start;
        while idx < span_end {
            let (is_ws, len, chunk_w) = {
                let rest = &ir.text[idx..span_end];
                let is_ws = rest.chars().next().is_some_and(char::is_whitespace);
                let len = rest
                    .char_indices()
                    .find(|&(_, c)| c.is_whitespace() != is_ws)
                    .map_or(rest.len(), |(pos, _)| pos);
                (is_ws, len, rest[..len].width())
            };
            let chunk_start = idx as u32;
            let chunk_end = (idx + len) as u32;
            idx += len;

            if is_ws && !has_content {
                continue;
            }
            if !is_ws && has_content && cur_w + chunk_w > limit {
                ir.trim_line(mark + cur_prefix_len);
                ir.finish_line(mark, None, false);
                mark = ir.line_mark();
                ir.push_spans(cont_prefix);
                cur_prefix_len = cont_prefix.len();
                cur_w = cont_prefix_w;
                has_content = false;
            }

            ir.push_merged_content(mark + cur_prefix_len, span.style, chunk_start, chunk_end);
            cur_w += chunk_w;
            if !is_ws {
                has_content = true;
            }
        }
    }

    ir.trim_line(mark + cur_prefix_len);
    ir.finish_line(mark, None, false);
}
