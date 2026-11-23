//! A terminal sized to the preview area for preview commands.

use cba::broc::EnvVars;
use std::process::Command;

/// Keeps the terminal attached to a command open for as long as the command runs.
#[derive(Default)]
pub struct PtyGuard {
    #[cfg(unix)]
    _master: Option<std::os::fd::OwnedFd>,
}

/// Attach a terminal sized to the preview area to `cmd`'s stdin.
///
/// Shells may treat `COLUMNS`/`LINES` as special parameters and derive them from the
/// terminal rather than the environment: zsh discards both unless the inherited `LINES`
/// matches the terminal height, which is never the case for a preview that is shorter
/// than the terminal. With a terminal on stdin reporting the preview size, the shell's
/// own lookup and the injected variables agree.
///
/// Reads from stdin return EOF instead of blocking, matching [`Stdio::null`]. The master
/// end has to stay open for the command's lifetime: closing it hangs the terminal up for a
/// command that is still running.
///
/// [`Stdio::null`]: std::process::Stdio::null
#[cfg(unix)]
#[must_use]
pub fn attach_stdin(cmd: &mut Command, vars: &EnvVars) -> PtyGuard {
    use nix::fcntl::{FcntlArg, FdFlag, fcntl};
    use nix::pty::{Winsize, openpty};
    use nix::sys::termios::{LocalFlags, SetArg, SpecialCharacterIndices, tcgetattr, tcsetattr};
    use std::process::Stdio;

    let Some(cols) = vars.get("COLUMNS").and_then(|x| x.parse().ok()) else {
        return PtyGuard::default();
    };
    let Some(rows) = vars.get("LINES").and_then(|x| x.parse().ok()) else {
        return PtyGuard::default();
    };
    if cols == 0 || rows == 0 {
        return PtyGuard::default();
    }

    let Ok(pty) = openpty(
        Some(&Winsize {
            ws_col: cols,
            ws_row: rows,
            ws_xpixel: 0,
            ws_ypixel: 0,
        }),
        None,
    ) else {
        return PtyGuard::default();
    };

    // neither end may leak into the command: the slave is dup2'd to stdin, and the
    // master is only held by us
    for fd in [&pty.master, &pty.slave] {
        let _ = fcntl(fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC));
    }

    if let Ok(mut attrs) = tcgetattr(&pty.slave) {
        attrs.local_flags.remove(LocalFlags::ICANON);
        attrs.control_chars[SpecialCharacterIndices::VMIN as usize] = 0;
        attrs.control_chars[SpecialCharacterIndices::VTIME as usize] = 0;
        let _ = tcsetattr(&pty.slave, SetArg::TCSANOW, &attrs);
    }

    cmd.stdin(Stdio::from(pty.slave));
    PtyGuard {
        _master: Some(pty.master),
    }
}

/// Windows shells pass `COLUMNS`/`LINES` through verbatim, so the injected size is
/// authoritative and no terminal is needed.
#[cfg(not(unix))]
pub fn attach_stdin(_cmd: &mut Command, _vars: &EnvVars) -> PtyGuard {
    PtyGuard::default()
}
