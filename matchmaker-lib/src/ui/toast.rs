//! Process-wide toast log and the widget that renders it.
//!
//! The log is global so messages can be pushed from outside the render loop,
//! e.g. from a client's action handler.

use std::sync::{Mutex, MutexGuard};

use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use crate::config::{FrameSetting, ToastConfig};

/// Discriminant bit marking a pinned entry (odd discriminants survive
/// [`clear_unpinned`], even discriminants are cleared).
pub const PINNED: u8 = 1;

/// A toast entry: a prefix rendered once, followed by its messages joined
/// with `, `.
#[derive(Debug, Clone, PartialEq)]
pub struct ToastEntry {
    pub prefix: Span<'static>,
    pub message: Vec<Line<'static>>,
    pub discriminant: u8,
}

static LOG: Mutex<Vec<ToastEntry>> = Mutex::new(Vec::new());

fn log() -> MutexGuard<'static, Vec<ToastEntry>> {
    LOG.lock().unwrap_or_else(|e| e.into_inner())
}

/// Scoped handle for toast operations tagged with a caller-defined `discriminant`.
///
/// Matching in [`Scoped::join`], [`Scoped::replace`], and [`Scoped::remove`]
/// pairs both `prefix` and `discriminant`, keeping identically prefixed
/// entries in different scopes independent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scoped(pub u8);

impl Scoped {
    /// Push a new entry tagged with `self.0`.
    pub fn push(self, prefix: Span<'static>, message: Line<'static>) {
        log().push(ToastEntry {
            prefix,
            message: vec![message],
            discriminant: self.0,
        });
    }

    /// Join a message onto the last entry matching both `prefix` and `self.0`.
    /// Renders the messages separated by `, `. Pushes a new entry when no
    /// matching entry exists.
    pub fn join(self, prefix: Span<'static>, message: Line<'static>) {
        let mut log = log();

        match find_prefix(&mut log, &prefix, self.0) {
            Some(entry) => entry.message.push(message),
            None => log.push(ToastEntry {
                prefix,
                message: vec![message],
                discriminant: self.0,
            }),
        }
    }

    /// Replace every entry matching both `prefix` and `self.0` by a new one.
    ///
    /// When `append` is `true`, matching entries are removed and the new entry
    /// is appended at the end; when `false`, the first matching entry is
    /// updated in place (and any duplicate matches are dropped).
    pub fn replace(self, prefix: Span<'static>, message: Line<'static>, append: bool) {
        let mut log = log();

        if !append {
            let mut replaced = false;
            log.retain_mut(|e| {
                if e.discriminant == self.0 && e.prefix.content == prefix.content {
                    if !replaced {
                        replaced = true;
                        e.prefix = prefix.clone();
                        e.message = vec![message.clone()];
                        return true;
                    }
                    return false;
                }
                true
            });
            if replaced {
                return;
            }
        } else {
            log.retain(|e| !(e.discriminant == self.0 && e.prefix.content == prefix.content));
        }

        log.push(ToastEntry {
            prefix,
            message: vec![message],
            discriminant: self.0,
        });
    }

    /// Remove every entry matching both `prefix` and `self.0`, returning
    /// whether any entry was removed.
    pub fn remove(self, prefix: &str) -> bool {
        retain(|e| !(e.discriminant == self.0 && e.prefix.content == prefix))
    }

    /// Remove every entry tagged with `self.0`, returning whether any entry was
    /// removed.
    pub fn clear(self) -> bool {
        retain(|e| e.discriminant != self.0)
    }
}

fn find_prefix<'a>(
    log: &'a mut [ToastEntry],
    prefix: &Span<'_>,
    discriminant: u8,
) -> Option<&'a mut ToastEntry> {
    log.iter_mut()
        .rev()
        .find(|e| e.discriminant == discriminant && e.prefix.content == prefix.content)
}

/// Remove every entry with the given prefix across all discriminants, returning
/// whether any entry was removed.
pub fn remove(prefix: &str) -> bool {
    retain(|e| e.prefix.content != prefix)
}

/// Remove the last `n` entries.
pub fn pop(n: usize) {
    let mut log = log();
    let len = log.len().saturating_sub(n);
    log.truncate(len);
}

/// Remove every entry.
pub fn clear() {
    log().clear();
}

