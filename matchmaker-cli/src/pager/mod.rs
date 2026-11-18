//! Fullscreen paging of command output for the `ShowPreview` action.
//!
//! With the `pager` feature the output is streamed into an interactive `minus`
//! pager. minus draws on stdout when it is a terminal; when stdout is
//! redirected (e.g. `mm | ...`), `matchmaker-minus`'s configurable output sink
//! points it at the controlling tty (`/dev/tty`) instead, so a redirected
//! stdout is never polluted with pager UI. Only when no interactive sink is
//! available — or without the feature — is output piped into the external
//! pager chain `MM_PAGER -> $PAGER -> less -> more`.

use std::{
    env,
    ffi::OsString,
    io::Write,
    process::{Child, ChildStdout, Command, Stdio},
    time::Duration,
};

use cba::broc::{TTY_HANDLE, tty_or_inherit};
use log::info;

use crate::config::PagerConfig;
use crate::register::wait_with_timeout;

mod markdown;

pub(crate) use markdown::page_markdown;

#[cfg(feature = "pager")]
use std::{
    io::{BufRead, BufReader},
    sync::{Arc, Mutex},
    thread,
};

#[cfg(feature = "pager")]
use minus::{LineNumbers, Pager, hooks::Hook, input::InputEvent};

/// Common pager configuration for `ShowPreview`: line numbers, follow mode,
/// horizontal scroll, smart case, prompt, and the no-op `PostPagerExit`
/// id-1 hook that keeps `q` from exiting the whole process (it is
/// pre-populated by minus with a callback that exits the app; the former
/// `set_exit_strategy(PagerQuit)` is deprecated).
#[cfg(feature = "pager")]
pub(super) fn configure_pager(pager: &Pager, cfg: &PagerConfig) {
    configure_pager_with(pager, cfg, false);
}

#[cfg(feature = "pager")]
fn configure_pager_with(pager: &Pager, cfg: &PagerConfig, lock_image_mode: bool) {
    let _ = pager.set_line_numbers(if cfg.line_numbers {
        LineNumbers::Enabled
    } else {
        LineNumbers::Disabled
    });
    if cfg.follow {
        let _ = pager.follow_output(true);
    }
    if cfg.horizontal_scroll {
        let _ = pager.horizontal_scroll(true);
    }
    let prompt = cfg
        .prompt
        .clone()
        .unwrap_or_else(|| "alt-h for help, q to quit".to_string());
    let _ = pager.set_prompt(prompt);
    let _ = pager.set_smart_case(cfg.smart_case);

    let input_register = build_input_register(pager, cfg, lock_image_mode);
    let _ = pager.set_input_classifier(Box::new(input_register));

    let _ = pager.remove_hook(Hook::PostPagerExit, 1);
    let _ = pager.add_hook(Hook::PostPagerExit, 1, Box::new(|_| {}));
}

#[cfg(feature = "pager")]
fn build_input_register(
    pager: &Pager,
    cfg: &PagerConfig,
    lock_image_mode: bool,
) -> minus::input::HashedEventRegister<std::collections::hash_map::RandomState> {
    // Default bindings plus the Alt-h help binding.
    let mut input_register = minus::input::HashedEventRegister::default();
    input_register.add_help_key(&[]);
    if cfg.mouse_horizontal_scroll {
        input_register.add_horizontal_mouse_scroll();
    }
    // The `i`-gated image controls (focus, zoom, rotate), for both markdown
    // images and the `--image` viewer.
    #[cfg(feature = "image")]
    {
        input_register.add_image_keys();
        if lock_image_mode {
            // Standalone image viewer starts focused and stays in image mode.
            input_register.remove_key_events(&["i"]);
            input_register.add_described_key_events(&["esc"], "clear selection", |_, _| {
                InputEvent::ClearSelection
            });
        }
    }
    #[cfg(not(feature = "image"))]
    let _ = lock_image_mode;

    // Copy selection to host clipboard with toast acknowledgment
    let toast_pager = pager.clone();
    if cfg.copy_on_select {
        input_register.add_mouse_events(&["left:up"], move |_, ps| {
            if ps.selection.is_some()
                && ps.selection != ps.selection_anchor
                && let Some(text) = ps.extract_selection()
            {
                let _ = crate::register::set_host_clipboard_universal(&text);
                let _ = toast_pager.send_toast("Copied!");
            }
            InputEvent::ClearSelection
        });
    } else {
        input_register.add_copy_key(&["y"], move |text| {
            let _ = crate::register::set_host_clipboard_universal(text);
            let _ = toast_pager.send_toast("Copied!");
        });
        let _ = pager.set_selection_hint("y to copy, Esc to clear");
    }
    input_register
}

