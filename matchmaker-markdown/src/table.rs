//! GFM table buffering, column width budgeting, alignment, and border drawing.

use pulldown_cmark::Alignment;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    ir::{StyledLine, StyledSpan, push_merged_span, trim_trailing_space},
    renderer::TableOverflow,
    theme::{Style, Theme},
};

#[derive(Default)]
pub(crate) struct TableBuilder {
    pub(crate) alignments: Vec<Alignment>,
    pub(crate) header: Vec<Vec<StyledSpan>>,
    pub(crate) rows: Vec<Vec<Vec<StyledSpan>>>,
    pub(crate) in_header: bool,
    pub(crate) current_row: Vec<Vec<StyledSpan>>,
    pub(crate) current_cell: Vec<StyledSpan>,
}

impl TableBuilder {
    pub(crate) fn new(alignments: Vec<Alignment>) -> Self {
        Self {
            alignments,
            ..Self::default()
        }
    }

    pub(crate) fn push_cell_span(&mut self, span: StyledSpan) {
        if span.image_idx.is_some() {
            self.current_cell.push(span);
        } else {
            push_merged_span(&mut self.current_cell, &span.text, span.style);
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
        theme: &Theme,
        prefix: &[StyledSpan],
        max_width: Option<usize>,
        overflow: TableOverflow,
    ) -> Vec<StyledLine> {
        let num_cols = self
            .alignments
            .len()
            .max(self.header.len())
            .max(self.rows.iter().map(Vec::len).max().unwrap_or(0));
        if num_cols == 0 {
            return Vec::new();
        }

        let mut col_widths = vec![1usize; num_cols];
        for (c, cell) in self.header.iter().enumerate() {
            col_widths[c] = col_widths[c].max(cell_width(cell));
        }
        for row in &self.rows {
            for (c, cell) in row.iter().enumerate() {
                col_widths[c] = col_widths[c].max(cell_width(cell));
            }
        }

        let prefix_w: usize = prefix.iter().map(StyledSpan::display_width).sum();
        let effective_limit = (overflow != TableOverflow::Overflow)
            .then_some(max_width)
            .flatten();
        if let Some(limit) = effective_limit {
            let border_cols = 3 * num_cols + 1;
            let budget = limit
                .saturating_sub(prefix_w)
                .saturating_sub(border_cols)
                .max(num_cols);
            let mut total: usize = col_widths.iter().sum();
            while total > budget {
                let Some((idx, &max_c)) = col_widths.iter().enumerate().max_by_key(|&(_, w)| *w)
                else {
                    break;
                };
                if max_c <= 1 {
                    break;
                }
                col_widths[idx] -= 1;
                total -= 1;
            }
        }

        let mut out = Vec::new();
        out.push(border_line(
            prefix,
            &col_widths,
            '┌',
            '┬',
            '┐',
            theme.table_border,
        ));

        if !self.header.is_empty() {
            out.extend(render_row(
                prefix,
                &self.header,
                &col_widths,
                &self.alignments,
                theme.table_border,
                Some(theme.table_header),
                overflow,
            ));
            out.push(border_line(
                prefix,
                &col_widths,
                '├',
                '┼',
                '┤',
                theme.table_border,
            ));
        }

        for row in &self.rows {
            out.extend(render_row(
                prefix,
                row,
                &col_widths,
                &self.alignments,
                theme.table_border,
                None,
                overflow,
            ));
        }

        out.push(border_line(
            prefix,
            &col_widths,
            '└',
            '┴',
            '┘',
            theme.table_border,
        ));
        out
    }
}

fn cell_width(spans: &[StyledSpan]) -> usize {
    spans.iter().map(StyledSpan::display_width).sum()
}

fn border_line(
    prefix: &[StyledSpan],
    col_widths: &[usize],
    left: char,
    mid: char,
    right: char,
    border_style: Style,
) -> StyledLine {
    let mut s = String::new();
    s.push(left);
    for (i, &w) in col_widths.iter().enumerate() {
        for _ in 0..(w + 2) {
            s.push('─');
        }
        s.push(if i + 1 == col_widths.len() {
            right
        } else {
            mid
        });
    }
    let mut spans = prefix.to_vec();
    spans.push(StyledSpan::new(s, border_style));
    StyledLine {
        spans,
        full_image: None,
        blank: false,
    }
}

fn render_row(
    prefix: &[StyledSpan],
    row: &[Vec<StyledSpan>],
    col_widths: &[usize],
    alignments: &[Alignment],
    border_style: Style,
    base_style: Option<Style>,
    overflow: TableOverflow,
) -> Vec<StyledLine> {
    let wrapped: Vec<Vec<(Vec<StyledSpan>, usize)>> = col_widths
        .iter()
        .enumerate()
        .map(|(c, &col_w)| {
            let cell = row.get(c).map_or(&[][..], Vec::as_slice);
            match overflow {
                TableOverflow::Truncate => vec![truncate_cell(cell, col_w, base_style)],
                TableOverflow::Wrap | TableOverflow::Overflow => wrap_cell(cell, col_w, base_style),
            }
        })
        .collect();
    let row_height = wrapped.iter().map(Vec::len).max().unwrap_or(1);

    let mut out = Vec::with_capacity(row_height);
    for line_idx in 0..row_height {
        let mut spans = prefix.to_vec();
        spans.push(StyledSpan::new("│ ", border_style));

        for (c, &col_w) in col_widths.iter().enumerate() {
            let align = alignments.get(c).copied().unwrap_or(Alignment::None);
            let (cell_spans, used_w) = wrapped[c]
                .get(line_idx)
                .map_or((&[][..], 0), |(s, w)| (s.as_slice(), *w));
            let pad = col_w.saturating_sub(used_w);
            let (pad_left, pad_right) = match align {
                Alignment::Right => (pad, 0),
                Alignment::Center => (pad / 2, pad - pad / 2),
                Alignment::Left | Alignment::None => (0, pad),
            };
            if pad_left > 0 {
                spans.push(StyledSpan::new(" ".repeat(pad_left), Style::default()));
            }
            spans.extend(cell_spans.iter().cloned());
            if pad_right > 0 {
                spans.push(StyledSpan::new(" ".repeat(pad_right), Style::default()));
            }
            let sep = if c + 1 == col_widths.len() {
                " │"
            } else {
                " │ "
            };
            spans.push(StyledSpan::new(sep, border_style));
        }

        out.push(StyledLine {
            spans,
            full_image: None,
            blank: false,
        });
    }
    out
}

fn flush_cell_line(
    lines: &mut Vec<(Vec<StyledSpan>, usize)>,
    cur_spans: &mut Vec<StyledSpan>,
    cur_w: &mut usize,
) {
    trim_trailing_space(cur_spans, 0);
    let w = cell_width(cur_spans);
    lines.push((std::mem::take(cur_spans), w));
    *cur_w = 0;
}

/// Word-wrap a table cell to `max_w` display columns, hard-breaking words that
/// exceed `max_w` so table borders stay aligned. Inline image placeholders stay
/// on a single line (truncated if wider than `max_w`) so their byte range stays
/// contiguous.
fn wrap_cell(
    cell: &[StyledSpan],
    max_w: usize,
    base_style: Option<Style>,
) -> Vec<(Vec<StyledSpan>, usize)> {
    let total_w = cell_width(cell);
    if total_w <= max_w {
        let mapped = cell
            .iter()
            .map(|s| {
                let mut cloned = s.clone();
                if let Some(base) = base_style {
                    cloned.style = base.patched(cloned.style);
                }
                cloned
            })
            .collect();
        return vec![(mapped, total_w)];
    }

    let mut lines: Vec<(Vec<StyledSpan>, usize)> = Vec::new();
    let mut cur_spans: Vec<StyledSpan> = Vec::new();
    let mut cur_w = 0usize;
    let mut needs_break = false;

    for span in cell {
        let style = base_style.map_or(span.style, |b| b.patched(span.style));

        if span.image_idx.is_some() {
            let w = span.display_width();
            if w <= max_w {
                if needs_break || (!cur_spans.is_empty() && cur_w + w > max_w) {
                    flush_cell_line(&mut lines, &mut cur_spans, &mut cur_w);
                    needs_break = false;
                }
                cur_spans.push(StyledSpan {
                    text: span.text.clone(),
                    style,
                    image_idx: span.image_idx,
                });
                cur_w += w;
            } else {
                if !cur_spans.is_empty() {
                    flush_cell_line(&mut lines, &mut cur_spans, &mut cur_w);
                }
                needs_break = false;
                let budget = max_w.saturating_sub(1);
                let mut taken = String::new();
                for ch in span.text.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if cur_w + cw > budget {
                        break;
                    }
                    taken.push(ch);
                    cur_w += cw;
                }
                if !taken.is_empty() {
                    cur_spans.push(StyledSpan {
                        text: taken,
                        style,
                        image_idx: span.image_idx,
                    });
                }
                if max_w > 0 {
                    cur_spans.push(StyledSpan::new("…", base_style.unwrap_or_default()));
                    cur_w += 1;
                }
            }
            continue;
        }

        let s = span.text.as_str();
        let mut idx = 0;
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
            if is_ws {
                if cur_spans.is_empty() || needs_break {
                    continue;
                }
                if cur_w + chunk_w <= max_w {
                    push_merged_span(&mut cur_spans, chunk, style);
                    cur_w += chunk_w;
                } else {
                    needs_break = true;
                }
                continue;
            }

            if needs_break || (!cur_spans.is_empty() && cur_w + chunk_w > max_w) {
                flush_cell_line(&mut lines, &mut cur_spans, &mut cur_w);
                needs_break = false;
            }

            if cur_w + chunk_w <= max_w {
                push_merged_span(&mut cur_spans, chunk, style);
                cur_w += chunk_w;
            } else {
                let mut piece = String::new();
                for ch in chunk.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if cur_w + cw > max_w && (!piece.is_empty() || !cur_spans.is_empty()) {
                        if !piece.is_empty() {
                            push_merged_span(&mut cur_spans, &piece, style);
                            piece.clear();
                        }
                        flush_cell_line(&mut lines, &mut cur_spans, &mut cur_w);
                    }
                    piece.push(ch);
                    cur_w += cw;
                }
                if !piece.is_empty() {
                    push_merged_span(&mut cur_spans, &piece, style);
                }
            }
        }
    }

    if !cur_spans.is_empty() || lines.is_empty() {
        flush_cell_line(&mut lines, &mut cur_spans, &mut cur_w);
    }
    lines
}

fn truncate_cell(
    cell: &[StyledSpan],
    max_w: usize,
    base_style: Option<Style>,
) -> (Vec<StyledSpan>, usize) {
    let total_w = cell_width(cell);
    if total_w <= max_w {
        let mapped = cell
            .iter()
            .map(|s| {
                let mut cloned = s.clone();
                if let Some(base) = base_style {
                    cloned.style = base.patched(cloned.style);
                }
                cloned
            })
            .collect();
        return (mapped, total_w);
    }

    let budget = max_w.saturating_sub(1);
    let mut out = Vec::new();
    let mut used = 0usize;
    for s in cell {
        if used >= budget {
            break;
        }
        let mut taken = String::new();
        for ch in s.text.chars() {
            let cw = ch.width().unwrap_or(0);
            if used + cw > budget {
                break;
            }
            taken.push(ch);
            used += cw;
        }
        if !taken.is_empty() {
            let style = base_style.map_or(s.style, |b| b.patched(s.style));
            out.push(StyledSpan {
                text: taken,
                style,
                image_idx: s.image_idx,
            });
        }
    }
    if max_w > 0 {
        out.push(StyledSpan::new("…", base_style.unwrap_or_default()));
        used += 1;
    }
    (out, used)
}
