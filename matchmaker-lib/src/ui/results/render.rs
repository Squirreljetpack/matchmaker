use cba::_info;
use ratatui::text::{Line, Span};

use super::*;
use crate::{
    SSS, Selector,
    collections::HiddenColumns,
    config::AutoscrollSettings,
    nucleo::{Style, Text, Worker, render_item::render_cell},
    ui::{Frame, Rect, ResultsUI},
    utils::text::{truncation_indicator, wrap_text_static},
};

/// Renders a single item into styled table cells.
///
/// Formats, highlights, wraps, clips, and scrolls the visible columns of a matched
/// nucleo item, producing one `Text` cell per visible column.
///
/// ## Parameters
///
/// ### Item
/// - `item`: Matched item to render.
/// - `snapshot`: Nucleo snapshot containing match information.
/// - `columns`: Column definitions.
///
/// ### Layout
/// - `width_limits`: Maximum width for each column. A width of `0` hides that column.
///   Columns beyond `width_limits.len()` are treated as having unlimited width.
/// - `max_height`: Maximum lines per cell (`0` = unlimited).
/// - `hidden_cols`: Explicit visibility mask for columns.
/// - `stacked`: Whether columns should be rendered vertically instead of side-by-side.
///
/// ### Rendering
/// - `wrap`: Whether text exceeding a width limit should wrap.
/// - `highlight_style`: Style applied to matched query characters.
/// - `autoscroll`: Horizontal autoscroll configuration.
/// - `hscroll_offset`: Manual horizontal scroll offset.
/// - `vscroll_offset`: Number of rendered lines to skip from the top.
///
/// ### Scratch buffers
/// - `matcher`: Matcher used to compute highlight indices.
/// - `col_indices_buffer`: Temporary buffer reused for match indices.
///
/// ### Statistics
/// - `raw_widths`: Receives the unwrapped widths of visible columns.
/// - `max_widths`: Updated with the maximum rendered width seen for each column.
///
/// ## Mutations
///
/// - `matcher` is mutated while computing match indices.
/// - `col_indices_buffer` is cleared and reused as scratch space.
/// - `raw_widths` is appended with raw column widths.
/// - `max_widths` is updated with rendered column widths.
///
/// ## Returns
///
/// - `None` if the item does not exist.
/// - `Some((cells, data))`, where:
///   - `cells` contains one rendered cell per visible column.
///   - `cells` may be empty if vertical scrolling removes every visible line.
///   - `data` is a reference to the item's underlying data.
///
/// ## Guarantees
///
/// - `cells` is either empty or contains exactly one entry for every visible column.
/// - Cells preserve the order of visible columns.
/// - Every cell has been formatted, highlighted, and wrapped or clipped as requested.
///
/// ## Caller responsibilities
///
/// - Refresh the snapshot before calling.
/// - Decide whether to display empty rows.
/// - Apply row-level styling (selection, cursor, connection modes).
/// - Assemble rendered rows into the final table.
pub fn render_row<T: SSS, D>(
    item: &nucleo::Item<T>,
    id: Option<u32>,
    worker: &Worker<T, D>,

    width_limits: &[u16],
    hidden_cols: &HiddenColumns,
    stacked: bool,
    max_height: usize,

    wrap: bool,
    highlight_style: Style,
    autoscroll: AutoscrollSettings,
    hscroll_offset: i32,
    vscroll_offset: usize,

    matcher: &mut nucleo::Matcher,
    col_indices_buffer: &mut Vec<u32>,

    mut width_callback: impl FnMut(usize, usize), // col, width
) -> Vec<Text<'static>> {
    // Section 2: Vertical scroll offset line skipping and max height truncation
    // For each column, format the text and apply vertical scrolling:
    // - `to_skip` tracks how many lines to skip from the top (vscroll_offset)
    // - `skip` tracks whether any visible lines remain after scrolling
    // - Columns where width_limits[i] == 0 are hidden entirely
    // - Columns where i >= width_limits.len() are rendered with no width constraint
    let mut to_skip = vscroll_offset;
    let mut skip = true; // assume no visible lines until proven otherwise
    let mut row_candidates = vec![];
    let columns = &worker.columns;
    let d = worker.column_ctx(item.data);

    for (i, c) in columns.iter().enumerate() {
        if hidden_cols.contains(i) {
            continue;
        }

        let mut t = c.format_indexed(item.data, &d, id);
        let w = t.width();
        width_callback(i, w);
        if width_limits.get(i) == Some(&0) {
            continue;
        }

        if stacked {
            // In stacked mode, columns are rendered vertically one after another.
            // Skip entire columns until we've consumed the vscroll_offset.
            if to_skip >= t.height() {
                to_skip -= t.height();
                t.lines.clear(); // column is entirely scrolled away
            } else {
                skip = false; // found visible content
                t.lines.drain(..to_skip); // skip partial lines in this column
                to_skip = 0;
                // Apply max_height truncation if configured
                if max_height > 0 && t.height() > max_height {
                    t.lines.truncate(max_height);
                    if let Some(last_line) = t.lines.last_mut() {
                        last_line.spans.push(truncation_indicator());
                    }
                }
            }
        } else {
            // In normal mode, all columns are rendered side-by-side.
            // Apply vscroll_offset to skip lines from the top of each column.
            if t.height() > to_skip {
                skip = false; // found visible content
                t.lines.drain(..to_skip);

                // Apply max_height truncation if configured
                if max_height > 0 && t.height() > max_height {
                    t.lines.truncate(max_height);
                    if let Some(last_line) = t.lines.last_mut() {
                        last_line.spans.push(truncation_indicator());
                    }
                }
            } else {
                t.lines.clear();
            }
        }
        row_candidates.push(t);
    }

    // If skip is true, no visible lines were found after applying vscroll.
    // Return an empty cells vector so the caller can decide whether to show
    // an empty row (if config.show_skipped) or skip entirely.
    if skip {
        return vec![];
    }

    // Section 3: Cell rendering, match highlighting, wrapping, and width collection
    // For each visible column, apply match highlighting, wrapping, and horizontal scrolling.
    //
    // Width limits:
    // - Columns where width_limits[i] != 0 use that width limit
    // - Columns where i >= width_limits.len() use u16::MAX (no wrapping)
    // - The width limit controls wrapping and/or clipping behavior

    // Determine which columns are visible, their width limits, and their
    // matcher pattern index. Patterns are indexed by filter-column ordinal.
    let mut visible_cols = vec![];
    let mut filter_idx = 0;
    for (i, column) in columns.iter().enumerate() {
        let pattern_idx = filter_idx;
        if column.filter() {
            filter_idx += 1;
        }
        if hidden_cols.contains(i) {
            continue;
        }
        if i < width_limits.len() {
            if width_limits[i] != 0 {
                visible_cols.push((i, width_limits[i], pattern_idx));
            }
        } else {
            // Columns beyond width_limits are rendered with no constraint
            visible_cols.push((i, u16::MAX, pattern_idx));
        }
    }

    let row: Vec<Text<'static>> = row_candidates
        .into_iter()
        .zip(visible_cols.iter())
        .map(|(cell, &(col_idx, width_limit, pattern_idx))| {
            let column = &columns[col_idx];

            // Apply rendering based on column type and settings
            let cell = if column.should_highlight(item.data, &d) {
                // Filterable columns get match highlighting
                let pattern = worker.nucleo.pattern.column_pattern(pattern_idx);
                let (t, _) = render_cell(
                    cell,
                    pattern,
                    matcher,
                    highlight_style,
                    wrap,
                    width_limit,
                    col_indices_buffer,
                    autoscroll,
                    hscroll_offset,
                );
                t
            } else {
                // Non-filtering columns and cells that opted out of
                // highlighting only need hscroll + wrapping.
                let max_width = if wrap { width_limit } else { u16::MAX };
                let (cell, _) = wrap_text_static(&cell, max_width, hscroll_offset);
                cell
            };
            if col_idx == 0 {
                _info!("new row col": &cell; "limit" : width_limit);
            }

            cell
        })
        .collect();

    row
}