/// Whether the interactive `minus` pager can run: stdout is a terminal, or the
/// controlling tty (`/dev/tty`) is available as an output sink. Always `false`
/// without the `pager` feature.
pub(crate) fn minus_available() -> bool {
    cfg!(feature = "pager") && (atty::is(atty::Stream::Stdout) || TTY_HANDLE.is_some())
}

/// Point the pager at the controlling tty when stdout is redirected;
/// otherwise keep minus's default stdout sink, which the caller verified is a
/// terminal. Returns `false` only when a tty sink was needed but could not be
/// set up.
#[cfg(feature = "pager")]
pub(super) fn configure_tty_sink(pager: &Pager) -> bool {
    if atty::is(atty::Stream::Stdout) {
        return true;
    }
    let Some(tty) = TTY_HANDLE.as_ref().and_then(|tty| tty.try_clone().ok()) else {
        return false;
    };
    pager.set_output_sink(tty).is_ok()
}

/// Stream `stdout` into an interactive `minus` pager, killing the preview
/// command when the user quits early. The pager starts immediately and output
/// streams in live.
#[cfg(feature = "pager")]
pub(crate) fn minus_page(stdout: ChildStdout, child: Child, cfg: &PagerConfig) {
    let pager = Pager::new();
    configure_pager(&pager, cfg);
    if !configure_tty_sink(&pager) {
        // The controlling tty went away between the availability check and the
        // clone: drain the preview output rather than corrupting a redirected
        // stdout, then reap the command.
        let _ = std::io::copy(&mut BufReader::new(stdout), &mut std::io::sink());
        wait_with_timeout(child, Duration::from_secs(5));
        return;
    }

    // Kill the preview command when the user quits the pager early; it is
    // reaped below once its stdout closes.
    let child_handle = Arc::new(Mutex::new(Some(child)));
    let hook_handle = child_handle.clone();
    let _ = pager.add_hook(
        Hook::PostPagerExit,
        2,
        Box::new(move |_| {
            if let Some(c) = hook_handle.lock().unwrap().as_mut() {
                let _ = c.kill();
            }
        }),
    );

    let pager_for_thread = pager.clone();
    let pager_thread = thread::spawn(move || {
        let _ = minus::dynamic_paging(pager_for_thread);
    });

    let mut stdout = BufReader::new(stdout);
    let mut line = String::new();
    loop {
        line.clear();
        match stdout.read_line(&mut line) {
            Ok(0) => break, // EOF: the command finished (or was killed)
            Ok(_) => {
                // The channel closes when the pager quits; stop feeding.
                if pager.push_str(line.clone()).is_err() {
                    break;
                }
            }
            Err(e) => {
                log::error!("ShowPreview: failed reading preview output: {e}");
                break;
            }
        }
    }

    let _ = pager_thread.join();
    // Reap the preview command: it either finished or was killed above.
    if let Some(child) = child_handle.lock().unwrap().take() {
        wait_with_timeout(child, Duration::from_secs(5));
    }
}

