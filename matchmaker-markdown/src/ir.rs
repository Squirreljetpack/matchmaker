//! Intermediate styled-line representation and wrapping/serialization helpers.

use unicode_width::UnicodeWidthStr;

use crate::{RenderedDocument, RenderedImage, theme::Style};

/// A styled text fragment inside a [`StyledLine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StyledSpan {
    pub(crate) text: String,
    pub(crate) style: Style,
    pub(crate) image_idx: Option<usize>,
}

impl StyledSpan {
    pub(crate) fn new(text: impl Into<String>, style: Style) -> Self {
        Self {
            text: text.into(),
            style,
            image_idx: None,
        }
    }

    pub(crate) fn image(text: impl Into<String>, style: Style, image_idx: usize) -> Self {
        Self {
            text: text.into(),
            style,
            image_idx: Some(image_idx),
        }
    }

    pub(crate) fn display_width(&self) -> usize {
        self.text.width()
    }
}

/// A single output line made of styled spans.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct StyledLine {
    pub(crate) spans: Vec<StyledSpan>,
    pub(crate) full_image: Option<usize>,
    /// True for block-separation lines that carry only container prefixes.
    pub(crate) blank: bool,
}

/// Complete intermediate rendered document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentIr {
    pub(crate) lines: Vec<StyledLine>,
    pub(crate) images: Vec<RenderedImage>,
}

impl DocumentIr {
    /// Serialize the IR into an ANSI string while populating exact UTF-8 byte
    /// ranges and line indices on every [`RenderedImage`].
    #[must_use]
    pub fn into_rendered(mut self) -> RenderedDocument {
        let mut ansi = String::new();
        let mut placed = vec![false; self.images.len()];
        for (line_idx, line) in self.lines.iter().enumerate() {
            let line_start = ansi.len();
            for span in &line.spans {
                if span.image_idx.is_none() && span.text.is_empty() {
                    continue;
                }
                let span_start = ansi.len();
                if !span.style.is_empty() {
                    span.style.write_sgr(&mut ansi);
                }
                ansi.push_str(&span.text);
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

    /// Convert directly to `ratatui::text::Text<'static>` without ANSI parsing.
    #[cfg(feature = "ratatui")]
    #[must_use]
    pub fn to_ratatui_text(&self) -> ratatui::text::Text<'static> {
        use ratatui::text::{Line, Span, Text};

        let lines = self
            .lines
            .iter()
            .map(|line| {
                let spans: Vec<Span<'static>> = line
                    .spans
                    .iter()
                    .map(|s| Span::styled(s.text.clone(), s.style.to_ratatui()))
                    .collect();
                Line::from(spans)
            })
            .collect::<Vec<_>>();
        Text::from(lines)
    }
}

/// Word-wrap `spans` to `max_width` display columns, prepending `first_prefix`
/// on the first emitted line and `cont_prefix` on subsequent wrapped lines.
pub(crate) fn wrap_spans(
    spans: &[StyledSpan],
    first_prefix: &[StyledSpan],
    cont_prefix: &[StyledSpan],
    max_width: Option<usize>,
) -> Vec<StyledLine> {
    let Some(limit) = max_width.filter(|&w| w > 0) else {
        let mut out_spans = first_prefix.to_vec();
        out_spans.extend(spans.iter().cloned());
        return vec![StyledLine {
            spans: out_spans,
            full_image: None,
            blank: false,
        }];
    };

    let cont_prefix_w: usize = cont_prefix.iter().map(StyledSpan::display_width).sum();
    let mut lines = Vec::new();
    let mut cur_spans = first_prefix.to_vec();
    let mut cur_w: usize = cur_spans.iter().map(StyledSpan::display_width).sum();
    let mut has_content = false;

    for span in spans {
        // Never split an inline image placeholder across lines.
        if span.image_idx.is_some() {
            let w = span.display_width();
            if has_content && cur_w + w > limit {
                trim_trailing_space(
                    &mut cur_spans,
                    first_prefix_len(&lines, first_prefix.len(), cont_prefix.len()),
                );
                lines.push(StyledLine {
                    spans: cur_spans,
                    full_image: None,
                    blank: false,
                });
                cur_spans = cont_prefix.to_vec();
                cur_w = cont_prefix_w;
            }
            cur_spans.push(span.clone());
            cur_w += w;
            has_content = true;
            continue;
        }

        // Tokenize into alternating whitespace / non-whitespace chunks.
        let mut idx = 0;
        let s = span.text.as_str();
        while idx < s.len() {
            let rest = &s[idx..];
            let is_ws = rest.chars().next().is_some_and(char::is_whitespace);
            let len = rest
                .char_indices()
                .find(|&(_, c)| c.is_whitespace() != is_ws)
                .map_or(rest.len(), |(pos, _)| pos);
            let chunk = &rest[..len];
            idx += len;

            let chunk_w = chunk.width();
            let pfx_len = first_prefix_len(&lines, first_prefix.len(), cont_prefix.len());
            if is_ws && !has_content {
                continue;
            }
            if !is_ws && has_content && cur_w + chunk_w > limit {
                trim_trailing_space(&mut cur_spans, pfx_len);
                lines.push(StyledLine {
                    spans: cur_spans,
                    full_image: None,
                    blank: false,
                });
                cur_spans = cont_prefix.to_vec();
                cur_w = cont_prefix_w;
                has_content = false;
            }

            let cur_pfx_len = first_prefix_len(&lines, first_prefix.len(), cont_prefix.len());
            push_content_span(&mut cur_spans, cur_pfx_len, chunk, span.style);
            cur_w += chunk_w;
            if !is_ws {
                has_content = true;
            }
        }
    }

    trim_trailing_space(
        &mut cur_spans,
        first_prefix_len(&lines, first_prefix.len(), cont_prefix.len()),
    );
    lines.push(StyledLine {
        spans: cur_spans,
        full_image: None,
        blank: false,
    });
    lines
}

const fn first_prefix_len(lines: &[StyledLine], first_len: usize, cont_len: usize) -> usize {
    if lines.is_empty() {
        first_len
    } else {
        cont_len
    }
}

/// Drop trailing whitespace from text spans after index `min_len`, removing
/// spans that empty out without touching prefix spans.
pub(crate) fn trim_trailing_space(spans: &mut Vec<StyledSpan>, min_len: usize) {
    while spans.len() > min_len {
        let Some(last) = spans.last_mut() else {
            return;
        };
        if last.image_idx.is_some() {
            return;
        }
        let trimmed = last.text.trim_end();
        if trimmed.len() == last.text.len() {
            return;
        }
        last.text.truncate(trimmed.len());
        if last.text.is_empty() {
            spans.pop();
        } else {
            return;
        }
    }
}

pub(crate) fn push_content_span(
    spans: &mut Vec<StyledSpan>,
    prefix_len: usize,
    text: &str,
    style: Style,
) {
    if text.is_empty() {
        return;
    }
    if spans.len() > prefix_len
        && let Some(last) = spans.last_mut()
        && last.image_idx.is_none()
        && last.style == style
    {
        last.text.push_str(text);
    } else {
        spans.push(StyledSpan::new(text, style));
    }
}

pub(crate) fn push_merged_span(spans: &mut Vec<StyledSpan>, text: &str, style: Style) {
    push_content_span(spans, 0, text, style);
}
