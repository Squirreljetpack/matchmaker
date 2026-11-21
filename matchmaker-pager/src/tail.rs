//! Live file tailing for `mm pager +F` / `+NF`.
//!
//! [`FileTailer`] is a [`Read`] adapter: it replays the whole file (or its last
//! N lines) and then blocks until new bytes arrive, so a pager fed from it stays
//! live. It is woken by a filesystem watcher rather than by polling.

use std::{
    fs::File,
    io::{self, Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use notify::{Config as NotifyConfig, Event, RecursiveMode, Watcher as NotifyWatcher};

/// Chunk size of the backward scan that finds the last N lines.
const TAIL_CHUNK: u64 = 8 * 1024;

/// How long a read waits for a filesystem event before checking the stop flag
/// again, for the case where no watcher could be started.
const FALLBACK_POLL: Duration = Duration::from_millis(10);

/// Live-tailing reader for a file. On construction it either starts at the top
/// of the file or buffers its last N lines; buffered content is handed out on
/// the first reads, then each `read` call blocks until new bytes arrive or the
/// `stop` flag is set.
///
/// Uses a [`notify::RecommendedWatcher`] (NonRecursive, watching the parent
/// directory) to wake immediately when the file is modified. Falls back to a
/// 10 ms poll when the watcher cannot be started. In-place truncation is
/// detected by comparing the current file size to the last-read offset.
pub struct FileTailer {
    path: PathBuf,
    file: File,
    offset: u64,
    stop: Arc<AtomicBool>,
    /// Pre-existing content, handed out before the live stream starts.
    replay: Cursor<Vec<u8>>,
    /// Receives a signal each time the watched file is modified.
    rx: mpsc::Receiver<()>,
    /// Kept alive for the duration of the tailer; dropped when the tailer is
    /// dropped, which unregisters the watch.
    _watcher: Option<Box<dyn notify::Watcher + Send>>,
}

impl FileTailer {
    /// Open `path` and return a tailer. With `tail = Some(n)` the last `n` lines
    /// are buffered and replayed first, and reading resumes at the current end
    /// of the file; with `tail = None` the whole file is replayed from the top.
    /// Content appended after this call is visible on reads in both modes.
    pub fn new(path: &Path, stop: Arc<AtomicBool>, tail: Option<usize>) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let (offset, replay) = match tail {
            Some(lines) => (len, Cursor::new(read_last_lines(&mut file, len, lines)?)),
            None => (0, Cursor::new(Vec::new())),
        };

        let (tx, rx) = mpsc::channel::<()>();

        // Watch the parent directory NonRecursively; filter events to our file
        // in the callback. FSEvents reports events as real paths, so resolve
        // symlinks before both registering and comparing.
        let watch_path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let callback_path = watch_path.clone();
        let watcher: Option<Box<dyn notify::Watcher + Send>> = match notify::RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                if let Ok(ev) = res {
                    use notify::EventKind::*;
                    if matches!(ev.kind, Modify(_) | Create(_))
                        && ev.paths.iter().any(|p| p == &callback_path)
                    {
                        let _ = tx.send(());
                    }
                }
            },
            NotifyConfig::default(),
        ) {
            Ok(mut w) => {
                let dir = watch_path.parent().unwrap_or(&watch_path);
                if w.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                    Some(Box::new(w))
                } else {
                    log::error!("pager: cannot watch {}", dir.display());
                    None
                }
            }
            Err(e) => {
                log::error!("pager: cannot start the file watcher: {e}");
                None
            }
        };

        Ok(Self {
            path: path.to_path_buf(),
            file,
            offset,
            stop,
            replay,
            rx,
            _watcher: watcher,
        })
    }
}

/// Read the last `lines` lines of a file of `len` bytes, leaving `file`
/// positioned at EOF.
fn read_last_lines(file: &mut File, len: u64, lines: usize) -> io::Result<Vec<u8>> {
    if lines == 0 || len == 0 {
        file.seek(SeekFrom::Start(len))?;
        return Ok(Vec::new());
    }
    // Scan backwards in chunks until the window holds more line breaks than
    // `lines`: the extra break bounds the start of the first kept line.
    let mut start = len;
    let mut found = 0usize;
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    while start > 0 && found <= lines {
        let size = start.min(TAIL_CHUNK);
        start -= size;
        file.seek(SeekFrom::Start(start))?;
        let mut chunk = vec![0; size as usize];
        file.read_exact(&mut chunk)?;
        found += chunk.iter().filter(|b| **b == b'\n').count();
        chunks.push(chunk);
    }
    file.seek(SeekFrom::Start(len))?;

    let mut buf: Vec<u8> = chunks.into_iter().rev().flatten().collect();
    // A window that starts mid-file begins with the end of an older line.
    if start > 0 {
        match buf.iter().position(|b| *b == b'\n') {
            Some(idx) => {
                buf.drain(..=idx);
            }
            None => return Ok(Vec::new()),
        }
    }
    keep_last_lines(&mut buf, lines);
    Ok(buf)
}

/// Trim `buf` down to its last `lines` lines. A final fragment without a
/// newline counts as a line.
fn keep_last_lines(buf: &mut Vec<u8>, lines: usize) {
    let newlines = buf.iter().filter(|b| **b == b'\n').count();
    let total = newlines + usize::from(!buf.is_empty() && !buf.ends_with(b"\n"));
    let drop = total.saturating_sub(lines);
    if drop == 0 {
        return;
    }
    let mut seen = 0;
    for (i, b) in buf.iter().enumerate() {
        if *b == b'\n' {
            seen += 1;
            if seen == drop {
                buf.drain(..=i);
                return;
            }
        }
    }
}

impl Read for FileTailer {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let replayed = self.replay.read(buf)?;
        if replayed > 0 {
            return Ok(replayed);
        }
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Ok(0);
            }
            // Detect truncation / rotation.
            let len = self.file.metadata()?.len();
            if len < self.offset {
                self.file = File::open(&self.path)?;
                self.offset = 0;
            }
            let n = self.file.read(buf)?;
            if n > 0 {
                self.offset += n as u64;
                return Ok(n);
            }
            // Block until a FS event wakes us or the timeout elapses.
            let _ = self.rx.recv_timeout(FALLBACK_POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_last_lines_trims_whole_lines() {
        let mut buf = b"one\ntwo\nthree\n".to_vec();
        keep_last_lines(&mut buf, 2);
        assert_eq!(buf, b"two\nthree\n");
    }

    #[test]
    fn keep_last_lines_counts_a_final_fragment_as_a_line() {
        let mut buf = b"one\ntwo\nthree".to_vec();
        keep_last_lines(&mut buf, 2);
        assert_eq!(buf, b"two\nthree");
    }
}
