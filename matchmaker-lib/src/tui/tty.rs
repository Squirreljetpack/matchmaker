//! Terminal mode preservation across foreground child processes.

#[cfg(unix)]
use std::sync::{Mutex, OnceLock};

/// The terminal attributes captured once per process before the TUI changes them.
///
/// Interactive shells (`zsh -lic`, etc.), pagers, and other terminal programs
/// can change termios flags such as `IXON` on the controlling terminal without
/// restoring them. Because the TUI captures the current terminal mode when
/// returning from an execute pause, leaving the child's changes behind would
/// also become the mode restored on exit.
pub struct TtyMode {
    #[cfg(unix)]
    tty: std::fs::File,
    #[cfg(unix)]
    mode: Mutex<nix::sys::termios::Termios>,
}

#[cfg(unix)]
static MODE: OnceLock<Option<TtyMode>> = OnceLock::new();

impl TtyMode {
    /// Capture the terminal attributes on first use, or return `None` when there
    /// is no controlling tty.
    pub fn get_or_init() -> Option<&'static Self> {
        #[cfg(unix)]
        {
            MODE.get_or_init(|| {
                let tty = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open("/dev/tty")
                    .ok()?;
                let mode = Mutex::new(nix::sys::termios::tcgetattr(&tty).ok()?);
                Some(Self { tty, mode })
            })
            .as_ref()
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    /// Restore the captured terminal attributes. No-op when not initialized.
    pub fn restore() {
        #[cfg(unix)]
        {
            use nix::sys::termios::{SetArg, tcsetattr};

            let Some(Some(tty_mode)) = MODE.get() else {
                return;
            };
            let mode = tty_mode
                .mode
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let _ = tcsetattr(&tty_mode.tty, SetArg::TCSANOW, &mode);
        }
    }
}