impl ResultsUI {
    /// Formats, styles, and prefixes the row cells for a single item, then pushes to flat_rows.
    ///
    /// ### Parameters:
    /// - `max_height`: If provided, truncates the row to this height. Uses `!self.reverse()` to truncate from the appropriate end.
    /// - `rows`: Rows are pushed directly here
    ///
    /// ### Requires:
    ///   self.width_limits are updated.
    ///
    /// ### Returns:
    /// - `Some(height)` if rows were successfully pushed (height is the total height added)
    ///   OR if width_limits is empty
    /// - `None` if the item couldn't be rendered
    pub(super) fn get_row<T: SSS, D: 'static>(
        &mut self,
        idx: u32,
        matcher: &mut nucleo::Matcher,
        worker: &Worker<T, D>,
        // post_render styling options
        selector: &Selector,
        is_current: bool,
        (max_h, from_end): (u16, bool), // from_end
        // pre-reverse this item's rows and row_data entries so a whole-buffer
        // `reverse` keeps both in build order
        flip_chunk: bool,
        // output
        rows: &mut Vec<Row<'static>>,
        row_data: Option<&mut Vec<(u32, u16)>>,
    ) -> Option<(u16, bool)> {
        let vscroll_offset = self.vscroll_to_skip(is_current);
        let stacked = self.config.stacked_columns;
        let (id, item) = worker.get_nth_indexed_item(idx)?;

        // check cache: move hit from row_cache[0] into row_cache[1] to avoid double-cloning
        // and skip allocating row_widths on cache hits.
        let cached_texts = if id != u32::MAX
            && let Some(pos) = self.row_cache[0].iter().position(|(x, _, _)| *x == id)
        {
            let entry = self.row_cache[0].swap_remove(pos);
            self.row_cache[1].push(entry);
            Some(&self.row_cache[1].last().unwrap().1)
        } else if id != u32::MAX
            && let Some(entry) = self.row_cache[1].iter().find(|(x, _, _)| *x == id)
        {
            Some(&entry.1)
        } else {
            None
        };

        let texts = if let Some(cached) = cached_texts {
            if self.needs_new_width_limits() {
                let height = texts_height(cached, stacked);
                if let Some(rd) = row_data {
                    rd.push((idx, height));
                }
                return Some((height, height > max_h));
            }
            cached.clone()
        } else {
            self.changed[3] = true;
            let mut row_widths = vec![0u16; self.vcols()];
            let mut non_hidden_idx = 0;
            let width_callback = |_: usize, w: usize| {
                if non_hidden_idx < row_widths.len() {
                    row_widths[non_hidden_idx] = w as u16;
                    non_hidden_idx += 1;
                }
            };
            let texts = render_row(
                &item,
                (id != u32::MAX).then_some(id),
                worker,
                &self.width_limits,
                &self.config.hidden_columns,
                stacked,
                self.config.max_height,
                self.config.wrap,
                self.config.match_style.into(),
                self.config.autoscroll,
                self.hscroll,
                vscroll_offset,
                matcher,
                &mut self.col_indices_buffer,
                width_callback,
            );

            debug_row(&texts);

            if texts.is_empty() {
                if self.config.show_skipped {
                    rows.push(Row::default().height(1));
                    match row_data {
                        Some(rd) => rd.push((idx, 1)),
                        None => self.row_data.push((idx, 1)),
                    }
                    return Some((1, false));
                } else {
                    return None;
                }
            }

            if self.needs_new_width_limits() {
                let height = texts_height(&texts, stacked);
                if id != u32::MAX {
                    self.row_cache[1].push((id, texts, row_widths));
                }
                if let Some(rd) = row_data {
                    rd.push((idx, height));
                }
                return Some((height, height > max_h));
            }

            if id != u32::MAX {
                self.row_cache[1].push((id, texts.clone(), row_widths));
            }

            texts
        };

        let mut truncated = false;

        let is_selected = selector.contains(&id);
        let prefix = if is_selected {
            self.config.multi_prefix.clone()
        } else {
            self.default_prefix((idx - self.bottom) as usize, id)
        };
        let mut row_texts = vec![];

        for (i, (col_idx, mut col)) in self
            .config
            .hidden_columns
            .iter()
            .filter_map(|(i, h)| (!h && self.width_limits[i] > 0).then_some(i))
            .zip(texts)
            .enumerate()
        {
            if i == 0 || stacked {
                prefix_span(
                    &mut col,
                    prefix.clone(),
                    self.config.prefix_style,
                    self.config.prefix_inactive_style,
                    is_current,
                );
            }

            let col = style_text(col, self.active_column == col_idx, is_current, &self.config);
            row_texts.push(col);
        }

        if !stacked && self.config.right_align_last && row_texts.len() > 1 {
            row_texts.last_mut().unwrap().alignment = Some(ratatui::layout::Alignment::Right);
        }

        // Determine row-level styling based on connection style and current row state
        let row_style = match (is_current, self.config.row_connection) {
            (true, RowConnectionStyle::Capped) => self
                .config
                .inactive_current_style
                .into_style_no_submodifiers(),
            (false, RowConnectionStyle::Capped) => {
                self.config.inactive_style.into_style_no_submodifiers()
            }
            (true, RowConnectionStyle::Full) => self.config.current_style.into(),
            _ => Style::default(),
        };

        if !stacked {
            let max_lines = row_texts
                .iter()
                .map(|text| text.height())
                .max()
                .unwrap_or(0);

            if max_lines > max_h as usize {
                if from_end && self.config.uniformly_truncate_columns {
                    for text in &mut row_texts {
                        let current_height = text.height();
                        if current_height < max_lines {
                            let padding_needed = max_lines - current_height;

                            text.lines.extend(std::iter::repeat_n(
                                ratatui::text::Line::default(),
                                padding_needed,
                            ));
                        }
                    }
                }

                for text in &mut row_texts {
                    truncated |= crate::utils::text::take_lines(text, max_h, from_end);
                    _info!(text; max_h);
                }
            }

            // Non-stacked mode: single row with all cells
            let height = row_texts
                .iter()
                .map(|t| t.height() as u16)
                .max()
                .unwrap_or_default();

            // debug_row(&row_texts);

            rows.push(Row::new(row_texts).height(height).style(row_style));
            match row_data {
                Some(rd) => rd.push((idx, height)),
                None => self.row_data.push((idx, height)),
            }
            Some((height, truncated))
        } else {
            // Stacked mode: split into multiple rows, one per cell
            let mut total_height = 0u16;
            let mut entries: Vec<(u32, u16)> = Vec::with_capacity(row_texts.len());
            let rows_start = rows.len();
            for mut cell in row_texts {
                truncated |= crate::utils::text::take_lines(
                    &mut cell,
                    max_h.saturating_sub(total_height),
                    from_end,
                );

                let h = cell.height() as u16;
                rows.push(Row::new(vec![cell]).height(h).style(row_style));
                entries.push((idx, h));
                total_height += h;
                if truncated {
                    break;
                }
            }
            if flip_chunk {
                rows[rows_start..].reverse();
                entries.reverse();
            }
            match row_data {
                Some(rd) => rd.extend(entries),
                None => self.row_data.extend(entries),
            }
            Some((total_height, truncated))
        }
    }
}

