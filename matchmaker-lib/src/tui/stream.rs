use serde::{Deserialize, Serialize};
use std::io;

#[derive(Debug, Clone, Deserialize, Default, Serialize, PartialEq)]
pub enum IoStream {
    /// Pick a render target automatically at startup; see [`IoStream::resolve`].
    #[default]
    Auto,
    Stdout,
    BufferedStderr,
    /// The controlling terminal device (`/dev/tty` on unix).
    Tty,
    /// Capture all output into [`crate::test::TEST_BUFFER`].
    ///
    /// For tests only: rendering does not depend on a real terminal
    /// (raw mode and terminal sizing are bypassed). Because there is no
    /// terminal to read input from, [`crate::Matchmaker::pick`] runs the
    /// event loop it creates in optional mode (input-less, no crossterm
    /// event stream); a caller-supplied event loop override is kept as-is.
    Test,
}

impl IoStream {
    /// Resolve [`IoStream::Auto`] into a concrete render target.
    ///
    /// Selection order: stderr when it is a terminal, then the controlling
    /// terminal device. Stdout is never selected so it stays reserved for
    /// selection output. Fails when nothing terminal-like is available:
    /// rendering into a redirected stderr would corrupt its target while
    /// the UI stays invisible.
    pub fn resolve(self) -> io::Result<Self> {
        match self {
            Self::Auto => auto_detect(),
            other => Ok(other),
        }
    }

    pub fn to_stream(&self) -> io::Result<Box<dyn std::io::Write + Send>> {
        match self {
            // Resolved by [`crate::tui::Tui`] before any writer is built.
            Self::Auto => Err(io::Error::other(
                "IoStream::Auto must be resolved before building a writer",
            )),
            Self::Stdout => Ok(Box::new(io::stdout())),
            Self::BufferedStderr => Ok(Box::new(io::LineWriter::new(io::stderr()))),
            Self::Tty => open_tty_writer(),
            Self::Test => Ok(Box::new(crate::test::TestWriter)),
        }
    }
}

fn auto_detect() -> io::Result<IoStream> {
    use std::io::IsTerminal;

    if io::stderr().is_terminal() {
        return Ok(IoStream::BufferedStderr);
    }
    match open_tty() {
        // The controlling terminal is available; the probe handle is dropped
        // and [`IoStream::to_stream`] opens its own.
        Ok(_) => Ok(IoStream::Tty),
        Err(e) => Err(io::Error::other(format!(
            "no usable render target: stderr is not a terminal and the controlling terminal is unavailable ({e})"
        ))),
    }
}

#[cfg(unix)]
fn open_tty() -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
}

#[cfg(unix)]
fn open_tty_writer() -> io::Result<Box<dyn io::Write + Send>> {
    Ok(Box::new(io::BufWriter::new(open_tty()?)))
}

#[cfg(windows)]
fn open_tty() -> io::Result<std::fs::File> {
    // `CONOUT$` is the output console and nothing reads from this stream, so
    // ask for write access only: a console output device cannot be read.
    std::fs::OpenOptions::new().write(true).open("CONOUT$")
}

#[cfg(windows)]
fn open_tty_writer() -> io::Result<Box<dyn io::Write + Send>> {
    Ok(Box::new(io::BufWriter::new(WinConOut::new(open_tty()?))))
}

/// Writes UTF-8 bytes to a Windows `CONOUT$` handle via `WriteConsoleW`
/// (UTF-16), matching `std::io::Stderr`.
///
/// `std::fs::File::write` uses `WriteFile`, which decodes raw bytes using the
/// console output code page (CP437 by default on Windows), corrupting UTF-8
/// box-drawing glyphs and icons.
#[cfg(windows)]
struct WinConOut {
    file: std::fs::File,
    pending: [u8; 4],
    pending_len: usize,
    utf16_buf: Vec<u16>,
}

#[cfg(windows)]
impl WinConOut {
    fn new(file: std::fs::File) -> Self {
        Self {
            file,
            pending: [0; 4],
            pending_len: 0,
            utf16_buf: Vec::new(),
        }
    }

    fn write_str(&mut self, s: &str) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Console::WriteConsoleW;