/// Pipe `stdout` into the external pager chain `MM_PAGER -> $PAGER -> less ->
/// more`. The pager displays on the controlling tty (`/dev/tty` when
/// available) so a redirected stdout is not polluted with pager UI.
pub(crate) fn external_pager(stdout: ChildStdout, child: Child) {
    let Some(pager_path) = resolve_pager() else {
        log::error!("ShowPreview: no pager found (set MM_PAGER or $PAGER)");
        return;
    };

    let mut pager = match Command::new(pager_path.clone())
        .stdin(Stdio::from(stdout))
        .stdout(tty_or_inherit())
        .env("PG_FORCE_TTY", "true")
        .spawn()
    {
        Ok(pager) => pager,
        Err(e) => {
            log::error!("ShowPreview: failed to spawn pager {pager_path:?}: {e}");
            return;
        }
    };
    match pager.wait() {
        Ok(status) => info!("ShowPreview: pager {pager_path:?} exited with {status}"),
        Err(e) => log::error!("ShowPreview: failed waiting for pager {pager_path:?}: {e}"),
    }
    // The preview command likely SIGPIPEd once the pager finished; reap it.
    wait_with_timeout(child, Duration::from_secs(5));
}

/// Page static text (e.g. a `Set` preview payload) fullscreen; no command
/// runs. With the `pager` feature plus an interactive sink (a terminal
/// stdout or `/dev/tty`) this uses `minus`; otherwise the text is fed to the
/// external pager on the controlling tty.
pub(crate) fn page_text(text: &str, cfg: &PagerConfig) {
    #[cfg(not(feature = "pager"))]
    let _ = cfg;
    if minus_available() {
        #[cfg(feature = "pager")]
        return minus_text(text, cfg);
    }
    external_text(text);
}

/// Page static text in an interactive `minus` pager on the current thread.
#[cfg(feature = "pager")]
pub(crate) fn minus_text(text: &str, cfg: &PagerConfig) {
    let pager = Pager::new();
    configure_pager(&pager, cfg);
    if !configure_tty_sink(&pager) {
        // No interactive sink to draw on; drop the text.
        return;
    }
    let _ = pager.set_text(text);
    let _ = minus::dynamic_paging(pager);
}

/// The `minus` graphics backend equivalent to the configured protocol.
///
/// `minus` has no detection mode, so [`ImageProtocol::Auto`] and
/// [`ImageProtocol::None`] fall back to the universally supported halfblocks;
/// callers resolve `Auto` first and skip `None`.
#[cfg(all(feature = "pager", feature = "image"))]
pub(crate) const fn to_minus_protocol(
    protocol: matchmaker::config::ImageProtocol,
) -> minus::ImageProtocol {
    use matchmaker::config::ImageProtocol as P;
    match protocol {
        P::Sixel => minus::ImageProtocol::Sixel,
        P::Kitty => minus::ImageProtocol::Kitty,
        P::Iterm2 => minus::ImageProtocol::Iterm2,
        P::Halfblocks | P::Auto | P::None => minus::ImageProtocol::Halfblocks,
    }
}

/// The `minus` graphics backend for a configured protocol, or `None` when
/// images are disabled. [`ImageProtocol::Auto`] is resolved by probing the
/// terminal once, falling back to halfblocks.
#[cfg(all(feature = "pager", feature = "image"))]
pub(super) fn resolve_minus_protocol(
    protocol: matchmaker::config::ImageProtocol,
) -> Option<minus::ImageProtocol> {
    match protocol {
        matchmaker::config::ImageProtocol::None => None,
        matchmaker::config::ImageProtocol::Auto => Some(to_minus_protocol(
            matchmaker::tui::query_image(Duration::from_millis(100))
                .unwrap_or(matchmaker::config::ImageProtocol::Halfblocks),
        )),
        resolved => Some(to_minus_protocol(resolved)),
    }
}

