// Original code from https://github.com/helix-editor/helix (MPL 2.0)
// Modified by Squirreljetpack, 2025

use super::Text;
use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    ops::Deref,
    sync::{
        Arc,
        atomic::{self, AtomicU32},
    },
};

use super::{injector::WorkerInjector, query::PickerQuery};
use crate::{
    SSS,
    config::{MatcherConfig, StringOrInt},
};

type ColumnFormatFn<T, D> = Box<dyn for<'a> Fn(&'a T, &'a D) -> Text<'a> + Send + Sync>;
type ColumnIndexedFormatFn<T, D> =
    Box<dyn for<'a> Fn(&'a T, &'a D, Option<u32>) -> Text<'a> + Send + Sync>;
type ColumnRawFn<T, D> = Box<dyn for<'a> Fn(&'a T, &'a D) -> Cow<'a, str> + Send + Sync>;
type ColumnHighlightFn<T, D> = fn(&T, &D) -> bool;

enum ColumnFormat<T, D> {
    Plain(ColumnFormatFn<T, D>),
    Indexed(ColumnIndexedFormatFn<T, D>),
}

fn never<T, D>(_: &T, _: &D) -> bool {
    false
}

/// Where the column context (`D`) comes from.
pub enum ColumnData<T, D> {
    /// One context shared by every item, replaced per populate with
    /// [`Worker::set_data`].
    Shared(Arc<D>),
    /// Derived from the item itself, at injection and at render time.
    PerItem {
        raw: Arc<dyn Fn(&T) -> Option<D> + Send + Sync>,
        text: Arc<dyn Fn(&T) -> D + Send + Sync>,
    },
}

/// The context passed to a column function: borrowed from [`ColumnData::Shared`],
/// or owned when derived per item.
pub enum ColumnCtx<'a, D> {
    Borrowed(&'a D),
    Owned(D),
}

impl<D> Deref for ColumnCtx<'_, D> {
    type Target = D;

    fn deref(&self) -> &D {
        match self {
            Self::Borrowed(d) => d,
            Self::Owned(d) => d,
        }
    }
}

impl<T, D> ColumnData<T, D> {
    /// The context for `item` during injection, or `None` to drop the item.
    pub fn raw(&self, item: &T) -> Option<ColumnCtx<'_, D>> {
        match self {
            Self::Shared(d) => Some(ColumnCtx::Borrowed(d)),
            Self::PerItem { raw, .. } => raw(item).map(ColumnCtx::Owned),
        }
    }

    /// The context for `item` during rendering.
    pub fn text(&self, item: &T) -> ColumnCtx<'_, D> {
        match self {
            Self::Shared(d) => ColumnCtx::Borrowed(d),
            Self::PerItem { text, .. } => ColumnCtx::Owned(text(item)),
        }
    }
}

impl<T, D> Clone for ColumnData<T, D> {
    fn clone(&self) -> Self {
        match self {
            Self::Shared(d) => Self::Shared(Arc::clone(d)),
            Self::PerItem { raw, text } => Self::PerItem {
                raw: Arc::clone(raw),
                text: Arc::clone(text),
            },
        }
    }
}

pub struct Column<T, D = ()> {
    pub name: Arc<str>,
    format: ColumnFormat<T, D>,
    pub(super) raw: Option<ColumnRawFn<T, D>>,
    /// Whether the column should be passed to nucleo for matching and filtering.
    pub(super) filter: bool,
    /// Optional per-item suppression of highlighting.
    pub(super) highlight: Option<ColumnHighlightFn<T, D>>,
}

impl<T, D> Column<T, D> {
    pub fn new_boxed(name: impl Into<Arc<str>>, format: ColumnFormatFn<T, D>) -> Self {
        Self {
            name: name.into(),
            format: ColumnFormat::Plain(format),
            filter: true,
            raw: None,
            highlight: None,
        }
    }

    pub fn new<F>(name: impl Into<Arc<str>>, f: F) -> Self
    where
        F: for<'a> Fn(&'a T, &'a D) -> Text<'a> + SSS,
    {
        Self::new_boxed(name, Box::new(f))
    }

