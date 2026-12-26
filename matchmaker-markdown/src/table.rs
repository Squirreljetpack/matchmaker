//! GFM table buffering, column width budgeting, alignment, and border drawing.

use std::ops::Range;

use pulldown_cmark::Alignment;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    ir::{IrBuilder, Span, push_merged_range, trim_trailing_space_range},
    renderer::TableOverflow,
    theme::{Style, Theme},
};

#[derive(Default)]
pub(crate) struct TableBuilder {
    pub(crate) alignments: Vec<Alignment>,
    pub(crate) header: Vec<Vec<Span>>,
    pub(crate) rows: Vec<Vec<Vec<Span>>>,
    pub(crate) in_header: bool,
    pub(crate) current_row: Vec<Vec<Span>>,
    pub(crate) current_cell: Vec<Span>,
}

/// Reusable buffers for table rendering across rows and tables.
#[derive(Default)]
pub(crate) struct TableScratch {
    spans: Vec<Span>,
    wrapped: Vec<Vec<(Range<usize>, usize)>>,
}

impl TableBuilder {
    pub(crate) fn new(alignments: Vec<Alignment>) -> Self {
        Self {
            alignments,
            ..Self::default()
        }
    }

    pub(crate) fn push_cell_span(&mut self, ir: &mut IrBuilder, span: Span) {
        if span.image_idx.is_some() {
            self.current_cell.push(span);
        } else {
            ir.push_merged_span(&mut self.current_cell, span.style, span.start, span.end);
        }
    }

    pub(crate) fn finish_cell(&mut self) {
        let cell = std::mem::take(&mut self.current_cell);
        self.current_row.push(cell);
    }

    pub(crate) fn finish_row(&mut self) {
        let row = std::mem::take(&mut self.current_row);
        if self.in_header {
            self.header = row;
        } else {
            self.rows.push(row);
        }
    }

    pub(crate) fn render(
        self,
        ir: &mut IrBuilder,
        theme: &Theme,
        prefix: &[Span],
        max_width: Option<usize>,
        overflow: TableOverflow,
        scratch: &mut TableScratch,
    ) {
        let num_cols = self
            .alignments
            .len()
            .max(self.header.len())
            .max(self.rows.iter().map(Vec::len).max().unwrap_or(0));
        if num_cols == 0 {
            return;
        }

        let mut col_widths = vec![1usize; num_cols];
        for (c, cell) in self.header.iter().enumerate() {
            col_widths[c] = col_widths[c].max(cell_width(cell, &ir.text));
        }
        for row in &self.rows {
            for (c, cell) in row.iter().enumerate() {
                col_widths[c] = col_widths[c].max(cell_width(cell, &ir.text));
            }
        }

        let prefix_w: usize = prefix.iter().map(|s| s.display_width(&ir.text)).sum();
        let effective_limit = (overflow != TableOverflow::Overflow)
            .then_some(max_width)
            .flatten();
        if let Some(limit) = effective_limit {
            let border_cols = 3 * num_cols + 1;
            let budget = limit
                .saturating_sub(prefix_w)
                .saturating_sub(border_cols)
                .max(num_cols);
            fit_col_widths(&mut col_widths, budget);
        }

        border_line(ir, prefix, &col_widths, '┌', '┬', '┐', theme.table_border);

        let seps = [
            ir.text_span("│ ", theme.table_border),
            ir.text_span(" │ ", theme.table_border),
            ir.text_span(" │", theme.table_border),
        ];

        if !self.header.is_empty() {
            fill_row_wrapped(
                ir,
                &self.header,
                &col_widths,
                Some(theme.table_header),
                overflow,
                scratch,
            );
            render_row(
                ir,
                prefix,
                &scratch.wrapped[..num_cols],
                &scratch.spans,
                &col_widths,
                &self.alignments,
                seps,
            );
            border_line(ir, prefix, &col_widths, '├', '┼', '┤', theme.table_border);
        }

        for row in &self.rows {
            fill_row_wrapped(ir, row, &col_widths, None, overflow, scratch);
            render_row(
                ir,
                prefix,
                &scratch.wrapped[..num_cols],
                &scratch.spans,
                &col_widths,
                &self.alignments,
                seps,
            );
        }

        border_line(ir, prefix, &col_widths, '└', '┴', '┘', theme.table_border);
    }
}

fn fit_col_widths(col_widths: &mut [usize], budget: usize) {
    let mut total: usize = col_widths.iter().sum();
    while total > budget {
        let Some((idx, &max_c)) = col_widths.iter().enumerate().max_by_key(|&(_, w)| *w) else {
            break;
        };
        if max_c <= 1 {
            break;
        }
        col_widths[idx] -= 1;
        total -= 1;
    }
}

fn cell_width(spans: &[Span], arena: &str) -> usize {
    spans.iter().map(|s| s.display_width(arena)).sum()
}