/// Remove every unpinned entry (even discriminant, i.e. `(discriminant & PINNED) == 0`),
/// returning whether any entry was removed.
pub fn clear_unpinned() -> bool {
    retain(|e| (e.discriminant & PINNED) != 0)
}

/// Retain only the entries for which `f` returns `true`, returning whether
/// any entry was removed.
pub fn retain(f: impl FnMut(&ToastEntry) -> bool) -> bool {
    let mut log = log();
    let before = log.len();
    log.retain(f);
    log.len() != before
}

/// Run `f` with exclusive mutable access to the global toast log.
pub fn with_log<R>(f: impl FnOnce(&mut Vec<ToastEntry>) -> R) -> R {
    f(&mut log())
}

/// A copy of the log, oldest first.
pub fn entries() -> Vec<ToastEntry> {
    log().clone()
}

/// The toast log as a widget.
///
/// Rendering reads the global log; the widget only tracks its allotted area
/// and scroll position.
#[derive(Debug, Clone)]
pub struct ToastUI {
    pub config: ToastConfig,
    pub show: bool,
    area: Rect,
    offset: u16,
    /// Stick to the newest entry until the user scrolls up.
    follow: bool,
}

impl Default for ToastUI {
    fn default() -> Self {
        Self::new(ToastConfig::default())
    }
}

impl ToastUI {
    pub fn new(config: ToastConfig) -> Self {
        Self {
            config,
            show: true,
            area: Rect::default(),
            offset: 0,
            follow: true,
        }
    }

    pub fn show(&mut self, show: bool) -> bool {
        let changed = self.show != show;
        self.show = show;
        changed
    }

    pub fn wrap(&mut self, wrap: bool) {
        self.config.wrap = wrap;
    }

    pub fn is_wrap(&self) -> bool {
        self.config.wrap
    }

    pub fn inner_of(&self, area: Rect) -> Rect {
        self.frame().inner_of(area)
    }

    pub fn inner_area(&self) -> Rect {
        self.inner_of(self.area)
    }

    fn frame(&self) -> FrameSetting {
        self.config.frame.resolved(super::reverse::get())
    }

    /// Rows the toast occupies: up to `max_height` message rows plus the frame.
    pub fn height(&self, width: u16) -> u16 {
        if !self.show || self.config.max_height == 0 {
            return 0;
        }

        let entries = entries();
        if entries.is_empty() {
            return 0;
        }

        let rows = self.rows(&entries, width);
        if rows == 0 {
            return 0;
        }

        (rows.min(self.config.max_height as usize) as u16).saturating_add(self.frame().height())
    }

    /// Store the allotted area and update the scroll offset.
    pub fn update(&mut self, area: Rect) {
        self.area = area;
        if !self.show {
            return;
        }

        let entries = entries();
        let rows = self.rows(&entries, area.width);
        let max = self.max_offset(rows);

        self.offset = if self.follow {
            max
        } else {
            self.offset.min(max)
        };

        if rows <= self.visible_rows() as usize {
            self.follow = true;
        }
    }

    /// Scroll by `delta` message rows.
    pub fn scroll(&mut self, delta: i16) {
        let rows = self.rows(&entries(), self.area.width);
        let max = self.max_offset(rows);

        self.offset = (self.offset as i32 + delta as i32).clamp(0, max as i32) as u16;
        self.follow = self.offset == max;
    }

    /// Render into `area`.
    pub fn render(&self, frame: &mut Frame, area: Rect) {
        if !self.show || area.height == 0 {
            return;
        }

        let entries = entries();
        if entries.is_empty() {
            return;
        }

        let widget = self
            .paragraph(&entries)
            .block(self.block())
            .scroll((self.offset, 0));

        frame.render_widget(widget, area);
    }