// helpers
impl ResultsUI {
    pub(super) fn default_prefix(&self, i: usize, id: u32) -> String {
        let substituted = substitute_escaped(
            &self.config.default_prefix,
            &[
                ('d', &(i + 1).to_string()),                        // cursor index
                ('i', &(i + 1 + self.bottom as usize).to_string()), // table index
                ('r', &id.to_string()),                             // absolute index
            ],
        );

        fit_width(&substituted, self.indentation())
    }

    pub(super) fn hr(&self) -> bool {
        !matches!(self.config.separator, HorizontalSeparator::None)
    }

    /// Draws the results pane: the border and row separators span the full
    /// pane, while only the table body is narrowed to the table content width
    /// in `Capped` mode so the row style does not bleed across the pane.
    pub fn render(&self, frame: &mut Frame, area: Rect, reverse: bool, preview_side: Option<Side>) {
        let effective = self.frame(reverse, preview_side);
        frame.render_widget(effective.as_static_block(), area);

        let inner = effective.inner_of(area);
        frame.render_widget(&self.table, self.table_area(inner));

        if let Some(separator) = self.separator_line() {
            for &offset in &self.separator_offsets {
                if offset < inner.height {
                    let row_area = Rect::new(inner.x, inner.y + offset, inner.width, 1);
                    frame.render_widget(separator.clone(), row_area);
                }
            }
        }
    }