fn border_line(
    ir: &mut IrBuilder,
    prefix: &[Span],
    col_widths: &[usize],
    left: char,
    mid: char,
    right: char,
    border_style: Style,
) {
    let start = ir.text.len() as u32;
    ir.text.push(left);
    for (i, &w) in col_widths.iter().enumerate() {
        for _ in 0..(w + 2) {
            ir.text.push('─');
        }
        ir.text.push(if i + 1 == col_widths.len() {
            right
        } else {
            mid
        });
    }
    let end = ir.text.len() as u32;
    let mark = ir.line_mark();
    ir.push_spans(prefix);
    ir.push_span(Span {
        start,
        end,
        style: border_style,
        image_idx: None,
    });
    ir.finish_line(mark, None, false);
}

#[allow(clippy::too_many_arguments)]
fn fill_row_wrapped(
    ir: &mut IrBuilder,
    row: &[Vec<Span>],
    col_widths: &[usize],
    base_style: Option<Style>,
    overflow: TableOverflow,
    scratch: &mut TableScratch,
) {
    let TableScratch { spans, wrapped } = scratch;
    spans.clear();
    while wrapped.len() < col_widths.len() {
        wrapped.push(Vec::new());
    }
    for cell_lines in wrapped.iter_mut().take(col_widths.len()) {
        cell_lines.clear();
    }
    for (c, &col_w) in col_widths.iter().enumerate() {
        let cell = row.get(c).map_or(&[][..], Vec::as_slice);
        match overflow {
            TableOverflow::Truncate => {
                let start = spans.len();
                let used_w = truncate_cell_into(ir, cell, col_w, base_style, spans);
                wrapped[c].push((start..spans.len(), used_w));
            }
            TableOverflow::Wrap | TableOverflow::Overflow => {
                wrap_cell_into(ir, cell, col_w, base_style, &mut wrapped[c], spans);
            }
        }
    }
}

fn render_row(
    ir: &mut IrBuilder,
    prefix: &[Span],
    wrapped: &[Vec<(Range<usize>, usize)>],
    cell_spans: &[Span],
    col_widths: &[usize],
    alignments: &[Alignment],
    seps: [Span; 3],
) {
    let row_height = wrapped.iter().map(Vec::len).max().unwrap_or(1);
    for line_idx in 0..row_height {
        let mark = ir.line_mark();
        ir.push_spans(prefix);
        ir.push_span(seps[0]);

        for (c, &col_w) in col_widths.iter().enumerate() {
            let align = alignments.get(c).copied().unwrap_or(Alignment::None);
            let (line_spans, used_w) = wrapped[c]
                .get(line_idx)
                .map_or((&[][..], 0), |(range, w)| (&cell_spans[range.clone()], *w));
            let pad = col_w.saturating_sub(used_w);
            let (pad_left, pad_right) = match align {
                Alignment::Right => (pad, 0),
                Alignment::Center => (pad / 2, pad - pad / 2),
                Alignment::Left | Alignment::None => (0, pad),
            };
            if pad_left > 0 {
                let pad = ir.space_span(pad_left);
                ir.push_span(pad);
            }
            ir.push_spans(line_spans);
            if pad_right > 0 {
                let pad = ir.space_span(pad_right);
                ir.push_span(pad);
            }
            let sep = if c + 1 == col_widths.len() {
                seps[2]
            } else {
                seps[1]
            };
            ir.push_span(sep);
        }

        ir.finish_line(mark, None, false);
    }
}

fn flush_cell_line(
    ir: &mut IrBuilder,
    spans: &mut Vec<Span>,
    line_start: &mut usize,
    lines: &mut Vec<(Range<usize>, usize)>,
    cur_w: &mut usize,
) {
    trim_trailing_space_range(spans, &ir.text, *line_start);
    let w = cell_width(&spans[*line_start..], &ir.text);
    lines.push((*line_start..spans.len(), w));
    *line_start = spans.len();
    *cur_w = 0;
}

