use ratatui::text::{Line, Text};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

#[cfg(feature = "image")]
use super::image::PreviewImage;
use crate::event::EventSender;
use crate::message::Event;

/// What the previewer shows in place of the command's output.
#[derive(Debug, Clone, Default)]
pub enum Override {
    #[default]
    None,
    Text(Text<'static>),
    #[cfg(feature = "image")]
    Image(PreviewImage),
}

impl Override {
    pub fn is_set(&self) -> bool {
        !matches!(self, Self::None)
    }
}

#[derive(Debug, Default)]
struct PreviewContent {
    lines: VecDeque<Line<'static>>,
    pub last_line: Option<Line<'static>>,
    override_: Override,
    /// `0` = unlimited, `> 0` = head cap, `< 0` = tail (ring) cap.
    pub limit: isize,
    evicted: u64,
    epoch: u64,
}

impl PreviewContent {
    fn reset(&mut self, value: Override) {
        self.lines.clear();
        self.last_line = None;
        self.override_ = value;
        self.evicted = 0;
        self.epoch += 1;
    }

    fn push_line(&mut self, line: Line<'static>) -> bool {
        if self.limit > 0 {
            let n = self.limit as usize;
            if self.lines.len() >= n {
                return false;
            }
            self.lines.push_back(line);
            true
        } else if self.limit < 0 {
            let n = self.limit.unsigned_abs();
            if self.lines.len() == n {
                self.lines.pop_front();
                self.evicted += 1;
            }
            self.lines.push_back(line);
            true
        } else {
            self.lines.push_back(line);
            true
        }
    }

    fn extend_lines(&mut self, lines: impl IntoIterator<Item = Line<'static>>) -> bool {
        if self.limit > 0 && self.lines.len() >= self.limit as usize {
            return false;
        }
        for line in lines {
            if !self.push_line(line) {
                return false;
            }
            if self.limit > 0 && self.lines.len() >= self.limit as usize {
                return false;
            }
        }
        true
    }
}

/// A read view over the preview's lines, holding the buffer lock for the duration.
#[derive(Debug, Clone, Copy)]
pub enum PreviewLinesRef<'a> {
    Slice {
        lines: &'a [Line<'static>],
        epoch: u64,
    },
    Buffered {
        lines: &'a VecDeque<Line<'static>>,
        last_line: Option<&'a Line<'static>>,
        evicted: u64,
        epoch: u64,
    },
}

impl<'a> PreviewLinesRef<'a> {
    pub fn len(&self) -> usize {
        match self {
            Self::Slice { lines, .. } => lines.len(),
            Self::Buffered {
                lines, last_line, ..
            } => lines.len() + usize::from(last_line.is_some()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn evicted(&self) -> u64 {
        match self {
            Self::Slice { .. } => 0,
            Self::Buffered { evicted, .. } => *evicted,
        }
    }

    /// Monotonic counter incremented whenever content is reset or overridden.
    pub fn epoch(&self) -> u64 {
        match self {
            Self::Slice { epoch, .. } | Self::Buffered { epoch, .. } => *epoch,
        }
    }

    pub fn get(&self, idx: usize) -> Option<&'a Line<'static>> {
        match self {
            Self::Slice { lines, .. } => lines.get(idx),
            Self::Buffered {
                lines, last_line, ..
            } => {
                if idx < lines.len() {
                    lines.get(idx)
                } else if idx == lines.len() {
                    *last_line
                } else {
                    None
                }
            }
        }
    }

    /// The range left after dropping empty-span lines from both ends.
    pub fn trimmed_range(&self) -> Range<usize> {
        let len = self.len();
        let start = (0..len)
            .find(|&i| self.get(i).is_some_and(|line| !line.spans.is_empty()))
            .unwrap_or(0);
        let end = (0..len)
            .rev()
            .find(|&i| self.get(i).is_some_and(|line| !line.spans.is_empty()))
            .map_or(0, |i| i + 1);
        if start < end { start..end } else { 0..0 }
    }

    pub fn slice_cloned(&self, range: Range<usize>) -> Vec<Line<'static>> {
        range.filter_map(|i| self.get(i).cloned()).collect()
    }
}

#[derive(Debug, Clone)]
pub struct Preview {
    state: Arc<RwLock<PreviewContent>>,
    generation: Arc<AtomicUsize>,
    dirty: Arc<AtomicBool>,
}

impl Preview {
    fn read(&self) -> RwLockReadGuard<'_, PreviewContent> {
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    pub fn override_(&self) -> Option<Override> {
        let state = self.read();
        state.override_.is_set().then(|| state.override_.clone())
    }

    #[cfg(feature = "image")]
    pub fn image(&self) -> Option<PreviewImage> {
        match self.override_()? {
            Override::Image(image) => Some(image),
            _ => None,
        }
    }

    pub fn generation(&self) -> usize {
        self.generation.load(Ordering::SeqCst)
    }

    #[cfg(feature = "image")]
    pub(crate) fn generation_handle(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.generation)
    }

    pub fn clear_dirty(&self) {
        self.dirty.store(false, Ordering::Release);
    }

    /// Full cloned snapshot of the current text (either `Override::Text` or
    /// buffered lines + trailing partial line). Prefer [`Self::with_lines`] on
    /// hot render paths.
    pub fn snapshot(&self) -> Text<'static> {
        let state = self.read();
        match &state.override_ {
            Override::Text(text) => text.clone(),
            _ => {
                let mut lines =
                    Vec::with_capacity(state.lines.len() + usize::from(state.last_line.is_some()));
                lines.extend(state.lines.iter().cloned());
                if let Some(last_line) = &state.last_line {
                    lines.push(last_line.clone());
                }
                Text::from(lines)
            }
        }
    }