    /// Like [`Self::new`], but the formatter also receives the item's stable
    /// nucleo index (`None` when the caller has no index, e.g. `format`).
    pub fn new_indexed<F>(name: impl Into<Arc<str>>, f: F) -> Self
    where
        F: for<'a> Fn(&'a T, &'a D, Option<u32>) -> Text<'a> + SSS,
    {
        Self {
            name: name.into(),
            format: ColumnFormat::Indexed(Box::new(f)),
            filter: true,
            raw: None,
            highlight: None,
        }
    }

    pub fn with_raw<F>(mut self, f: F) -> Self
    where
        F: for<'a> Fn(&'a T, &'a D) -> Cow<'a, str> + SSS,
    {
        self.raw = Some(Box::new(f));
        self
    }

    /// Disable filtering.
    pub fn without_filtering(mut self) -> Self {
        self.filter = false;
        self
    }

    /// Suppress highlighting for items whose formatted cell is not the text
    /// that was matched.
    pub fn highlight_if(mut self, f: ColumnHighlightFn<T, D>) -> Self {
        self.highlight = Some(f);
        self
    }

    /// Disable highlighting for this column.
    pub fn without_highlighting(mut self) -> Self {
        self.highlight = Some(never::<T, D>);
        self
    }

    pub fn should_highlight(&self, item: &T, d: &D) -> bool {
        self.filter && self.highlight.is_none_or(|f| f(item, d))
    }

    pub fn filter(&self) -> bool {
        self.filter
    }

    pub fn format<'a>(&self, item: &'a T, d: &'a D) -> Text<'a> {
        self.format_indexed(item, d, None)
    }

    /// Format this column's cell, passing indexed formatters the given stable
    /// nucleo item index (see [`Worker::get_nth_indexed`]).
    pub fn format_indexed<'a>(&self, item: &'a T, d: &'a D, id: Option<u32>) -> Text<'a> {
        match &self.format {
            ColumnFormat::Plain(f) => f(item, d),
            ColumnFormat::Indexed(f) => f(item, d, id),
        }
    }

    /// Match/filter text. The renderer highlights the formatted cell, so this
    /// may differ from [`Self::format`] when the displayed text is decorated.
    pub fn raw<'a>(&self, item: &'a T, d: &'a D) -> Cow<'a, str> {
        if let Some(r) = &self.raw {
            (r)(item, d)
        } else {
            Cow::Owned(self.format(item, d).to_string())
        }
    }
}

/// Worker: can instantiate, push, and get results. A view into computation.
///
/// Additionally, the worker can affect the computation via find and restart.
pub struct Worker<T, D = ()>
where
    T: SSS,
{
    /// The inner `Nucleo` fuzzy matcher.
    pub nucleo: nucleo::Nucleo<T>,
    /// The last pattern that was matched against.
    pub query: PickerQuery,
    /// A pre-allocated buffer used to collect match indices when fetching the results
    /// from the matcher. This avoids having to re-allocate on each pass.
    pub col_indices_buffer: Vec<u32>,
    pub columns: Arc<[Column<T, D>]>,
    /// The context handed to every column function; replaced per populate with
    /// [`Self::set_data`]. See [`ColumnData`].
    pub data: ColumnData<T, D>,

    // Background tasks which push to the injector check their version matches this or exit
    pub(super) version: Arc<AtomicU32>,
    // pub settings: WorkerSettings,
    column_options: Vec<ColumnOptions>,
    case_matching: nucleo::pattern::CaseMatching,
    normalization: nucleo::pattern::Normalization,
    match_hidden: bool,
    hidden_mask: u64,
}

// #[derive(Debug, Default)]
// pub struct WorkerSettings {
//     pub stable: bool,
// }

bitflags! {
    #[derive(Default, Copy, Clone, Debug, Serialize, Deserialize, PartialEq)]
    pub struct ColumnOptions: u8 {
        const Optional = 1 << 0;
        const OrUseDefault = 1 << 2;
    }
}

impl<T> Worker<T, ()>
where
    T: SSS,
{
    /// Column names must be distinct!
    ///
    /// The only context is `()`. Use [`Worker::new_with_data`] when the worker
    /// needs a custom `D`, or [`Worker::new_with_preprocessors`] when the
    /// context is derived from each item.
    pub fn new(columns: impl IntoIterator<Item = Column<T, ()>>, default_column: usize) -> Self {
        Self::new_with_data(columns, default_column, ())
    }
}

