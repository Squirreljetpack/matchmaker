//! Escape-sequence queries against the controlling terminal.
//!
//! This is the "terminal implementation" layer: raw request/reply exchanges
//! over the tty device, independent of crossterm's event handling.

/// Result of the startup query round trip.
#[derive(Debug, Clone, Copy, Default)]
pub struct Startup {
    /// Cursor position (col, row), if the terminal answered the DSR query.
    pub cursor: Option<(u16, u16)>,
    /// Whether bracketed paste (DECSET 2004) was enabled; `None` when the
    /// terminal did not answer the DECRQM query.
    pub bracketed_paste: Option<bool>,
    /// Graphics capabilities, queried only when images are enabled.
    #[cfg(feature = "image")]
    pub image: ImageQuery,
}

/// Graphics capabilities reported by the terminal, and the decisions each one
/// feeds when [`Tui::image_picker`](super::Tui::image_picker) builds the preview
/// pane's picker:
///
/// An image is a rectangle of pixels and the pane it is shown in is a rectangle of
/// character cells, so scaling one onto the other needs the pixel size of a cell.
/// ratatui-image calls that rectangle a font size and keeps it in the picker, which
/// multiplies it by a cell count to get the pixels it may draw in, and divides it
/// by an image's size to get the cells the image needs.
///
/// - [`font_size`](Self::font_size) is that rectangle. When the terminal reported
///   none, it is derived from the window size instead, and when that fails too there
///   is no cell size to work with at all: only halfblocks can render without one,
///   through the picker's built-in 10x20 placeholder cell.
/// - [`kitty`](Self::kitty) and [`sixel`](Self::sixel) name the protocol through
///   [`protocol`](Self::protocol), kitty first because it is the only protocol
///   with rectangular operations and compression. That protocol applies only to
///   [`ImageProtocol::Auto`](crate::config::ImageProtocol::Auto); any other
///   configured protocol is forced over it, so images are switched off by
///   `ImageProtocol::None` alone.
/// - Neither flag set means no protocol was reported, not that none is
///   supported: a terminal can leave the probes unanswered (a tmux pane does
///   not answer the kitty query in a form the parser matches). The picker then
///   keeps the protocol its constructor inferred from the environment (tmux and
///   iTerm2 hints), or halfblocks.
///
/// A terminal that answers nothing at all leaves every field at its default,
/// which still renders through halfblocks.
#[cfg(feature = "image")]
#[derive(Debug, Clone, Copy, Default)]
pub struct ImageQuery {
    /// Pixel size of one character cell, as `(width, height)`, from the terminal's
    /// answer to the cell size query (`CSI 16 t`, answered with `height;width`).
    pub font_size: Option<(u16, u16)>,
    /// Whether the terminal answered the kitty graphics probe.
    pub kitty: bool,
    /// Whether the terminal advertised sixel in its DA1 attributes.
    pub sixel: bool,
}

#[cfg(feature = "image")]
impl ImageQuery {
    /// The protocol the terminal reported, most capable first, or `None` when
    /// it reported no graphics protocol. Applied before the configured one, so
    /// it is what [`ImageProtocol::Auto`](crate::config::ImageProtocol::Auto)
    /// resolves to.
    pub fn protocol(&self) -> Option<ratatui_image::picker::ProtocolType> {
        // Kitty takes precedence: it is the only protocol with
        // rectangular operations and compression.
        if self.kitty {
            Some(ratatui_image::picker::ProtocolType::Kitty)
        } else if self.sixel {
            Some(ratatui_image::picker::ProtocolType::Sixel)
        } else {
            None
        }
    }

    fn record(&mut self, response: ratatui_image::picker::cap_parser::Response) {
        use ratatui_image::picker::cap_parser::Response;
        match response {
            Response::Kitty => self.kitty = true,
            Response::Sixel => self.sixel = true,
            Response::CellSize(Some(size)) => self.font_size = Some(size),
            _ => {}
        }
    }
}

#[cfg(unix)]
mod imp {
    use super::Startup;
    use crate::config::ImageProtocol;
    use anyhow::{Context, Result};
    use nix::sys::{
        select::{FdSet, select},
        time::{TimeVal, TimeValLike},
    };
    use std::{
        fs::OpenOptions,
        io::{Read, Write},
        os::fd::AsFd,
        time::{Duration, Instant},
    };