    /// Number of text lines in the current content.
    pub fn len(&self) -> usize {
        let state = self.read();
        match &state.override_ {
            Override::Text(text) => text.height(),
            _ => state.lines.len() + usize::from(state.last_line.is_some()),
        }
    }

    /// Whether there is nothing to display: no text lines and no image override.
    pub fn is_empty(&self) -> bool {
        let state = self.read();
        match &state.override_ {
            Override::Text(text) => text.height() == 0,
            #[cfg(feature = "image")]
            Override::Image(_) => false,
            _ => state.lines.is_empty() && state.last_line.is_none(),
        }
    }

    pub fn with_lines<R>(&self, f: impl FnOnce(PreviewLinesRef<'_>) -> R) -> R {
        let state = self.read();
        match &state.override_ {
            Override::Text(text) => f(PreviewLinesRef::Slice {
                lines: &text.lines,
                epoch: state.epoch,
            }),
            _ => f(PreviewLinesRef::Buffered {
                lines: &state.lines,
                last_line: state.last_line.as_ref(),
                evicted: state.evicted,
                epoch: state.epoch,
            }),
        }
    }
}

/// Write handle for the previewer, sharing content with its [`Preview`].
///
/// The root handle (`PreviewBuffer::new`) writes unconditionally.
/// Calling [`Self::begin`] bumps the generation under the write lock and returns
/// a generation-pinned handle whose writes, [`Self::notify`], and [`Self::finish`]
/// become no-ops once superseded. Mutations do not wake the renderer on their
/// own; call [`Self::notify`] or [`Self::finish`] after updating.
#[derive(Debug, Default, Clone)]
pub struct PreviewBuffer {
    state: Arc<RwLock<PreviewContent>>,
    generation: Arc<AtomicUsize>,
    dirty: Arc<AtomicBool>,
    /// `0` = unpinned root handle; `> 0` = generation this scoped handle is pinned to.
    pinned: usize,
    event_tx: Option<EventSender>,
}

impl PreviewBuffer {
    fn read(&self) -> RwLockReadGuard<'_, PreviewContent> {
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> RwLockWriteGuard<'_, PreviewContent> {
        self.state.write().unwrap_or_else(|e| e.into_inner())
    }