/// Word-wrap a table cell to `max_w` display columns, hard-breaking words that
/// exceed `max_w` so table borders stay aligned. Inline image placeholders stay
/// on a single line (truncated if wider than `max_w`) so their byte range stays
/// contiguous.
fn wrap_cell_into(
    ir: &mut IrBuilder,
    cell: &[Span],
    max_w: usize,
    base_style: Option<Style>,
    lines: &mut Vec<(Range<usize>, usize)>,
    spans: &mut Vec<Span>,
) {
    let total_w = cell_width(cell, &ir.text);
    if total_w <= max_w {
        let start = spans.len();
        for s in cell {
            let mut span = *s;
            if let Some(base) = base_style {
                span.style = base.patched(span.style);
            }
            spans.push(span);
        }
        lines.push((start..spans.len(), total_w));
        return;
    }

    let mut line_start = spans.len();
    let mut cur_w = 0usize;
    let mut needs_break = false;

    for span in cell {
        let style = base_style.map_or(span.style, |b| b.patched(span.style));

        if span.image_idx.is_some() {
            let w = span.display_width(&ir.text);
            if w <= max_w {
                if needs_break || (spans.len() > line_start && cur_w + w > max_w) {
                    flush_cell_line(ir, spans, &mut line_start, lines, &mut cur_w);
                    needs_break = false;
                }
                spans.push(Span {
                    start: span.start,
                    end: span.end,
                    style,
                    image_idx: span.image_idx,
                });
                cur_w += w;
            } else {
                if spans.len() > line_start {
                    flush_cell_line(ir, spans, &mut line_start, lines, &mut cur_w);
                }
                needs_break = false;
                let budget = max_w.saturating_sub(1);
                let taken_len = {
                    let text = span.text(&ir.text);
                    let mut len = 0usize;
                    for ch in text.chars() {
                        let cw = ch.width().unwrap_or(0);
                        if cur_w + cw > budget {
                            break;
                        }
                        len += ch.len_utf8();
                        cur_w += cw;
                    }
                    len
                };
                if taken_len > 0 {
                    spans.push(Span {
                        start: span.start,
                        end: span.start + taken_len as u32,
                        style,
                        image_idx: span.image_idx,
                    });
                }
                if max_w > 0 {
                    let ellipsis = ir.ellipsis_span(base_style.unwrap_or_default());
                    spans.push(ellipsis);
                    cur_w += 1;
                }
            }
            continue;
        }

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

            if is_ws {
                if spans.len() == line_start || needs_break {
                    continue;
                }
                if cur_w + chunk_w <= max_w {
                    push_merged_range(
                        spans,
                        line_start,
                        &mut ir.text,
                        style,
                        chunk_start,
                        chunk_end,
                    );
                    cur_w += chunk_w;
                } else {
                    needs_break = true;
                }
                continue;
            }

            if needs_break || (spans.len() > line_start && cur_w + chunk_w > max_w) {
                flush_cell_line(ir, spans, &mut line_start, lines, &mut cur_w);
                needs_break = false;
            }

            if cur_w + chunk_w <= max_w {
                push_merged_range(
                    spans,
                    line_start,
                    &mut ir.text,
                    style,
                    chunk_start,
                    chunk_end,
                );
                cur_w += chunk_w;
            } else {
                let mut piece_start = chunk_start;
                let chunk_end = chunk_end as usize;
                let mut pos = chunk_start as usize;
                while pos < chunk_end {
                    let (ch_len, cw) = {
                        let ch = ir.text[pos..].chars().next().unwrap();
                        (ch.len_utf8(), ch.width().unwrap_or(0))
                    };
                    if cur_w + cw > max_w
                        && ((piece_start as usize) < pos || spans.len() > line_start)
                    {
                        if (piece_start as usize) < pos {
                            push_merged_range(
                                spans,
                                line_start,
                                &mut ir.text,
                                style,
                                piece_start,
                                pos as u32,
                            );
                        }
                        flush_cell_line(ir, spans, &mut line_start, lines, &mut cur_w);
                        piece_start = pos as u32;
                    }
                    cur_w += cw;
                    pos += ch_len;
                }
                if (piece_start as usize) < chunk_end {
                    push_merged_range(
                        spans,
                        line_start,
                        &mut ir.text,
                        style,
                        piece_start,
                        chunk_end as u32,
                    );
                }
            }
        }
    }

    if spans.len() > line_start || lines.is_empty() {
        flush_cell_line(ir, spans, &mut line_start, lines, &mut cur_w);
    }
}

fn truncate_cell_into(
    ir: &mut IrBuilder,
    cell: &[Span],
    max_w: usize,
    base_style: Option<Style>,
    out: &mut Vec<Span>,
) -> usize {
    let total_w = cell_width(cell, &ir.text);
    if total_w <= max_w {
        for s in cell {
            let mut span = *s;
            if let Some(base) = base_style {
                span.style = base.patched(span.style);
            }
            out.push(span);
        }
        return total_w;
    }

    let budget = max_w.saturating_sub(1);
    let mut used = 0usize;
    for s in cell {
        if used >= budget {
            break;
        }
        let taken_len = {
            let text = s.text(&ir.text);
            let mut len = 0usize;
            for ch in text.chars() {
                let cw = ch.width().unwrap_or(0);
                if used + cw > budget {
                    break;
                }
                len += ch.len_utf8();
                used += cw;
            }
            len
        };
        if taken_len > 0 {
            let style = base_style.map_or(s.style, |b| b.patched(s.style));
            out.push(Span {
                start: s.start,
                end: s.start + taken_len as u32,
                style,
                image_idx: s.image_idx,
            });
        }
    }
    if max_w > 0 {
        let ellipsis = ir.ellipsis_span(base_style.unwrap_or_default());
        out.push(ellipsis);
        used += 1;
    }
    used
}