        if s.is_empty() {
            return Ok(());
        }

        self.utf16_buf.clear();
        self.utf16_buf.extend(s.encode_utf16());

        let handle = self.file.as_raw_handle();
        // Keep each WriteConsoleW call well below Windows' ~64 KB console heap limit.
        const MAX_CHUNK: usize = 16 * 1024;
        for chunk in self.utf16_buf.chunks(MAX_CHUNK) {
            let mut offset = 0;
            while offset < chunk.len() {
                let mut written: u32 = 0;
                let rem = &chunk[offset..];
                let ok = unsafe {
                    WriteConsoleW(
                        handle,
                        rem.as_ptr().cast(),
                        rem.len() as u32,
                        &mut written,
                        std::ptr::null(),
                    )
                };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                if written == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "WriteConsoleW wrote 0 UTF-16 code units",
                    ));
                }
                offset += written as usize;
            }
        }
        Ok(())
    }

    fn write_utf8_bytes(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            match std::str::from_utf8(bytes) {
                Ok(s) => {
                    self.write_str(s)?;
                    break;
                }
                Err(e) => {
                    let valid = e.valid_up_to();
                    if valid > 0 {
                        // SAFETY: `from_utf8` guaranteed `bytes[..valid]` is valid UTF-8.
                        let prefix = unsafe { std::str::from_utf8_unchecked(&bytes[..valid]) };
                        self.write_str(prefix)?;
                    }
                    match e.error_len() {
                        Some(bad_len) => {
                            self.write_str("\u{FFFD}")?;
                            bytes = &bytes[valid + bad_len..];
                        }
                        None => {
                            let tail = &bytes[valid..];
                            self.pending[..tail.len()].copy_from_slice(tail);
                            self.pending_len = tail.len();
                            break;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
impl io::Write for WinConOut {
    fn write(&mut self, mut buf: &[u8]) -> io::Result<usize> {
        let total = buf.len();
        if total == 0 {
            return Ok(0);
        }

        if self.pending_len > 0 {
            let need = (4 - self.pending_len).min(buf.len());
            let mut combined = [0u8; 4];
            combined[..self.pending_len].copy_from_slice(&self.pending[..self.pending_len]);
            combined[self.pending_len..self.pending_len + need].copy_from_slice(&buf[..need]);
            let combined_len = self.pending_len + need;
            let prev_pending = self.pending_len;
            self.pending_len = 0;

            match std::str::from_utf8(&combined[..combined_len]) {
                Ok(s) => {
                    self.write_str(s)?;
                    buf = &buf[need..];
                }
                Err(e) => {
                    let valid = e.valid_up_to();
                    if valid > 0 {
                        let prefix =
                            unsafe { std::str::from_utf8_unchecked(&combined[..valid]) };
                        self.write_str(prefix)?;
                        let consumed_from_buf = valid.saturating_sub(prev_pending);
                        buf = &buf[consumed_from_buf..];
                    } else if let Some(bad_len) = e.error_len() {
                        self.write_str("\u{FFFD}")?;
                        let consumed_from_buf = bad_len.saturating_sub(prev_pending);
                        buf = &buf[consumed_from_buf..];
                    } else {
                        // Still an incomplete sequence; stash and consume all of `buf`.
                        self.pending[..combined_len].copy_from_slice(&combined[..combined_len]);
                        self.pending_len = combined_len;
                        return Ok(total);
                    }
                }
            }
        }

        self.write_utf8_bytes(buf)?;
        Ok(total)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.pending_len > 0 {
            self.pending_len = 0;
            self.write_str("\u{FFFD}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_passes_concrete_streams_through() {
        assert_eq!(IoStream::Stdout.resolve().unwrap(), IoStream::Stdout);
        assert_eq!(IoStream::Tty.resolve().unwrap(), IoStream::Tty);
        assert_eq!(IoStream::Test.resolve().unwrap(), IoStream::Test);
        assert_eq!(
            IoStream::BufferedStderr.resolve().unwrap(),
            IoStream::BufferedStderr
        );
    }

    #[test]
    fn auto_cannot_build_a_writer_directly() {
        assert!(IoStream::Auto.to_stream().is_err());
    }
}