    fn block(&self) -> ratatui::widgets::Block<'static> {
        self.frame().as_static_block()
    }

    fn visible_rows(&self) -> u16 {
        self.frame().inner_of(self.area).height
    }

    fn max_offset(&self, rows: usize) -> u16 {
        rows.saturating_sub(self.visible_rows() as usize)
            .min(u16::MAX as usize) as u16
    }

    /// Message rows after wrapping; the frame is not counted.
    fn rows(&self, entries: &[ToastEntry], width: u16) -> usize {
        let width = width.saturating_sub(self.frame().width());
        if width == 0 {
            return 0;
        }
        if self.config.wrap {
            self.paragraph(entries).line_count(width)
        } else {
            entries.len()
        }
    }

    fn paragraph(&self, entries: &[ToastEntry]) -> Paragraph<'static> {
        let p = Paragraph::new(
            entries
                .iter()
                .map(|e| Self::entry_line(e, self.config.match_separator_style))
                .collect::<Vec<_>>(),
        );
        if self.config.wrap {
            p.wrap(Wrap { trim: false })
        } else {
            p
        }
    }

    fn entry_line(entry: &ToastEntry, match_separator_style: bool) -> Line<'static> {
        let mut spans = Vec::new();

        if !entry.prefix.content.is_empty() {
            spans.push(entry.prefix.clone());
            let style = if match_separator_style {
                entry.prefix.style
            } else {
                Style::default()
            };
            spans.push(Span::styled(": ", style));
        }

        for (i, message) in entry.message.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw(", "));
            }

            spans.extend(message.spans.iter().map(|span| {
                let mut span = span.clone();
                span.style = message.style.patch(span.style);
                span
            }));
        }

        Line::from(spans)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn retain_and_with_log_filter_and_update_entries() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let p_keep = "__test_keep__";
        let p_drop = "__test_drop__";

        remove(p_keep);
        remove(p_drop);

        Scoped(0).push(Span::raw(p_keep), Line::from("one"));
        Scoped(0).join(Span::raw(p_keep), Line::from("two"));
        Scoped(0).push(Span::raw(p_drop), Line::from("transient"));

        with_log(|entries| {
            entries.retain_mut(|entry| {
                if entry.prefix.content == p_keep {
                    entry.message.retain(|l| l.to_string() != "one");
                    return !entry.message.is_empty();
                }
                true
            });
        });

        assert!(retain(|entry| entry.prefix.content != p_drop));
        assert!(!retain(|entry| entry.prefix.content != p_drop));

        let all = entries();
        assert!(all.iter().all(|e| e.prefix.content != p_drop));
        let kept = all
            .iter()
            .find(|e| e.prefix.content == p_keep)
            .expect("kept entry should exist");
        assert_eq!(kept.message, vec![Line::from("two")]);

        remove(p_keep);
    }

    #[test]
    fn scoped_operations_isolate_by_discriminant() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let p = "__test_scoped__";
        remove(p);

        Scoped(1).join(Span::raw(p), Line::from("one"));
        Scoped(2).join(Span::raw(p), Line::from("two"));
        Scoped(1).join(Span::raw(p), Line::from("three"));

        let matching: Vec<(u8, Vec<Line<'static>>)> = entries()
            .into_iter()
            .filter(|e| e.prefix.content == p)
            .map(|e| (e.discriminant, e.message))
            .collect();
        assert_eq!(
            matching,
            vec![
                (1, vec![Line::from("one"), Line::from("three")]),
                (2, vec![Line::from("two")]),
            ]
        );

        let p_other = "__test_scoped_other__";
        remove(p_other);
        Scoped(1).push(Span::raw(p_other), Line::from("anchor"));

        Scoped(1).replace(Span::raw(p), Line::from("in_place"), false);
        let order: Vec<(&str, &str)> = entries()
            .iter()
            .filter(|e| {
                e.discriminant == 1 && (e.prefix.content == p || e.prefix.content == p_other)
            })
            .map(|e| {
                (
                    if e.prefix.content == p { "p" } else { "other" },
                    if e.message[0] == Line::from("in_place") {
                        "in_place"
                    } else {
                        "anchor"
                    },
                )
            })
            .collect();
        assert_eq!(order, vec![("p", "in_place"), ("other", "anchor")]);

        Scoped(1).replace(Span::raw(p), Line::from("moved"), true);
        let order_after_append: Vec<&str> = entries()
            .iter()
            .filter(|e| {
                e.discriminant == 1 && (e.prefix.content == p || e.prefix.content == p_other)
            })
            .map(|e| if e.prefix.content == p { "p" } else { "other" })
            .collect();
        assert_eq!(order_after_append, vec!["other", "p"]);

        remove(p_other);
        assert!(Scoped(1).clear());
        assert!(!Scoped(1).clear());

        let remaining: Vec<u8> = entries()
            .into_iter()
            .filter(|e| e.prefix.content == p)
            .map(|e| e.discriminant)
            .collect();
        assert_eq!(remaining, vec![2]);

        assert!(Scoped(2).remove(p));
        assert!(!remove(p));
    }
}