impl<T, D> Worker<T, D>
where
    T: SSS,
{
    /// Column names must be distinct!
    ///
    /// Every column function receives `data` as its context, shared by all
    /// items. Replace it per populate with [`Worker::set_data`]; injectors
    /// created before the replacement keep the old context.
    pub fn new_with_data(
        columns: impl IntoIterator<Item = Column<T, D>>,
        default_column: usize,
        data: D,
    ) -> Self {
        Self::build(columns, default_column, ColumnData::Shared(Arc::new(data)))
    }

    /// Column names must be distinct!
    ///
    /// The context is preprocessed from each item, once for injection
    /// (`raw_preprocessor`) and once for rendering (`text_preprocessor`).
    pub fn new_with_preprocessors(
        columns: impl IntoIterator<Item = Column<T, D>>,
        default_column: usize,
        raw_preprocessor: Arc<dyn Fn(&T) -> Option<D> + Send + Sync>,
        text_preprocessor: Arc<dyn Fn(&T) -> D + Send + Sync>,
    ) -> Self {
        Self::build(
            columns,
            default_column,
            ColumnData::PerItem {
                raw: raw_preprocessor,
                text: text_preprocessor,
            },
        )
    }

    fn build(
        columns: impl IntoIterator<Item = Column<T, D>>,
        default_column: usize,
        data: ColumnData<T, D>,
    ) -> Self {
        let columns: Arc<[_]> = columns.into_iter().collect();
        // Nucleo requires at least one matcher column; a config that ignores every
        // column then simply matches everything.
        let matcher_columns = columns.iter().filter(|col| col.filter).count().max(1) as u32;

        let inner = nucleo::Nucleo::new(
            nucleo::Config::DEFAULT,
            Arc::new(|| {}),
            None,
            matcher_columns,
        );

        Self {
            nucleo: inner,
            col_indices_buffer: Vec::with_capacity(128),
            query: PickerQuery::new(
                columns.iter().map(|col| (col.name.clone(), col.filter)),
                default_column,
            ),
            column_options: vec![ColumnOptions::default(); columns.len()],
            case_matching: nucleo::pattern::CaseMatching::Smart,
            normalization: nucleo::pattern::Normalization::Smart,
            match_hidden: false,
            hidden_mask: 0,
            columns,
            data,
            version: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Replaces the shared column context; injectors created afterwards carry
    /// it, earlier ones keep the previous context.
    pub fn set_data(&mut self, data: D) {
        self.data = ColumnData::Shared(Arc::new(data));
    }

    /// The column context for `item` during rendering.
    pub fn column_ctx(&self, item: &T) -> ColumnCtx<'_, D> {
        self.data.text(item)
    }

    /// Applies the matching config to the worker and its per-thread matchers.
    ///
    /// The config is cloned into every rayon thread's matcher via
    /// `nucleo::Nucleo::update_backend`, so it takes effect on the next match.
    pub fn set_config(&mut self, config: impl Into<MatcherConfig>) {
        let config = config.into();
        self.case_matching = config.case_matching;
        self.normalization = if config.normalize {
            nucleo::pattern::Normalization::Smart
        } else {
            nucleo::pattern::Normalization::Never
        };
        self.match_hidden = config.match_hidden;
        self.nucleo.update_backend(config.into());
    }

    pub fn set_column_options(&mut self, index: usize, options: ColumnOptions) {
        if options.contains(ColumnOptions::Optional)
            && let Some(filter_index) = self.filter_index(index)
        {
            self.nucleo
                .pattern
                .configure_column(filter_index, nucleo::pattern::Variant::Optional)
        }

        self.column_options[index] = options
    }

    /// Nucleo's column index for `index`, or `None` when that column does not
    /// take part in matching.
    fn filter_index(&self, index: usize) -> Option<usize> {
        self.columns
            .get(index)?
            .filter
            .then(|| self.columns[..index].iter().filter(|c| c.filter).count())
    }

    /// Returns the index of the column with the given name. An empty name
    /// resolves to the primary column. Returns `None` when no column has
    /// that name.
    pub fn get_column_index(&self, column: &str) -> Option<usize> {
        if column.is_empty() {
            return Some(self.query.primary_column_index());
        }
        self.columns.iter().position(|c| c.name.as_ref() == column)
    }

    pub fn reverse_items(&mut self, reverse_items: bool) {
        self.nucleo.reverse_items(reverse_items);
    }

    pub fn injector(&self) -> WorkerInjector<T, D> {
        WorkerInjector {
            inner: self.nucleo.injector(),
            columns: self.columns.clone(),
            data: self.data.clone(),
            version: self.version.load(atomic::Ordering::Relaxed),
            picker_version: self.version.clone(),
        }
    }

    pub fn find(&mut self, line: &str) {
        self.find_with_hidden_mask(line, self.hidden_mask);
    }

    pub fn find_with_hidden(&mut self, line: &str, hidden: &crate::collections::HiddenColumns) {
        self.find_with_hidden_mask(line, hidden.bits());
    }

    fn find_with_hidden_mask(&mut self, line: &str, next_hidden: u64) {
        let prev_hidden = self.hidden_mask;
        self.hidden_mask = next_hidden;
        let old_query = self.query.parse(line);
        // Nucleo indexes its columns by filter ordinal, while `column_options` is
        // indexed by column: keep both in view so an ignored column does not
        // shift the options of the columns that follow it.
        let mut filter_idx = 0;
        for (column_idx, column) in self.columns.iter().enumerate() {
            if !column.filter {
                continue;
            }
            let i = filter_idx;
            filter_idx += 1;
            let options = self
                .column_options
                .get(column_idx)
                .copied()
                .unwrap_or_default();
            let bit = if column_idx < 64 {
                1u64 << column_idx
            } else {
                0
            };
            let is_hidden = !self.match_hidden && (next_hidden & bit) != 0;
            let was_hidden = !self.match_hidden && (prev_hidden & bit) != 0;

            let pattern = if is_hidden {
                ""
            } else {
                self.query
                    .get(&column.name)
                    .map(|s| &**s)
                    .unwrap_or_else(|| {
                        options
                            .contains(ColumnOptions::OrUseDefault)
                            .then(|| self.query.primary_column_query())
                            .flatten()
                            .unwrap_or_default()
                    })
            };

            let old_pattern = if was_hidden {
                ""
            } else {
                old_query
                    .get(&column.name)
                    .map(|s| &**s)
                    .unwrap_or_else(|| {
                        options
                            .contains(ColumnOptions::OrUseDefault)
                            .then(|| {
                                let name = self.query.primary_column_name()?;
                                old_query.get(name).map(|s| &**s)
                            })
                            .flatten()
                            .unwrap_or_default()
                    })
            };

            // Fastlane: most columns will remain unchanged after each edit.
            if pattern == old_pattern {
                continue;
            }

            let is_append = !was_hidden && !is_hidden && pattern.starts_with(old_pattern);

            self.nucleo.pattern.reparse(
                i,
                pattern,
                self.case_matching,
                self.normalization,
                is_append,
            );
        }
    }

    // --------- UTILS
    /// matched item count, total item count
    pub fn counts(&self) -> (u32, u32) {
        let snapshot = self.nucleo.snapshot();
        (snapshot.matched_item_count(), snapshot.item_count())
    }

    pub fn set_stability(&mut self, threshold: u32) {
        self.nucleo.set_stability(threshold);
        self.nucleo.resort();
    }

    pub fn get_stability(&self) -> u32 {
        self.nucleo.get_stability()
    }

    /// Prefer [`crate::ui::PickerUI::restart`]
    pub fn restart(&mut self, clear_snapshot: bool) {
        self.version.fetch_add(1, atomic::Ordering::Release);
        self.nucleo.restart(clear_snapshot);
    }

    // ------------------------- GETTERS ---------------------
    pub fn get_nth(&self, n: u32) -> Option<&T> {
        self.nucleo
            .snapshot()
            .get_matched_item(n)
            .map(|item| item.data)
    }

    pub fn get_by_idx(&self, idx: u32) -> Option<&T> {
        self.nucleo.snapshot().get_item(idx).map(|item| item.data)
    }

    pub fn matched_results(&self) -> impl ExactSizeIterator<Item = &T> + DoubleEndedIterator + '_ {
        let snapshot = self.nucleo.snapshot();
        snapshot.matched_items(..).map(|item| item.data)
    }

    pub fn matched_indices(
        &self,
    ) -> impl ExactSizeIterator<Item = u32> + DoubleEndedIterator + Clone + '_ {
        let snapshot = self.nucleo.snapshot();
        snapshot.matches().iter().map(|m| m.idx)
    }

    /// Return the nucleo index and a reference to the data of the n-th matched item, if any.
    ///
    /// The returned `u32` is the stable nucleo item index (see [`nucleo::Match::idx`]).
    /// Callers can use this as a key into [`crate::Selector`] or as a row-cache key.
    pub fn get_nth_indexed(&self, n: u32) -> Option<(u32, &T)> {
        let snapshot = self.nucleo.snapshot();
        let m = snapshot.matches().get(n as usize)?;
        let idx = m.idx;
        // SAFETY: `idx` is taken from a match in the snapshot we just took, so it
        // points to an initialized item in that snapshot.
        let item = unsafe { snapshot.get_item_unchecked(idx) };
        Some((idx, item.data))
    }

    pub(crate) fn get_nth_indexed_item(&self, n: u32) -> Option<(u32, nucleo::Item<'_, T>)> {
        let snapshot = self.nucleo.snapshot();
        let m = snapshot.matches().get(n as usize)?;
        let idx = m.idx;
        // SAFETY: `idx` is taken from a match in the snapshot we just took, so it
        // points to an initialized item in that snapshot.
        let item = unsafe { snapshot.get_item_unchecked(idx) };
        Some((idx, item))
    }

    pub fn exact_column_match(&mut self, column: &str) -> Option<&T> {
        let (i, col) = self
            .columns
            .iter()
            .enumerate()
            .find(|(_, c)| column == &*c.name)?;

        if !self.match_hidden && i < 64 && (self.hidden_mask & (1u64 << i)) != 0 {
            return None;
        }

        let query = self.query.get(column).map(|s| &**s).or_else(|| {
            self.column_options[i]
                .contains(ColumnOptions::OrUseDefault)
                .then(|| self.query.primary_column_query())
                .flatten()
        })?;

        let snapshot = self.nucleo.snapshot();
        snapshot.matched_items(..).find_map(|item| {
            let d = self.data.raw(item.data)?;
            let content = col.raw(item.data, &d);
            if content == query {
                Some(item.data)
            } else {
                None
            }
        })
    }

    // ----------- COLUMN ACCESSORS --------------

    pub fn format_with<'a>(&'a self, item: &'a T, col: &StringOrInt) -> Option<Cow<'a, str>> {
        let col_val = match col {
            StringOrInt::String(s) => self.columns.iter().find(|c| &*c.name == s.as_str())?,
            StringOrInt::Int(idx) => self.columns.get(*idx)?,
        };
        let d = self.data.raw(item)?;
        Some(col_val.raw(item, &d).into_owned().into())
    }
}

