//! Copying to the host clipboard with an OSC 52 escape sequence.

use std::{
    env,
    fs::OpenOptions,
    io::{self, IsTerminal, Write},
};

/// Copy `text` to the host clipboard with an OSC 52 escape sequence.
///
/// The sequence goes to the first terminal device that accepts it: our
/// controlling terminal, then `$SSH_TTY`, then stdout when it is a terminal.
/// The first two are unreachable by a capturing stdout redirect, so a shell
/// widget cannot swallow the copy; when only a captured stdout is left the
/// copy fails instead of reporting a success that never reached a terminal.
pub fn set_host_clipboard_universal(text: &str) -> io::Result<()> {
    // A tmux passthrough is only understood on the way into a pane; a write
    // that bypasses the multiplexer must stay bare.
    let pane_seq = osc52_sequence(text, env::var("TMUX").is_ok());
    let bare_seq = osc52_sequence(text, false);

    let tty_path = if cfg!(windows) { "CONOUT$" } else { "/dev/tty" };
    let mut targets = vec![(tty_path, &pane_seq)];
    let ssh_tty = env::var("SSH_TTY").ok();
    if let Some(path) = ssh_tty.as_deref() {
        targets.push((path, &bare_seq));
    }

    let mut last_err = None;
    for (path, seq) in targets {
        match write_seq_to(path, seq) {
            Ok(()) => {
                log::debug!("OSC 52 clipboard write to {path}");
                return Ok(());
            }
            Err(e) => {
                log::debug!("OSC 52 clipboard write to {path} failed: {e}");
                last_err = Some(e);
            }
        }
    }

    if io::stdout().is_terminal() {
        return write_seq(io::stdout(), &pane_seq);
    }
    Err(last_err.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no terminal accepted the OSC 52 sequence",
        )
    }))
}

/// Build the OSC 52 copy sequence for `text`, wrapped in a tmux passthrough
/// when `tmux` is true.
fn osc52_sequence(text: &str, tmux: bool) -> String {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
    if tmux {
        format!("\x1bPtmux;\x1b\x1b]52;c;{encoded}\x07\x1b\\")
    } else {
        format!("\x1b]52;c;{encoded}\x07")
    }
}

fn write_seq_to(path: &str, seq: &str) -> io::Result<()> {
    write_seq(OpenOptions::new().write(true).open(path)?, seq)
}

fn write_seq(mut sink: impl Write, seq: &str) -> io::Result<()> {
    sink.write_all(seq.as_bytes())?;
    sink.flush()
}