    fn write_if_current(&self) -> Option<RwLockWriteGuard<'_, PreviewContent>> {
        let guard = self.write();
        if self.pinned != 0 && self.generation.load(Ordering::SeqCst) != self.pinned {
            return None;
        }
        Some(guard)
    }

    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(PreviewContent::default())),
            generation: Arc::new(AtomicUsize::new(0)),
            dirty: Arc::new(AtomicBool::new(false)),
            pinned: 0,
            event_tx: None,
        }
    }

    pub fn with_event_sender(mut self, event_tx: EventSender) -> Self {
        self.event_tx = Some(event_tx);
        self
    }

    pub fn set_event_sender(&mut self, event_tx: EventSender) {
        self.event_tx = Some(event_tx);
    }

    /// Set the line limit for subsequent writes (`0` = unlimited, `> 0` = head
    /// cap, `< 0` = tail ring). Does not trim existing lines.
    pub fn set_limit(&self, limit: isize) {
        debug_assert_eq!(self.pinned, 0, "set_limit is a root-handle operation");
        self.write().limit = limit;
    }

    pub fn view(&self) -> Preview {
        Preview {
            state: Arc::clone(&self.state),
            generation: Arc::clone(&self.generation),
            dirty: Arc::clone(&self.dirty),
        }
    }

    // -------------------------------------------------------------------------

    /// For a pinned handle, its generation token; for the root handle, the
    /// current generation counter.
    pub fn generation(&self) -> usize {
        if self.pinned != 0 {
            self.pinned
        } else {
            self.generation.load(Ordering::SeqCst)
        }
    }

    /// Lock-free check for whether this handle is still the active generation
    /// (always `true` for the unpinned root handle).
    pub fn is_current(&self) -> bool {
        self.pinned == 0 || self.generation.load(Ordering::SeqCst) == self.pinned
    }

    /// Bump the generation under the write lock and return its new value,
    /// serializing against all pinned handle writes.
    pub fn bump_generation(&self) -> usize {
        let _guard = self.write();
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Start a new generation-pinned write handle, bumping the generation under
    /// the write lock so any prior pinned handle is immediately superseded.
    pub fn begin(&self) -> Self {
        let generation = self.bump_generation();
        Self {
            state: Arc::clone(&self.state),
            generation: Arc::clone(&self.generation),
            dirty: Arc::clone(&self.dirty),
            pinned: generation,
            event_tx: self.event_tx.clone(),
        }
    }

    // -------------------------------------------------------------------------

    /// Wake the renderer with a coalesced `Event::Tick` if still current.
    pub fn notify(&self) {
        if self.is_current()
            && let Some(event_tx) = &self.event_tx
            && !self.dirty.swap(true, Ordering::AcqRel)
        {
            let _ = event_tx.send(Event::Tick);
        }
    }

    /// Emit `Event::PreviewFinished` if still current.
    pub fn finish(&self) {
        if self.is_current()
            && let Some(event_tx) = &self.event_tx
        {
            let _ = event_tx.send(Event::PreviewFinished);
        }
    }

    pub fn clear(&self) -> bool {
        self.reset(Override::None)
    }

    pub fn reset(&self, value: Override) -> bool {
        let Some(mut state) = self.write_if_current() else {
            return false;
        };
        state.reset(value);
        true
    }

    pub fn set_override(&self, value: Override) -> bool {
        let Some(mut state) = self.write_if_current() else {
            return false;
        };
        state.override_ = value;
        state.epoch += 1;
        true
    }

    pub fn set_text(&self, text: Text<'static>) -> bool {
        self.set_override(Override::Text(text))
    }

    pub fn clear_override(&self) -> bool {
        self.set_override(Override::None)
    }

    pub fn has_override(&self) -> bool {
        self.read().override_.is_set()
    }

    pub fn push_line(&self, line: Line<'static>) -> bool {
        let Some(mut state) = self.write_if_current() else {
            return false;
        };
        state.push_line(line)
    }

    pub fn extend_lines(&self, iter: impl IntoIterator<Item = Line<'static>>) -> bool {
        let Some(mut state) = self.write_if_current() else {
            return false;
        };
        state.extend_lines(iter)
    }

    pub fn set_last_line(&self, line: Option<Line<'static>>) -> bool {
        let Some(mut state) = self.write_if_current() else {
            return false;
        };
        state.last_line = line;
        true
    }

    pub fn extend_and_set_last_line(
        &self,
        lines: impl IntoIterator<Item = Line<'static>>,
        last_line: Option<Line<'static>>,
    ) -> bool {
        let Some(mut state) = self.write_if_current() else {
            return false;
        };
        let accepted = state.extend_lines(lines);
        state.last_line = last_line;
        accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_text(line: &Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn texts(lines: &PreviewLinesRef<'_>) -> Vec<String> {
        (0..lines.len())
            .filter_map(|i| lines.get(i))
            .map(line_text)
            .collect()
    }

    #[test]
    fn head_limit_keeps_the_first_lines_and_stops_accepting() {
        let buffer = PreviewBuffer::new();
        buffer.set_limit(3);
        let accepted: Vec<bool> = (0..5)
            .map(|i| buffer.push_line(Line::raw(format!("l{i}"))))
            .collect();
        assert_eq!(accepted, [true, true, true, false, false]);

        buffer.view().with_lines(|lines| {
            assert_eq!(texts(&lines), ["l0", "l1", "l2"]);
        });

        let buffer = PreviewBuffer::new();
        buffer.set_limit(2);
        let accepted = buffer.extend_lines((0..5).map(|i| Line::raw(format!("l{i}"))));
        assert!(!accepted);
        assert_eq!(buffer.view().len(), 2);
    }

    #[test]
    fn tail_limit_evicts_from_the_front_and_counts_evictions() {
        let buffer = PreviewBuffer::new();
        buffer.set_limit(-3);
        buffer.extend_lines((0..5).map(|i| Line::raw(format!("l{i}"))));
        buffer.view().with_lines(|lines| {
            assert_eq!(lines.evicted(), 2);
            assert_eq!(texts(&lines), ["l2", "l3", "l4"]);
        });
    }

    #[test]
    fn pinned_handles_reject_superseded_writers() {
        let buffer = PreviewBuffer::new();
        let stale = buffer.begin();
        let current = buffer.begin();
        assert_ne!(stale.generation(), current.generation());
        assert!(!stale.is_current());
        assert!(current.is_current());
        assert!(buffer.is_current());

        assert!(!stale.reset(Override::None));
        assert!(current.reset(Override::None));
        assert!(!stale.set_text(Text::raw("stale")));
        assert!(current.set_override(Override::None));
        assert!(!stale.push_line(Line::raw("stale")));
        assert!(current.push_line(Line::raw("accepted")));
        assert!(!stale.extend_and_set_last_line([Line::raw("stale")], None));
        assert!(current.extend_and_set_last_line([Line::raw("last")], Some(Line::raw("partial"))));
        buffer.view().with_lines(|lines| {
            assert_eq!(texts(&lines), ["accepted", "last", "partial"]);
        });
    }

    #[test]
    fn preview_lines_ref_reads_windows_and_trimmed_ranges() {
        let buffer = PreviewBuffer::new();
        buffer.extend_lines([
            Line::default(),
            Line::raw("a"),
            Line::raw("b"),
            Line::default(),
        ]);
        buffer.set_last_line(Some(Line::raw("c")));
        let view = buffer.view();

        view.with_lines(|lines| {
            assert_eq!(lines.len(), 5);
            assert_eq!(lines.evicted(), 0);
            assert_eq!(line_text(lines.get(1).unwrap()), "a");
            assert_eq!(line_text(lines.get(4).unwrap()), "c");
            assert!(lines.get(5).is_none());
            assert_eq!(lines.trimmed_range(), 1..5);
            let window = lines.slice_cloned(1..4);
            assert_eq!(
                window.iter().map(line_text).collect::<Vec<_>>(),
                ["a", "b", ""]
            );
        });

        buffer.set_text(Text::from_iter([
            Line::default(),
            Line::raw("x"),
            Line::raw("y"),
        ]));
        view.with_lines(|lines| {
            assert_eq!(lines.len(), 3);
            assert_eq!(lines.evicted(), 0);
            assert_eq!(lines.trimmed_range(), 1..3);
            assert_eq!(line_text(lines.get(0).unwrap()), "");
            assert_eq!(line_text(lines.get(2).unwrap()), "y");
            assert_eq!(
                lines
                    .slice_cloned(1..3)
                    .iter()
                    .map(line_text)
                    .collect::<Vec<_>>(),
                ["x", "y"]
            );
        });
    }
}