impl<T: SSS, D> Drop for Worker<T, D> {
    fn drop(&mut self) {
        self.version.fetch_add(1, atomic::Ordering::Release);
    }
}

#[derive(Debug, Default, Clone)]
pub struct Status {
    pub item_count: u32,
    pub matched_count: u32,
    pub running: bool,
    pub changed: bool,
}

/// Do not create new snapshots
pub fn new_snapshot<T: Sync + Send + 'static>(
    nucleo: &mut nucleo::Nucleo<T>,
) -> (&nucleo::Snapshot<T>, Status) {
    let nucleo::Status {
        changed,
        mut running,
    } = nucleo.tick(10);
    let snapshot = nucleo.snapshot();
    running |= nucleo.active_injectors() > 0;

    (
        snapshot,
        Status {
            item_count: snapshot.item_count(),
            matched_count: snapshot.matched_item_count(),
            running,
            changed,
        },
    )
}

#[derive(Debug, thiserror::Error)]
pub enum WorkerError {
    #[error("the matcher injector has been shut down")]
    InjectorShutdown,
    #[error("{0}")]
    Custom(&'static str),
}

#[cfg(test)]
mod tests {
    use super::super::injector::Injector;
    use super::*;
    use nucleo::frizbee;

    #[test]
    fn test_worker_backend_frizbee() {
        let mut worker = Worker::<String>::new_single_column();
        worker.set_config(nucleo::MatcherBackend::Frizbee(frizbee::Config::default()));
        let inj = worker.injector();
        let _ = inj.push("apple".to_string());
        let _ = inj.push("banana".to_string());
        let _ = inj.push("cherry".to_string());
        drop(inj);

        worker.find("an");
        while new_snapshot(&mut worker.nucleo).1.running {}

        let (snapshot, status) = new_snapshot(&mut worker.nucleo);
        assert_eq!(status.matched_count, 1);
        assert_eq!(snapshot.get_matched_item(0).unwrap().data, "banana");
    }

