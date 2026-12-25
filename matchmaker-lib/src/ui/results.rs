use cba::_info;
use ratatui::{
    layout::Rect,
    text::Text,
    widgets::{Row, Table},
};
use std::time::Instant;
use unicode_width::UnicodeWidthStr;

use crate::{
    SSS,
    collections::HiddenColumns,
    config::{FrameSetting, HorizontalSeparator, ResultsConfig, RowConnectionStyle, Side},
    nucleo::{Status, Worker, new_snapshot},
    utils::{
        string::{fit_width, substitute_escaped},
        text::{debug_row, prefix_span},
    },
};

mod hidden;
mod render;
mod update;
mod widths;

#[derive(Debug)]
pub struct ResultsUI {
    cursor: u16,
    bottom: u32,
    pub hscroll: i32,
    pub vscroll: u8,
    cursor_disabled: bool,
    /// Option(bottom_changed)
    cursor_moved: Option<bool>,

    /// available height
    height: u16,
    /// available width
    width: u16,
    // actual column widths.
    // Note that the first width include the indentation.
    widths: Vec<u16>,

    // either empty or same len as config.hidden_columns
    width_limits: Vec<u16>,
    column_name_widths: Vec<u16>,
    active_column: usize,
    bottom_clip: u16,

    // used to compute width_limits
    // valid after calling update_preferred_widths
    // either empty or same length as non-hidden cols (v_cols)
    preferred_widths: Vec<u16>,
    // either empty or same length as non-hidden cols (v_cols)
    max_widths: Vec<u16>,
    // transient buffer for use within compute functions
    // either empty or same length as non-hidden cols (v_cols)
    widths_buffer: Vec<u16>,
    col_indices_buffer: Vec<u32>,

    pub config: ResultsConfig,
    pub reverse: bool,
    pub status: Status,