/// Show a single image fullscreen in `minus`, focused so the image keys act on
/// it immediately: a basic image viewer.
///
/// Nothing is drawn for [`ImageProtocol::None`].
#[cfg(all(feature = "pager", feature = "image"))]
pub(crate) fn minus_image(
    image: minus::Image,
    protocol: matchmaker::config::ImageProtocol,
    cfg: &PagerConfig,
) {
    let Some(protocol) = resolve_minus_protocol(protocol) else {
        return;
    };

    let pager = Pager::new();
    configure_pager_with(&pager, cfg, true);
    if !configure_tty_sink(&pager) {
        return;
    }
    let _ = pager.set_image_protocol(protocol);
    // The page holds one image and nothing else: line numbers only shift it,
    // and wrapping would stop a zoomed image from being panned horizontally.
    let _ = pager.set_line_numbers(LineNumbers::Disabled);
    let _ = pager.horizontal_scroll(true);
    let _ = pager.set_text(" ");
    let _ = pager.replace_with_image(0..1, image);
    let _ = pager.set_image_focus(true);
    let _ = minus::dynamic_paging(pager);
}

/// Feed static text to the external pager on the controlling tty.
pub(super) fn external_text(text: &str) {
    let Some(pager_path) = resolve_pager() else {
        log::error!("ShowPreview: no pager found (set MM_PAGER or $PAGER)");
        return;
    };

    let mut pager = match Command::new(pager_path.clone())
        .stdin(Stdio::piped())
        .stdout(tty_or_inherit())
        .env("PG_FORCE_TTY", "true")
        .spawn()
    {
        Ok(pager) => pager,
        Err(e) => {
            log::error!("ShowPreview: failed to spawn pager {pager_path:?}: {e}");
            return;
        }
    };
    if let Some(mut stdin) = pager.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
        let _ = stdin.flush();
    }
    match pager.wait() {
        Ok(status) => info!("ShowPreview: pager {pager_path:?} exited with {status}"),
        Err(e) => log::error!("ShowPreview: failed waiting for pager {pager_path:?}: {e}"),
    }
}

/// Resolve the external pager executable: `MM_PAGER` -> `$PAGER` -> `less` ->
/// `more`.
fn resolve_pager() -> Option<OsString> {
    for name in ["MM_PAGER", "PAGER"] {
        if let Some(pager) = env::var_os(name).filter(|p| !p.is_empty()) {
            return Some(pager);
        }
    }
    for name in ["less", "more"] {
        if let Ok(path) = which::which(name) {
            return Some(path.into_os_string());
        }
    }
    None
}

#[cfg(all(test, feature = "pager", feature = "image"))]
mod tests {
    use super::to_minus_protocol;
    use matchmaker::config::ImageProtocol;

    #[test]
    fn to_minus_protocol_maps_every_protocol() {
        assert_eq!(
            to_minus_protocol(ImageProtocol::Sixel),
            minus::ImageProtocol::Sixel
        );
        assert_eq!(
            to_minus_protocol(ImageProtocol::Kitty),
            minus::ImageProtocol::Kitty
        );
        assert_eq!(
            to_minus_protocol(ImageProtocol::Iterm2),
            minus::ImageProtocol::Iterm2
        );
        assert_eq!(
            to_minus_protocol(ImageProtocol::Halfblocks),
            minus::ImageProtocol::Halfblocks
        );
    }

    #[test]
    fn to_minus_protocol_falls_back_to_halfblocks() {
        assert_eq!(
            to_minus_protocol(ImageProtocol::Auto),
            minus::ImageProtocol::Halfblocks
        );
        assert_eq!(
            to_minus_protocol(ImageProtocol::None),
            minus::ImageProtocol::Halfblocks
        );
    }

    #[test]
    fn locked_image_register_unbinds_focus_toggle() {
        let pager = minus::Pager::new();
        let cfg = crate::config::PagerConfig::default();
        let locked = super::build_input_register(&pager, &cfg, true);
        let unlocked = super::build_input_register(&pager, &cfg, false);

        let locked_help = locked.help_text().screen;
        let unlocked_help = unlocked.help_text().screen;
        assert!(unlocked_help.contains("focus image"));
        assert!(!locked_help.contains("focus image"));
        assert!(locked_help.contains("zoom in image"));
    }
}