    const CURSOR_QUERY: &str = "\x1b[6n";
    const PASTE_QUERY: &str = "\x1b[?2004$p";

    /// Ask the terminal for everything we need in a single round trip: the
    /// queries go out in one write and the cursor position query is last,
    /// because every terminal answers it. Its reply therefore bounds the wait:
    /// a reply still missing by then belongs to a query the terminal does not
    /// know (`None` in [`Startup`]), rather than one we stopped waiting for
    /// too early.
    ///
    /// Requires raw mode so replies are not echoed or interpreted.
    pub fn startup(timeout: Duration, image_protocol: ImageProtocol) -> Result<Startup> {
        query_tty(timeout, true, image_protocol)
    }

    /// Query graphics capabilities outside an active [`super::Tui`], managing
    /// raw mode for the duration of the probe so replies are not echoed.
    #[cfg(feature = "image")]
    pub fn query_image(timeout: Duration) -> Result<ImageProtocol> {
        struct RawModeGuard(bool);
        impl Drop for RawModeGuard {
            fn drop(&mut self) {
                if self.0 {
                    let _ = crossterm::terminal::disable_raw_mode();
                }
            }
        }

        let enabled = !crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
        if enabled {
            crossterm::terminal::enable_raw_mode()?;
        }
        let _guard = RawModeGuard(enabled);
        let query = query_tty(timeout, false, ImageProtocol::Auto)?.image;
        // Resolve through the picker so this agrees with what
        // `Tui::image_picker(_, ImageProtocol::Auto)` renders with: the probe
        // answers first, the terminal's environment hints otherwise.
        Ok(crate::ui::from_picker_protocol(
            crate::tui::image::detected_protocol(query),
        ))
    }

    fn query_tty(
        timeout: Duration,
        query_paste: bool,
        image_protocol: ImageProtocol,
    ) -> Result<Startup> {
        let mut tty = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .context("Failed to open /dev/tty")?;

        if query_paste {
            tty.write_all(PASTE_QUERY.as_bytes())?;
        }
        #[cfg(feature = "image")]
        if image_protocol != ImageProtocol::None {
            tty.write_all(image_query(image_protocol).as_bytes())?;
        }
        #[cfg(not(feature = "image"))]
        let _ = image_protocol;
        tty.write_all(CURSOR_QUERY.as_bytes())?;
        tty.flush()?;

        let deadline = Instant::now() + timeout;
        let mut out = Startup::default();
        let mut buf = String::new();
        #[cfg(feature = "image")]
        let mut image_parser = ratatui_image::picker::cap_parser::Parser::new();

        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }

            let ready = {
                let mut fds = FdSet::new();
                fds.insert(tty.as_fd());
                let mut tv =
                    TimeVal::microseconds(remaining.as_micros().min(i64::MAX as u128) as i64);
                select(None, &mut fds, None, None, Some(&mut tv)).context("select() failed")?
            };
            if ready == 0 {
                break;
            }

            let mut chunk = [0u8; 64];
            let n = tty.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            let text = String::from_utf8_lossy(&chunk[..n]);

            #[cfg(feature = "image")]
            for response in text.chars().flat_map(|c| image_parser.push(c)) {
                out.image.record(response);
            }

            buf.push_str(&text);