    row_cache: [Vec<(u32, Vec<Text<'static>>, Vec<u16>)>; 2],
    /// Need redraw, new preferred widths, new width limits, cache miss
    pub(crate) changed: [bool; 4],
    /// Row metadata from the most recent successful build, in the same order
    /// as the rendered rows. Each entry is `(item_idx, height)`; `u32::MAX`
    /// marks separator rows. Multi-row items push one entry per row, in the
    /// same order as their rows.
    row_data: Vec<(u32, u16)>,
    /// Height of the blank rows rendered above the content in reverse mode;
    /// `get_index_of_row` starts its walk below them.
    pad_top: u16,
    pub separator_offsets: Vec<u16>,
    pub table: Table<'static>,
    /// When the current `delay_clear_ms` hold started (`None` while results are
    /// arriving); see `update_table`.
    hold_since: Option<Instant>,
}

impl ResultsUI {
    pub fn new(config: ResultsConfig) -> Self {
        Self {
            cursor: 0,
            bottom: 0,
            hscroll: 0,
            vscroll: 0,
            bottom_clip: 0,

            height: 0, // uninitialized, so be sure to call update_dimensions
            width: 0,
            widths: Vec::new(),
            column_name_widths: Default::default(),
            active_column: 0,

            width_limits: Vec::new(),
            preferred_widths: Vec::new(),
            max_widths: Vec::new(),
            widths_buffer: Vec::new(),
            col_indices_buffer: Vec::new(),

            status: Default::default(),
            config,
            reverse: false,

            cursor_disabled: false,
            cursor_moved: None,
            changed: Default::default(),
            row_cache: [Vec::new(), Vec::new()],
            row_data: Vec::new(),
            pad_top: 0,
            separator_offsets: Vec::new(),
            table: ratatui::widgets::Table::default(),
            hold_since: None,
        }
    }

    pub fn init<T: SSS, D: 'static>(&mut self, worker: &mut Worker<T, D>) {
        // self.preferred_widths.resize(n_cols, 0);
        // self.width_limits.resize(n_cols, 0);
        self.config.hidden_columns.resize(worker.columns.len());
        self.column_name_widths = worker
            .columns
            .iter()
            .map(|col| col.name.width() as u16)
            .collect();
        self.status = new_snapshot(&mut worker.nucleo).1;
    }

    pub fn update_active_column(&mut self, col: usize) {
        self.changed[0] |= self.active_column != col;
        self.active_column = col;
    }

    pub fn disable_cursor(&mut self, disabled: bool) {
        self.cursor_disabled = disabled;
        self.changed[0] = true;
    }
    pub fn cursor_disabled(&self) -> bool {
        self.cursor_disabled
    }

    pub fn hidden_cols(&self) -> &HiddenColumns {
        &self.config.hidden_columns
    }

    pub fn set_reverse(&mut self, reverse: bool) {
        if self.reverse != reverse {
            self.reverse = reverse;
            self.set_dirty();
        }
    }

    pub fn frame(&self, preview_side: Option<Side>) -> FrameSetting {
        let base = &self.config.frame;
        let implicit_sides = base.sides.is_none() && !base.is_empty();
        let mut frame = base.resolved(self.reverse);
        if implicit_sides && let Some(side) = preview_side {
            frame.sides = Some(side.into());
        }
        if self.config.oriented_padding
            && let Some(side) = preview_side
        {
            let padding = &mut frame.padding.0;
            match side {
                Side::Left | Side::Right => {
                    padding.top = 0;
                    padding.bottom = 0;
                    if side == Side::Left {
                        std::mem::swap(&mut padding.left, &mut padding.right);
                    }
                }
                Side::Top | Side::Bottom => {
                    padding.left = 0;
                    padding.right = 0;
                    if side == Side::Bottom {
                        std::mem::swap(&mut padding.top, &mut padding.bottom);
                    }
                }
            }
        }
        frame
    }

    pub fn update_dimensions(&mut self, area: Rect, preview_side: Option<Side>) {
        let new = self.frame(preview_side).inner_of(area);
        if self.width != new.width || self.height != new.height {
            _info!("results area": area);
            if self.width != new.width {
                self.width_limits.clear();
                // The allocated buffer sums to the *previous* available
                // width; on a shrink the stale sum overshoots the new
                // one (and the skip-allocation path only expands). Drop
                // it so the next pass re-allocates at the new width.
                self.widths_buffer.clear();
            }
            if self.height != new.height {
                self.changed[0] = true;
            }
            self.width = new.width;
            self.height = new.height;
        }
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    // ------ config -------
    pub fn is_wrap(&self) -> bool {
        self.config.wrap
    }
    pub fn wrap(&mut self, wrap: bool) {
        if self.config.wrap != wrap {
            self.config.wrap = wrap;
            // self.set_dirty();
            // self.changed[1] = true;
            // todo: lowpri: not sure if the above is better
            self.invalidate_widths();
        }
    }

    // ------- NAVIGATION ---------
    fn scroll_padding(&self) -> u16 {
        self.config.scroll_padding.min(self.height / 2)
    }
    pub fn end(&self) -> u32 {
        self.status.matched_count.saturating_sub(1)
    }

    /// Index in worker snapshot of current item.
    /// Use with worker.get_nth().
    //  Equivalently, the cursor progress in the match list
    pub fn index(&self) -> u32 {
        if self.cursor_disabled {
            u32::MAX
        } else {
            self.cursor as u32 + self.bottom
        }
    }

    /// Map a y-offset from the top of the rendered results table back to the
    /// absolute nucleo item index, or `None` if `y` falls outside the
    /// populated range (e.g. in a padding/spacer row).
    pub fn get_index_of_row(&self, y: u16) -> Option<u32> {
        let mut acc: u16 = self.pad_top;
        for &(idx, h) in &self.row_data {
            if idx != u32::MAX && acc <= y && y < acc + h {
                return Some(idx);
            }
            acc += h;
        }
        None
    }

    fn set_cursor_changed(&mut self) {
        if self.cursor_moved != Some(true) {
            self.cursor_moved = Some(false);
        }
    }

    pub fn cursor_prev(&mut self) -> bool {
        self.cursor_disabled = false;
        self.reset_current_scroll();
        self.set_cursor_changed();

        if self.cursor > 0 {
            self.cursor -= 1;
        } else if self.bottom > 0 {
            self.bottom -= 1;
            self.cursor_moved = Some(true);
        } else if self.config.scroll_wrap {
            self.cursor_jump(self.end());
            return true;
        }

        false
    }

    pub fn cursor_next(&mut self) -> bool {
        self.reset_current_scroll();
        self.cursor_disabled = false;
        self.set_cursor_changed();

        if self.index() < self.end() {
            self.cursor = self.cursor.saturating_add(1);
        } else if self.config.scroll_wrap {
            self.cursor_jump(0);
            return true;
        }

        false
    }

    pub fn cursor_jump(&mut self, index: u32) {
        self.reset_current_scroll();
        self.cursor_disabled = false;
        self.set_cursor_changed();

        let end = self.end();
        let index = index.min(end);

        if index < self.bottom || index >= self.bottom + self.height as u32 {
            self.bottom = (end + 1)
                .saturating_sub(self.height as u32) // don't exceed the first item of the last self.height items
                .min(index);
            self.cursor_moved = Some(true);
        }
        self.cursor = (index - self.bottom) as u16;
        log::debug!("cursor jumped to {}: {index}, end: {end}", self.cursor);
    }

    pub fn current_scroll(&mut self, x: i8, horizontal: bool) {
        if horizontal {
            self.hscroll = if x == 0 {
                0
            } else {
                self.hscroll.saturating_add(x.into())
            };
            self.set_dirty();
        } else {
            self.vscroll = if x == 0 {
                0
            } else if x.is_negative() {
                self.vscroll.saturating_add(x.unsigned_abs())
            } else {
                self.vscroll.saturating_sub(x as u8)
            };

            self.set_dirty();

            // if !self.config.vscroll_current_only {
            //     self.set_dirty();
            // } else {
            //     let cursor_idx = self.bottom + self.cursor as u32;
            //     self.row_cache[0].retain(|(i, _, _)| *i != cursor_idx);
            //     self.row_cache[1].retain(|(i, _, _)| *i != cursor_idx);
            // }
        }
    }

    pub fn reset_current_scroll(&mut self) {
        if self.hscroll != 0 || self.vscroll != 0 {
            self.hscroll = 0;
            self.vscroll = 0;
        }
    }

    // ------- RENDERING GET/SET ------------
    pub fn indentation(&self) -> usize {
        self.config.multi_prefix.width()
    }

    /// Table column widths.
    /// Note that the indices don't correspond directly to the order of worker.columns as zero-width columns are skipped.
    pub fn widths(&self) -> &Vec<u16> {
        &self.widths
    }
    pub fn width_limits(&self) -> &Vec<u16> {
        &self.width_limits
    }

    pub fn available_width(&self) -> u16 {
        self.available_width_for_cols(self.widths.len())
    }

    pub(crate) fn available_width_for_cols(&self, visible_col_count: usize) -> u16 {
        let spacing = self.config.column_spacing.0 * (visible_col_count.saturating_sub(1) as u16);
        self.width
            .saturating_sub(self.indentation() as u16)
            .saturating_sub(spacing)
    }

    pub fn column_spacing_width(&self) -> u16 {
        self.config.column_spacing.0 * (self.widths.len().saturating_sub(1) as u16)
    }

    /// Width of the rendered table content, excluding the pane border.
    pub fn table_width(&self) -> u16 {
        if self.config.stacked_columns {
            self.width
        } else {
            self.widths.iter().sum::<u16>() + self.column_spacing_width()
        }
    }

    /// Render area for the table body within the pane's `inner` rect. In
    /// `Capped` mode this is narrowed to the table content width so the row
    /// style does not bleed across the pane; the pane border is drawn over the
    /// full rect by the caller.
    fn table_area(&self, inner: Rect) -> Rect {
        let mut area = inner;
        if matches!(self.config.row_connection, RowConnectionStyle::Capped) {
            area.width = area.width.min(self.table_width());
        }
        area
    }

    /// Mark row cache as stale: forces a render but does not recompute width limits.
    #[track_caller]
    pub fn set_dirty(&mut self) {
        if cfg!(debug_assertions) {
            let caller = std::panic::Location::caller();
            log::trace!("row_cache cleared ({}:{})", caller.file(), caller.line());
        } else {
            log::trace!("cache cleared");
        }

        // self.changed[3] = true;

        self.row_cache[0].clear();
    }

    pub fn invalidate_widths(&mut self) {
        // self.changed[2] = true;
        self.width_limits.clear();
        self.preferred_widths.clear();
        self.widths_buffer.clear();
        self.row_cache[0].clear(); // empty limits still calls get_row which is invalidated if hidden_columns changed
    }

    /// Drop the rendered table and its row metadata (row→item mapping,
    /// separators, reverse-mode padding) so the next [`Self::update_table`]
    /// paints from scratch.
    ///
    /// Use when the shown rows no longer belong to the incoming item stream
    /// (e.g. a pane switched directories): until the first match lands,
    /// `update_table` holds the previous table for `delay_clear_ms`, and that
    /// held table can neither be navigated nor trusted for row lookups.
    pub fn clear_table(&mut self) {
        self.table = Table::default();
        self.row_data.clear();
        self.separator_offsets.clear();
        self.pad_top = 0;
        self.changed[0] = true;
    }

    /// Evict cached rows for the given nucleo item ids (as from `get_nth_indexed`
    /// or `Column::new_indexed`) and force the next `update_table` to rebuild if
    /// any cached row was evicted; other rows stay cached.
    pub fn invalidate_rows(&mut self, ids: impl IntoIterator<Item = u32>) {
        let ids: Vec<u32> = ids.into_iter().collect();
        if ids.is_empty() {
            return;
        }
        let mut evicted = false;
        for cache in &mut self.row_cache {
            let before = cache.len();
            cache.retain(|(id, _, _)| !ids.contains(id));
            evicted |= cache.len() != before;
        }
        if evicted {
            self.changed[0] = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Selector, matcher::matcher, nucleo::Column};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[test]
    fn height_increase_redraws_without_clearing_row_cache() {
        let mut worker = Worker::<&'static str, ()>::new_single_column();
        let injector = worker.nucleo.injector();
        for item in ["a", "b", "c", "d", "e", "f", "g", "h"] {
            injector.push(item, |s, cols| cols[0] = (*s).into());
        }
        drop(injector);
        while worker.nucleo.tick(10).running {}

        let mut results = ResultsUI::new(ResultsConfig::default());
        results.init(&mut worker);

        let selector = Selector::new();
        let mut m = matcher();

        results.update_dimensions(Rect::new(0, 0, 40, 4), None);
        // First pass gathers preferred widths; second builds the table.
        results.update_table(&mut worker, &selector, &mut m);
        results.update_table(&mut worker, &selector, &mut m);
        assert_eq!(results.row_data.len(), 4);
        assert_eq!(results.row_cache[0].len(), 4);

        results.update_dimensions(Rect::new(0, 0, 40, 8), None);
        assert!(results.changed[0]);
        assert_eq!(results.row_cache[0].len(), 4);

        results.update_table(&mut worker, &selector, &mut m);
        assert_eq!(results.row_data.len(), 8);
    }

    #[test]
    fn invalidate_rows_evicts_only_targets_and_passes_index() {
        let calls: Arc<Mutex<HashMap<Option<u32>, usize>>> = Arc::new(Mutex::new(HashMap::new()));
        let calls_col = Arc::clone(&calls);
        let mut worker = Worker::<&'static str, ()>::new(
            [
                Column::new_indexed("item", move |s: &&'static str, _: &(), id| {
                    *calls_col.lock().unwrap().entry(id).or_insert(0) += 1;
                    Text::from(*s)
                })
                .with_raw(|s: &&'static str, _: &()| (*s).into()),
            ],
            0,
        );
        let injector = worker.nucleo.injector();
        for item in ["a", "b", "c", "d"] {
            injector.push(item, |s, cols| cols[0] = (*s).into());
        }
        drop(injector);
        while worker.nucleo.tick(10).running {}

        let mut results = ResultsUI::new(ResultsConfig::default());
        results.init(&mut worker);

        let selector = Selector::new();
        let mut m = matcher();

        results.update_dimensions(Rect::new(0, 0, 40, 4), None);
        results.update_table(&mut worker, &selector, &mut m);
        results.update_table(&mut worker, &selector, &mut m);
        assert_eq!(results.row_cache[0].len(), 4);

        let target_id = results.row_cache[0][1].0;
        let before = calls.lock().unwrap().clone();
        for (id, _, _) in &results.row_cache[0] {
            assert!(
                before.get(&Some(*id)).copied().unwrap_or(0) >= 1,
                "expected id {id} to have been formatted with Some(id)"
            );
        }

        results.invalidate_rows([target_id]);
        assert!(results.changed[0]);
        results.update_table(&mut worker, &selector, &mut m);

        let after = calls.lock().unwrap().clone();
        for (id, _, _) in &results.row_cache[0] {
            let prev = before.get(&Some(*id)).copied().unwrap_or(0);
            let curr = after.get(&Some(*id)).copied().unwrap_or(0);
            if *id == target_id {
                assert_eq!(curr, prev + 1);
            } else {
                assert_eq!(curr, prev);
            }
        }

        // Invalidating an uncached id does not dirty or re-format anything.
        let before_noop = after;
        results.invalidate_rows([9999]);
        assert!(!results.changed[0]);
        results.update_table(&mut worker, &selector, &mut m);
        assert_eq!(*calls.lock().unwrap(), before_noop);
    }

    #[test]
    fn wrapped_hidden_columns_keep_stable_widths_across_cursor_moves() {
        type RowItem = (
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
        );
        let mut worker = Worker::<RowItem, ()>::new(
            [
                Column::new("name", |r: &RowItem, _: &()| Text::from(r.0)),
                Column::new("image", |r: &RowItem, _: &()| Text::from(r.1)),
                Column::new("ports", |r: &RowItem, _: &()| Text::from(r.2)),
                Column::new("project", |r: &RowItem, _: &()| Text::from(r.3)),
                Column::new("state", |r: &RowItem, _: &()| Text::from(r.4)),
            ],
            0,
        );
        let injector = worker.nucleo.injector();
        for item in [
            (
                "systemd-pgvector-db",
                "pgvector/pgvector:pg17",
                "",
                "",
                "up",
            ),
            (
                "another-container-db",
                "postgres:16-alpine-ext",
                "",
                "",
                "up",
            ),
        ] {
            injector.push(item, |r, cols| {
                cols[0] = r.0.into();
                cols[1] = r.1.into();
                cols[2] = r.2.into();
                cols[3] = r.3.into();
                cols[4] = r.4.into();
            });
        }
        drop(injector);
        while worker.nucleo.tick(10).running {}

        let mut hidden = HiddenColumns::new_with_size(5);
        hidden.set(2);
        hidden.set(3);
        let config = ResultsConfig {
            wrap: true,
            min_width_from_cols: true,
            hidden_columns: hidden,
            ..Default::default()
        };

        let mut results = ResultsUI::new(config);
        results.init(&mut worker);
        assert_eq!(results.column_name_widths, vec![4, 5, 5, 7, 5]);

        let selector = Selector::new();
        let mut m = matcher();
        results.update_dimensions(Rect::new(0, 0, 40, 10), None);

        // Pass 1 gathers preferred widths; pass 2 allocates width_limits and builds table.
        results.update_table(&mut worker, &selector, &mut m);
        results.update_table(&mut worker, &selector, &mut m);

        let initial_limits = results.width_limits.clone();
        assert_eq!(initial_limits.len(), 5);
        assert!(initial_limits[0] > 0 && initial_limits[1] > 0 && initial_limits[4] >= 5);
        assert_eq!(initial_limits[2], 0);
        assert_eq!(initial_limits[3], 0);
        assert_eq!(results.preferred_widths.len(), 3);
        assert!(results.widths_buffer.is_empty());

        // Repeated cache-hit redraws (cursor moves) must keep widths intact.
        for _ in 0..4 {
            results.cursor_next();
            results.update_table(&mut worker, &selector, &mut m);
            assert_eq!(results.width_limits, initial_limits);
            assert_eq!(results.preferred_widths.len(), 3);
            assert!(results.widths_buffer.is_empty());

            results.cursor_prev();
            results.update_table(&mut worker, &selector, &mut m);
            assert_eq!(results.width_limits, initial_limits);
            assert_eq!(results.preferred_widths.len(), 3);
            assert!(results.widths_buffer.is_empty());
        }
    }

    #[test]
    fn wrapped_height_feedback_cycle_settles() {
        type RowItem = (&'static str, &'static str, &'static str);
        let mut worker = Worker::<RowItem, ()>::new(
            [
                Column::new("name", |r: &RowItem, _: &()| Text::from(r.0)),
                Column::new("image", |r: &RowItem, _: &()| Text::from(r.1)),
                Column::new("state", |r: &RowItem, _: &()| Text::from(r.2)),
            ],
            0,
        );
        let injector = worker.nucleo.injector();
        for item in [
            ("twelve_chars", "eighteen_chars_img", "state"),
            ("nineteen_chars_name", "twelve_chars", "state"),
            ("nineteen_chars_name", "twelve_chars", "state"),
        ] {
            injector.push(item, |r, cols| {
                cols[0] = r.0.into();
                cols[1] = r.1.into();
                cols[2] = r.2.into();
            });
        }
        drop(injector);
        while worker.nucleo.tick(10).running {}

        let config = ResultsConfig {
            wrap: true,
            min_width_from_cols: true,
            ..Default::default()
        };

        let mut results = ResultsUI::new(config);
        results.init(&mut worker);

        let selector = Selector::new();
        let mut m = matcher();
        // width = 39 => available_width = 39 - 2 (prefix) - 2 (spacing) = 35
        results.update_dimensions(Rect::new(0, 0, 39, 3), None);

        // Pass 1 gathers raw widths; Pass 2 applies width_limits and settles without cycling.
        results.update_table(&mut worker, &selector, &mut m);
        results.update_table(&mut worker, &selector, &mut m);
        assert!(
            !results.is_dirty(),
            "width recomputation should settle on pass 2 instead of spinning"
        );
        assert!(!results.width_limits.is_empty());
    }
}