    #[test]
    fn test_worker_case_matching_config() {
        let mut worker = Worker::<String>::new_single_column();
        let inj = worker.injector();
        let _ = inj.push("delta".to_string());
        drop(inj);

        worker.find("D");
        while new_snapshot(&mut worker.nucleo).1.running {}
        let (_, status) = new_snapshot(&mut worker.nucleo);
        assert_eq!(status.matched_count, 0);

        worker.find("");
        let mut config = MatcherConfig::default();
        config.case_matching = nucleo::pattern::CaseMatching::Ignore;
        worker.set_config(config);
        worker.find("D");
        while new_snapshot(&mut worker.nucleo).1.running {}
        let (_, status) = new_snapshot(&mut worker.nucleo);
        assert_eq!(status.matched_count, 1);
    }

    #[test]
    fn test_worker_frizbee_case_matching_config() {
        let mut worker = Worker::<String>::new_single_column();
        let inj = worker.injector();
        let _ = inj.push("delta".to_string());
        drop(inj);

        let mut config = MatcherConfig::from(frizbee::Config::default());
        config.case_matching = nucleo::pattern::CaseMatching::Respect;
        worker.set_config(config);
        worker.find("D");
        while new_snapshot(&mut worker.nucleo).1.running {}
        let (_, status) = new_snapshot(&mut worker.nucleo);
        assert_eq!(status.matched_count, 0);

        worker.find("");
        let mut config = MatcherConfig::from(frizbee::Config::default());
        config.case_matching = nucleo::pattern::CaseMatching::Ignore;
        worker.set_config(config);
        worker.find("D");
        while new_snapshot(&mut worker.nucleo).1.running {}
        let (_, status) = new_snapshot(&mut worker.nucleo);
        assert_eq!(status.matched_count, 1);
    }