            if query_paste && out.bracketed_paste.is_none() {
                out.bracketed_paste = take_paste_report(&mut buf);
            }
            if out.cursor.is_none() {
                out.cursor = take_cursor_position(&mut buf);
            }
            if out.cursor.is_some() {
                break;
            }
        }

        Ok(out)
    }

    /// The graphics capability query, mirroring what ratatui-image's picker
    /// asks for when it queries stdio itself, minus the probes whose answers
    /// matchmaker has no use for (background color, text sizing).
    #[cfg(feature = "image")]
    fn image_query(image_protocol: ImageProtocol) -> String {
        use ratatui_image::picker::{
            ProtocolType,
            cap_parser::{Parser, QueryStdioOptions},
        };

        // Mirror ratatui-image's own tmux detection: inside tmux the query must
        // be wrapped in a passthrough sequence.
        let term = std::env::var("TERM").ok();
        let term_program = std::env::var("TERM_PROGRAM").ok();
        let is_tmux = term.as_deref().is_some_and(|t| t.starts_with("tmux"))
            || term_program.as_deref() == Some("tmux");

        let mut options = QueryStdioOptions::default();
        // Skip protocol probes when:
        // - the protocol is explicitly configured (only cell size is needed)
        // - the terminal claims kitty/sixel support but renders it incorrectly
        // - the terminal does not parse APC sequences (macOS Terminal.app prints
        //   the kitty probe payload `i=31,s=1,v=1,a=q,t=d,f=24;AAAA` verbatim)
        let skip_protocol_probes = image_protocol != ImageProtocol::Auto
            || std::env::var("WEZTERM_EXECUTABLE").is_ok_and(|v| !v.is_empty())
            || std::env::var("KONSOLE_VERSION").is_ok_and(|v| !v.is_empty())
            || term_program.as_deref() == Some("Apple_Terminal")
            || matches!(term.as_deref(), Some("linux" | "dumb"));
        if skip_protocol_probes {
            options.blacklist_protocols = vec![ProtocolType::Kitty, ProtocolType::Sixel];
        }

        Parser::query(is_tmux, options)
    }

    /// Cut the first DECRQM report (`ESC [ ? 2004 ; status $ y`) out of the
    /// buffer and interpret its status: 1 (set) and 3 (permanently set) mean
    /// enabled, 0/2/4 mean not enabled.
    fn take_paste_report(buf: &mut String) -> Option<bool> {
        const HEAD: &str = "\x1b[?2004;";
        let start = buf.find(HEAD)?;
        let end = start + buf[start..].find("$y")? + "$y".len();

        let status: u32 = buf[start + HEAD.len()..end - "$y".len()].parse().ok()?;
        buf.drain(..end);
        Some(matches!(status, 1 | 3))
    }

    /// Cut the first cursor position report (`ESC [ row ; col R`) out of the
    /// buffer and return (col, row) as 0-based coordinates.
    ///
    /// The buffer may hold other query replies before it, so every `ESC [`
    /// sequence is considered; only the cursor report is parsed as digits,
    /// separator, digits, `R`.
    fn take_cursor_position(buf: &mut String) -> Option<(u16, u16)> {
        let mut from = 0;
        while let Some(pos) = buf[from..].find("\x1b[") {
            let start = from + pos + 2;
            if !buf[start..].starts_with(|c: char| c.is_ascii_digit()) {
                from = start;
                continue;
            }

            let bytes = buf.as_bytes();
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b';') {
                end += 1;
            }
            if end >= bytes.len() {
                // Incomplete report, wait for the rest.
                return None;
            }
            if bytes[end] != b'R' {
                from = start;
                continue;
            }

            let mut parts = buf[start..end].split(';');
            let row: u16 = parts.next()?.parse().ok()?;
            let col: u16 = parts.next()?.parse().ok()?;

            buf.drain(..=end);
            return Some((col.saturating_sub(1), row.saturating_sub(1)));
        }
        None
    }
}

#[cfg(windows)]
mod imp {
    use super::Startup;
    use crate::config::ImageProtocol;
    use anyhow::Result;
    use std::time::Duration;

    /// The console API answers the cursor query directly; there is no reply to
    /// parse for bracketed paste or for graphics capabilities, so their state
    /// stays unknown.
    pub fn startup(_timeout: Duration, _image_protocol: ImageProtocol) -> Result<Startup> {
        Ok(Startup {
            cursor: Some(crossterm::cursor::position()?),
            ..Startup::default()
        })
    }

    /// The console API reports no graphics capabilities, so this resolves the
    /// same way an empty query does in [`crate::tui::Tui::image_picker`].
    #[cfg(feature = "image")]
    pub fn query_image(_timeout: Duration) -> Result<ImageProtocol> {
        Ok(crate::ui::from_picker_protocol(
            crate::tui::image::detected_protocol(super::ImageQuery::default()),
        ))
    }
}

#[cfg(feature = "image")]
pub use imp::query_image;
pub use imp::startup;