    fn separator_line(&self) -> Option<Line<'static>> {
        if !self.hr() {
            return None;
        }

        let unit = self.config.separator.as_str();
        let line = unit.repeat(self.width as usize);

        // let mut style: ratatui::style::Style =
        //     if matches!(self.config.row_connection, RowConnectionStyle::Full) {
        //         self.config.style.into()
        //     } else {
        //         ratatui::style::Style::default()
        //     };
        // style = style.patch(self.config.separator_style);

        Some(Line::from(Span::styled(line, self.config.separator_style)))
    }

    pub(super) fn vscroll_to_skip(&self, is_current: bool) -> usize {
        if !self.config.vscroll_current_only || is_current {
            self.vscroll as usize
        } else {
            0
        }
    }
}
fn style_text<'a>(
    mut t: ratatui::text::Text<'a>,
    is_active_col: bool,
    is_current_row: bool,
    config: &ResultsConfig,
) -> ratatui::text::Text<'a> {
    match config.row_connection {
        RowConnectionStyle::Disjoint => {
            if is_active_col {
                t = t.patch_style(if is_current_row {
                    config.current_style
                } else {
                    config.style
                });
            } else {
                t = t.patch_style(if is_current_row {
                    config.inactive_current_style
                } else {
                    config.inactive_style
                });
            }
        }
        RowConnectionStyle::Capped => {
            if is_active_col {
                t = t.patch_style(if is_current_row {
                    config.current_style
                } else {
                    config.style
                });
            }
        }
        RowConnectionStyle::Full => {}
    }
    t
}

/// Computes the rendered row height from column cells before row assembly.
fn texts_height(texts: &[Text<'static>], stacked: bool) -> u16 {
    if stacked {
        texts.iter().map(|t| t.height() as u16).sum()
    } else {
        texts
            .iter()
            .map(|t| t.height() as u16)
            .max()
            .unwrap_or_default()
    }
}