    #[test]
    fn test_worker_match_hidden_toggle() {
        let columns = [
            Column::new("name", |item: &(&str, &str), _: &()| item.0.into()),
            Column::new("desc", |item: &(&str, &str), _: &()| item.1.into()),
        ];
        let mut worker = Worker::new(columns, 0);
        worker.set_column_options(0, ColumnOptions::Optional);
        worker.set_column_options(1, ColumnOptions::Optional | ColumnOptions::OrUseDefault);

        let inj = worker.injector();
        let _ = inj.push(("spotlight-macos", "floating panel"));
        let _ = inj.push(("everforest", "calm earthy aesthetic"));
        drop(inj);

        let mut hidden = crate::collections::HiddenColumns::new_with_size(2);
        hidden.set(1);

        // With match_hidden = false (default), hidden desc column is not matched.
        worker.find_with_hidden("mac", &hidden);
        while new_snapshot(&mut worker.nucleo).1.running {}
        assert_eq!(new_snapshot(&mut worker.nucleo).1.matched_count, 1);

        // Unhiding desc with the same query rescores and includes everforest.
        hidden.unset(1);
        worker.find_with_hidden("mac", &hidden);
        while new_snapshot(&mut worker.nucleo).1.running {}
        assert_eq!(new_snapshot(&mut worker.nucleo).1.matched_count, 2);

        // Re-hiding desc excludes everforest again.
        hidden.set(1);
        worker.find_with_hidden("mac", &hidden);
        while new_snapshot(&mut worker.nucleo).1.running {}
        assert_eq!(new_snapshot(&mut worker.nucleo).1.matched_count, 1);

        // With match_hidden = true, hidden desc column matches.
        let mut config = MatcherConfig::default();
        config.match_hidden = true;
        worker.set_config(config);
        worker.find_with_hidden("", &hidden);
        worker.find_with_hidden("mac", &hidden);
        while new_snapshot(&mut worker.nucleo).1.running {}
        assert_eq!(new_snapshot(&mut worker.nucleo).1.matched_count, 2);
    }
}
