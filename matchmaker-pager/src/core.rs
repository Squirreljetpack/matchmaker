//! Pager setup and the entry points that page text or a child process.

use std::io::IsTerminal;
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Cursor, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex, OnceLock, atomic::AtomicBool},
    thread,
    time::{Duration, Instant},
};

#[cfg(feature = "minus")]
use std::sync::atomic::Ordering;

#[cfg(unix)]
use cba::broc::TTY_HANDLE;
use cba::broc::tty_or_inherit;
use log::info;

use crate::config::PagerConfig;

#[cfg(feature = "bat")]
use crate::bat::{LineWindowReader, spawn_bat};

#[cfg(feature = "minus")]
use minus::{LineNumbers, Pager, hooks::Hook, input::InputEvent};

/// Callback the pager uses to put text on the host clipboard.
#[cfg(feature = "minus")]
pub type CopyFn = Arc<dyn Fn(&str) + Send + Sync>;

#[cfg(feature = "minus")]
static DEFAULT_COPY_FN: OnceLock<CopyFn> = OnceLock::new();

/// Install a process-wide default clipboard writer used by [`configure_pager`]
/// and all pager entry points when no explicit callback is passed.
#[cfg(feature = "minus")]
pub fn set_default_copy_fn(copy_fn: CopyFn) {
    let _ = DEFAULT_COPY_FN.set(copy_fn);
}

/// The clipboard writer used when the caller does not inject one: the
/// process-wide hook set via [`set_default_copy_fn`], otherwise OSC 52 with
/// the `osc52` feature, otherwise a no-op.
#[cfg(feature = "minus")]
pub(crate) fn default_copy_fn() -> CopyFn {
    if let Some(copy_fn) = DEFAULT_COPY_FN.get() {
        return Arc::clone(copy_fn);
    }
    #[cfg(feature = "osc52")]
    return Arc::new(|text: &str| {
        let _ = crate::osc52::set_host_clipboard_universal(text);
    });
    #[cfg(not(feature = "osc52"))]
    Arc::new(|_: &str| {})
}

/// Common pager configuration: line numbers, follow mode, line wrap,
/// smart case, prompt, and the no-op `PostPagerExit` id-1 hook that keeps `q`
/// from exiting the whole process (it is pre-populated by minus with a
/// callback that exits the app; the former `set_exit_strategy(PagerQuit)` is
/// deprecated).
#[cfg(feature = "minus")]
pub fn configure_pager(pager: &Pager, cfg: &PagerConfig) {
    configure_pager_with(pager, cfg, false, default_copy_fn());
}

/// Like [`configure_pager`], with a caller-supplied clipboard writer.
///
/// `lock_image_mode` starts the pager focused on an image and removes the key
/// that leaves image mode, for the standalone image viewer.
#[cfg(feature = "minus")]
pub fn configure_pager_with(
    pager: &Pager,
    cfg: &PagerConfig,
    lock_image_mode: bool,
    copy_fn: CopyFn,
) {
    let _ = pager.set_line_numbers(if cfg.line_numbers {
        LineNumbers::Enabled
    } else {
        LineNumbers::Disabled
    });
    if cfg.follow {
        let _ = pager.follow_output(true);
    }
    if !cfg.wrap {
        let _ = pager.horizontal_scroll(true);
    }
    let prompt = cfg
        .prompt
        .clone()
        .unwrap_or_else(|| "alt-h for help, q to quit".to_string());
    let _ = pager.set_prompt(prompt);
    let _ = pager.set_smart_case(cfg.smart_case);

    let input_register = build_input_register(pager, cfg, lock_image_mode, &copy_fn);
    let _ = pager.set_input_classifier(Box::new(input_register));

    let _ = pager.remove_hook(Hook::PostPagerExit, 1);
    let _ = pager.add_hook(Hook::PostPagerExit, 1, Box::new(|_| {}));
}

/// The key bindings layered over minus's defaults: Alt-h help, Alt-w wrap, the
/// optional horizontal mouse scroll, the `i`-gated image controls, and copy.
#[cfg(feature = "minus")]
pub fn build_input_register(
    pager: &Pager,
    cfg: &PagerConfig,
    lock_image_mode: bool,
    copy_fn: &CopyFn,
) -> minus::input::HashedEventRegister<std::collections::hash_map::RandomState> {
    // Default bindings plus the Alt-h help binding.
    let mut input_register = minus::input::HashedEventRegister::default();
    input_register.add_help_key(&[]);
    // `alt-w` mirrors the results list's wrap toggle; minus's default is `ctrl-h`.
    input_register.add_described_key_events(&["m-w"], "toggle line wrap", |_, ps| {
        InputEvent::HorizontalScroll(!ps.screen.line_wrapping())
    });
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
    let copy_fn = Arc::clone(copy_fn);
    if cfg.copy_on_select {
        input_register.add_mouse_events(&["left:up"], move |_, ps| {
            if ps.selection.is_some()
                && ps.selection != ps.selection_anchor
                && let Some(text) = ps.extract_selection()
            {
                copy_fn(&text);
                let _ = toast_pager.send_toast("Copied!");
            }
            InputEvent::ClearSelection
        });
    } else {
        let copy_fn = Arc::clone(&copy_fn);
        input_register.add_copy_key(&["y"], move |text| {
            copy_fn(text);
            let _ = toast_pager.send_toast("Copied!");
        });
        let _ = pager.set_selection_hint("y to copy, Esc to clear");
    }
    input_register
}

/// Open a writable handle to the controlling terminal (`/dev/tty` on Unix,
/// `CONOUT$` on Windows).
fn open_tty_output() -> Option<File> {
    #[cfg(unix)]
    {
        TTY_HANDLE.as_ref().and_then(|tty| tty.try_clone().ok())
    }
    #[cfg(windows)]
    {
        // `CONOUT$` is the active console screen buffer. `read(true)` grants
        // `GENERIC_READ`, which `GetConsoleMode` (`crossterm::tty::IsTty`)
        // requires in order to recognize the handle as a terminal.
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("CONOUT$")
            .ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

/// Whether the interactive `minus` pager can run: stdout is a terminal, the
/// controlling tty (`/dev/tty` on Unix, `CONOUT$` on Windows) is available as
/// an output sink, or stderr is a terminal. Always `false` without the `minus`
/// feature.
pub fn minus_available() -> bool {
    cfg!(feature = "minus")
        && (std::io::stdout().is_terminal()
            || open_tty_output().is_some()
            || std::io::stderr().is_terminal())
}

/// Point the pager at the controlling tty (or stderr if unavailable) when
/// stdout is redirected; otherwise keep minus's default stdout sink, which the
/// caller verified is a terminal. Returns `false` only when a tty sink was
/// needed but could not be set up.
#[cfg(feature = "minus")]
pub fn configure_tty_sink(pager: &Pager) -> bool {
    if std::io::stdout().is_terminal() {
        return true;
    }
    if let Some(tty) = open_tty_output()
        && pager.set_output_sink(tty).is_ok()
    {
        return true;
    }
    std::io::stderr().is_terminal() && pager.set_output_sink(std::io::stderr()).is_ok()
}

/// Stream `stdout` into an interactive `minus` pager, killing the child when
/// the user quits early. The pager starts immediately and output streams in
/// live.
#[cfg(feature = "minus")]
pub fn minus_page(stdout: ChildStdout, child: Child, cfg: &PagerConfig) {
    minus_stream_child(stdout, child, cfg, |pager, chunk| match chunk {
        Some(chunk) => pager.push_str(String::from_utf8_lossy(chunk)).is_ok(),
        None => true,
    });
}

/// The child-stream driver behind [`minus_page`]: pager and TTY sink setup, the
/// pager-exit kill hook, and the `read_until(b'\n')` loop. `feed` receives every
/// chunk as it arrives and a final `None` at EOF, whose result is ignored;
/// returning `false` from a chunk stops the loop once the pager has quit.
#[cfg(feature = "minus")]
pub(crate) fn minus_stream_child(
    stdout: ChildStdout,
    child: Child,
    cfg: &PagerConfig,
    mut feed: impl FnMut(&Pager, Option<&[u8]>) -> bool,
) {
    let pager = Pager::new();
    configure_pager(&pager, cfg);
    if !configure_tty_sink(&pager) {
        // The controlling tty went away between the availability check and the
        // clone: drain the output rather than corrupting a redirected stdout,
        // then reap the command.
        let _ = std::io::copy(&mut BufReader::new(stdout), &mut std::io::sink());
        wait_with_timeout(child, Duration::from_secs(5));
        return;
    }

    // Kill the child when the user quits the pager early; it is reaped below
    // once its stdout closes.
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
    let mut chunk = Vec::new();
    loop {
        chunk.clear();
        match stdout.read_until(b'\n', &mut chunk) {
            Ok(0) => break, // EOF: the child finished (or was killed)
            Ok(_) => {
                // The channel closes when the pager quits; stop feeding.
                if !feed(&pager, Some(&chunk)) {
                    break;
                }
            }
            Err(e) => {
                log::error!("failed reading paged output: {e}");
                break;
            }
        }
    }

    let _ = feed(&pager, None);
    let _ = pager_thread.join();
    // Reap the child: it either finished or was killed above.
    if let Some(child) = child_handle.lock().unwrap().take() {
        wait_with_timeout(child, Duration::from_secs(5));
    }
}

/// Pipe `stdout` into the external pager chain `MM_PAGER -> $PAGER -> less ->
/// more`. The pager displays on the controlling tty (`/dev/tty` when
/// available) so a redirected stdout is not polluted with pager UI.
pub fn external_pager(stdout: ChildStdout, child: Child) {
    let Some(mut cmd) = resolve_pager() else {
        log::error!("no pager found (set MM_PAGER or $PAGER)");
        return;
    };
    let desc = format!("{cmd:?}");

    let mut pager = match cmd
        .stdin(Stdio::from(stdout))
        .stdout(tty_or_inherit())
        .env("PG_FORCE_TTY", "true")
        .spawn()
    {
        Ok(pager) => pager,
        Err(e) => {
            log::error!("failed to spawn pager {desc}: {e}");
            return;
        }
    };
    match pager.wait() {
        Ok(status) => info!("pager {desc} exited with {status}"),
        Err(e) => log::error!("failed waiting for pager {desc}: {e}"),
    }
    // The child likely SIGPIPEd once the pager finished; reap it.
    wait_with_timeout(child, Duration::from_secs(5));
}

/// Page static text (e.g. a `Set` preview payload) fullscreen; no command
/// runs. With the `minus` feature plus an interactive sink (a terminal stdout
/// or `/dev/tty`) this uses `minus`; otherwise the text is fed to the external
/// pager on the controlling tty.
pub fn page_text(text: &str, cfg: &PagerConfig) {
    #[cfg(not(feature = "minus"))]
    let _ = cfg;
    if minus_available() {
        #[cfg(feature = "minus")]
        return minus_text(text, cfg);
    }
    external_text(text);
}

/// Page static text in an interactive `minus` pager on the current thread.
#[cfg(feature = "minus")]
pub fn minus_text(text: &str, cfg: &PagerConfig) {
    let pager = Pager::new();
    configure_pager(&pager, cfg);
    if !configure_tty_sink(&pager) {
        // No interactive sink to draw on; drop the text.
        return;
    }
    let _ = pager.set_text(text);
    let _ = minus::dynamic_paging(pager);
}

/// Options controlling scroll position, follow mode, and the line window used
/// when there is no interactive pager to scroll.
#[derive(Default)]
pub struct PagerOpts {
    /// 0-indexed line to scroll to on open (interactive pager only).
    pub scroll_to: Option<usize>,
    /// Auto-scroll to the bottom as content arrives (follow / live-tail mode).
    pub follow: bool,
    /// Cancellation flag shared with a [`crate::tail::FileTailer`]; the
    /// `PostPagerExit` hook sets it to stop the tailer when the pager quits.
    pub stop: Option<Arc<AtomicBool>>,
    /// Line window for the no-bat non-terminal fallback: `(start, end)` where
    /// both are 1-based and `end = None` means read to EOF.
    pub fallback_range: Option<(usize, Option<usize>)>,
    /// Override interactive vs stdout-dump mode (`PG_INTERACTIVE`): `Some(true)`
    /// forces interactive paging on `/dev/tty` (or stderr) and fails if
    /// unavailable, `Some(false)` always dumps to stdout, and `None` probes
    /// whether stdout is a terminal.
    pub interactive: Option<bool>,
}

/// Page a spawned child's stdout, killing the child if the user quits early.
///
/// `bat` colorizes the stream first when it holds args and the binary exists.
/// Returns whether the child exited successfully before the pipe closed
/// (`false` on empty output, early quit, or a killed child).
pub fn page_child(
    mut child: Child,
    cfg: &PagerConfig,
    bat: Option<Vec<String>>,
) -> io::Result<bool> {
    let stdout = child
        .stdout
        .take()
        .expect("paged child stdout must be piped");
    page_inner(
        Ok(Box::new(stdout)),
        Some(child),
        true,
        cfg,
        bat,
        PagerOpts::default(),
    )
}

/// Page any reader (no child). `force_tty = false` probes stdout: a terminal
/// gets the interactive pager, a pipe or file is passed straight through.
/// Returns whether the stream was non-empty.
pub fn page_reader<R: Read + Send + 'static>(
    r: R,
    force_tty: bool,
    cfg: &PagerConfig,
    bat: Option<Vec<String>>,
    opts: PagerOpts,
) -> io::Result<bool> {
    page_inner(Ok(Box::new(r)), None, force_tty, cfg, bat, opts)
}

/// Page a file to the current process's stdout. The path goes to bat directly
/// (no first-line gate — the file is known to exist). Returns whether the file
/// rendered; `Err` when it cannot be opened and `Ok(false)` when bat fails to
/// render it.
pub fn page_file(
    path: &Path,
    cfg: &PagerConfig,
    bat: Option<Vec<String>>,
    opts: PagerOpts,
) -> io::Result<bool> {
    page_inner(Err(path.to_path_buf()), None, false, cfg, bat, opts)
}

/// The pager input is either a stream (`Ok`) or a file path (`Err`).
///
/// Stream input: the first-line gate runs here — never start a pager on empty
/// output. In follow mode the gate is skipped: a tailed stream can stay idle
/// for a long time, and the pager pages whatever arrives later. Bat receives
/// the stream on stdin.
///
/// Path input: the gate is skipped — the path is passed to bat directly (bat
/// opens the file itself, so language detection works); without bat (or when it
/// fails to spawn) the file is opened in-process. A path that cannot be opened
/// is `Err`.
fn page_inner(
    input: Result<Box<dyn Read + Send>, PathBuf>,
    child: Option<Child>,
    force_tty: bool,
    cfg: &PagerConfig,
    bat: Option<Vec<String>>,
    opts: PagerOpts,
) -> io::Result<bool> {
    #[cfg(not(feature = "minus"))]
    let _ = cfg;

    let force_interactive = force_tty || opts.interactive == Some(true);
    let interactive = if force_tty {
        true
    } else {
        opts.interactive
            .unwrap_or_else(|| std::io::stdout().is_terminal())
    };

    let (bat_child, mut feed) = match input {
        Ok(reader) => {
            let mut buf = BufReader::new(reader);
            let raw: Box<dyn Read + Send> = if opts.follow {
                Box::new(buf)
            } else {
                let mut first_line = String::new();
                if buf.read_line(&mut first_line)? == 0 {
                    // Empty output: never start a pager. The stream ended, so the
                    // child either exited or closed its stdout; reap it rather
                    // than dropping the handle.
                    if let Some(child) = child {
                        wait_with_timeout(child, Duration::from_secs(5));
                    }
                    return Ok(false);
                }
                Box::new(Cursor::new(first_line.into_bytes()).chain(buf))
            };
            window_unless_bat(
                pipe_through_bat(raw, None, bat),
                opts.fallback_range,
                interactive,
            )
        }
        Err(path) => {
            let raw = open_source(&path)?;
            window_unless_bat(
                pipe_through_bat(raw, Some(&path), bat),
                opts.fallback_range,
                interactive,
            )
        }
    };

    let cmd_child = Arc::new(Mutex::new(child));
    let bat_child = Arc::new(Mutex::new(bat_child));

    #[cfg(feature = "minus")]
    if interactive {
        return page_tty(feed, &cmd_child, &bat_child, force_interactive, cfg, opts);
    }

    if force_interactive {
        log::error!("pager: interactive mode requested without the minus feature");
        let _ = child_status(&cmd_child, &bat_child);
        if opts.interactive == Some(true) {
            return Err(io::Error::other(
                "PG_INTERACTIVE=true requires the minus feature",
            ));
        }
        return Ok(false);
    }

    // stdout is not a terminal (or PG_INTERACTIVE=false): stream straight
    // through (bat-colored when bat ran).
    let mut stdout = io::stdout().lock();
    io::copy(&mut feed, &mut stdout)?;
    stdout.flush()?;
    // Reap children still around; they exit as the pipe closed.
    Ok(child_status(&cmd_child, &bat_child))
}

/// Open `path` as the pager's read source.
fn open_source(path: &Path) -> io::Result<Box<dyn Read + Send>> {
    File::open(path)
        .inspect_err(|e| log::error!("pager: cannot open {}: {e}", path.display()))
        .map(|f| Box::new(f) as Box<dyn Read + Send>)
}

/// Feed `source` through bat when args are given and the binary is installed.
/// A path is handed to bat so it can detect the language; without one the
/// stream is copied to bat's stdin on a writer thread, so a failed spawn can
/// fall back to the raw source.
#[cfg(feature = "bat")]
fn pipe_through_bat(
    source: Box<dyn Read + Send>,
    path: Option<&Path>,
    bat: Option<Vec<String>>,
) -> (Option<Child>, Box<dyn Read + Send>) {
    let Some(opts) = bat.filter(|_| cba::broc::has_any(&["batcat", "bat"]).is_some()) else {
        return (None, source);
    };
    match spawn_bat(opts, path) {
        Ok((child, mut stdin, stdout)) => {
            if path.is_none() {
                let mut source = source;
                thread::spawn(move || {
                    let _ = io::copy(&mut source, &mut stdin);
                });
            }
            (Some(child), Box::new(stdout))
        }
        Err(e) => {
            log::error!("pager: failed spawning bat: {e}");
            (None, source)
        }
    }
}

/// Without the `bat` feature the source is paged as-is.
#[cfg(not(feature = "bat"))]
fn pipe_through_bat(
    source: Box<dyn Read + Send>,
    _path: Option<&Path>,
    _bat: Option<Vec<String>>,
) -> (Option<Child>, Box<dyn Read + Send>) {
    (None, source)
}

/// Apply the non-terminal line window to the source, unless bat already did the
/// windowing (proven by its child being present).
fn window_unless_bat(
    (child, source): (Option<Child>, Box<dyn Read + Send>),
    range: Option<(usize, Option<usize>)>,
    interactive: bool,
) -> (Option<Child>, Box<dyn Read + Send>) {
    if child.is_some() {
        return (child, source);
    }
    (child, apply_fallback_window(source, range, interactive))
}

/// Wrap `raw` in a [`LineWindowReader`] when `range` is set and output is
/// non-interactive. Otherwise returns `raw` unchanged.
fn apply_fallback_window(
    raw: Box<dyn Read + Send>,
    range: Option<(usize, Option<usize>)>,
    interactive: bool,
) -> Box<dyn Read + Send> {
    #[cfg(feature = "bat")]
    if !interactive && let Some((start, end)) = range {
        return Box::new(LineWindowReader::new(BufReader::new(raw), start, end));
    }
    #[cfg(not(feature = "bat"))]
    let _ = (range, interactive);
    raw
}

/// Reap the still-present children and report whether the paged output
/// completed: the command child's exit status when one was spawned, else the
/// bat child's. `false` when that child was killed (early quit or timeout) or
/// exited non-zero; `true` when there is no child to wait on.
fn child_status(cmd_child: &Mutex<Option<Child>>, bat_child: &Mutex<Option<Child>>) -> bool {
    if let Some(child) = cmd_child.lock().unwrap().take() {
        return reap_child(child, Duration::from_secs(5));
    }
    // Include bat's exit status when no command child exists so that missing
    // files propagate errors.
    if let Some(child) = bat_child.lock().unwrap().take() {
        return reap_child(child, Duration::from_secs(5));
    }
    true
}

/// Poll `child`'s exit status for up to `timeout`, then kill it; returns whether
/// it exited successfully.
fn reap_child(mut child: Child, timeout: Duration) -> bool {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                log::error!("pager: failed polling child status: {e}");
                return false;
            }
        }
    }
}

/// Kill a still-running child in `slot` without reaping it, leaving the
/// [`Child`] in place so the caller can reap it and read its exit status.
#[cfg(feature = "minus")]
fn kill_child(slot: &Mutex<Option<Child>>) {
    if let Some(child) = slot.lock().unwrap().as_mut() {
        let _ = child.kill();
    }
}

/// Interactive minus. With `force_tty` the output sink is `/dev/tty` (or
/// `stderr` when `/dev/tty` is unavailable); otherwise minus keeps its default
/// stdout sink, which the caller verified is a terminal. Streams feed
/// incrementally.
///
/// `follow` auto-scrolls to the bottom as content arrives. `scroll_to` jumps to
/// that 0-indexed line once the pager holds enough content for the line to sit
/// at the top of the display; end of input settles a still-pending jump on the
/// last page. `stop` is set on pager exit to cancel a running tailer.
#[cfg(feature = "minus")]
fn page_tty(
    mut source: Box<dyn Read + Send>,
    cmd_child: &Arc<Mutex<Option<Child>>>,
    bat_child: &Arc<Mutex<Option<Child>>>,
    force_tty: bool,
    cfg: &PagerConfig,
    opts: PagerOpts,
) -> io::Result<bool> {
    let pager = Pager::new();
    configure_pager(&pager, cfg);
    if opts.follow {
        let _ = pager.follow_output(true);
    }
    if force_tty && !configure_tty_sink(&pager) {
        // No /dev/tty or terminal stderr: don't run minus; drain, reap children,
        // and report failure.
        log::error!("pager: tty requested but no interactive sink is available; dropping output");
        io::copy(&mut source, &mut io::sink())?;
        let _ = child_status(cmd_child, bat_child);
        if opts.interactive == Some(true) {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "PG_INTERACTIVE=true: no interactive TTY is available",
            ));
        }
        return Ok(false);
    }
    install_exit_hooks(&pager, cmd_child, bat_child, opts.stop);

    // The pager starts empty; jumping now would be clamped to whatever little
    // has been pushed yet. Minus applies the request once the target line has a
    // full page below it.
    if let Some(target) = opts.scroll_to {
        let _ = pager.go_to_line_when_ready(target);
    }

    let pager_for_thread = pager.clone();
    let pager_thread = thread::spawn(move || minus::dynamic_paging(pager_for_thread));

    let mut feed = BufReader::new(source);
    let mut line = String::new();
    loop {
        line.clear();
        match feed.read_line(&mut line) {
            Ok(0) => break, // EOF: the command finished (or was killed)
            Ok(_) => {
                if pager.push_str(line.clone()).is_err() {
                    break; // pager quit; stop feeding
                }
            }
            Err(e) => {
                log::error!("pager: failed reading output: {e}");
                break;
            }
        }
    }
    drop(feed);
    // A target within the final page never gets a full page below it, so the
    // deferred request above is still pending: end_data settles it, clamped to
    // the last page.
    let _ = pager.end_data();
    let paged_ok = pager_thread.join().is_ok_and(|res| res.is_ok());

    let children_ok = child_status(cmd_child, bat_child);
    if !paged_ok && opts.interactive == Some(true) {
        return Err(io::Error::other(
            "PG_INTERACTIVE=true: interactive pager failed",
        ));
    }

    // The hook killed the children when the pager exited early; otherwise they
    // exited as the pipe closed. Reap them and report the command's exit
    // status.
    Ok(paged_ok && children_ok)
}

/// Kill the command/bat children and cancel a tailer when the pager exits.
/// [`configure_pager`] has already neutralized minus's own exit hook.
#[cfg(feature = "minus")]
fn install_exit_hooks(
    pager: &Pager,
    cmd_child: &Arc<Mutex<Option<Child>>>,
    bat_child: &Arc<Mutex<Option<Child>>>,
    stop: Option<Arc<AtomicBool>>,
) {
    let cmd_hook = cmd_child.clone();
    let bat_hook = bat_child.clone();
    let _ = pager.add_hook(
        Hook::PostPagerExit,
        2,
        Box::new(move |_| {
            kill_child(&cmd_hook);
            kill_child(&bat_hook);
        }),
    );
    if let Some(stop) = stop {
        let _ = pager.add_hook(
            Hook::PostPagerExit,
            3,
            Box::new(move |_| {
                stop.store(true, Ordering::Relaxed);
            }),
        );
    }
}

/// Feed static text to the external pager on the controlling tty.
pub fn external_text(text: &str) {
    let Some(mut cmd) = resolve_pager() else {
        log::error!("no pager found (set MM_PAGER or $PAGER)");
        return;
    };
    let desc = format!("{cmd:?}");

    let mut pager = match cmd
        .stdin(Stdio::piped())
        .stdout(tty_or_inherit())
        .env("PG_FORCE_TTY", "true")
        .spawn()
    {
        Ok(pager) => pager,
        Err(e) => {
            log::error!("failed to spawn pager {desc}: {e}");
            return;
        }
    };
    if let Some(mut stdin) = pager.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
        let _ = stdin.flush();
    }
    match pager.wait() {
        Ok(status) => info!("pager {desc} exited with {status}"),
        Err(e) => log::error!("failed waiting for pager {desc}: {e}"),
    }
}

/// Resolve the external pager command: `MM_PAGER` -> `$PAGER` -> `less` ->
/// `more`.
pub fn resolve_pager() -> Option<Command> {
    use cba::broc::CommandExt;

    let pager = cba::broc::has_any(&["$MM_PAGER", "$PAGER", "less", "more"])?;
    Command::from_cmdline(pager)
}

/// Wait for `child` to exit, giving up after `timeout`.
///
/// The child is reaped on its own thread; on timeout the handle is leaked
/// rather than joined forever.
pub fn wait_with_timeout(mut child: Child, timeout: Duration) {
    let start = Instant::now();
    let handle = thread::spawn(move || {
        let _ = child.wait();
    });

    while start.elapsed() < timeout {
        if handle.is_finished() {
            return;
        }

        thread::sleep(Duration::from_millis(10));
    }

    log::warn!("process did not exit within {timeout:?}");

    // there is a crate for this but for simplicity just forget about it
    // let _ = child.kill();
}

#[cfg(all(test, feature = "minus"))]
mod tty_tests {
    use minus::OutputSink;

    #[test]
    fn open_tty_output_reports_tty_when_available() {
        if let Some(tty) = super::open_tty_output() {
            assert!(
                OutputSink::is_tty(&tty),
                "open_tty_output handle must be recognized as a terminal by minus"
            );
        }
    }
}

#[cfg(all(test, feature = "minus", feature = "image"))]
mod tests {
    #[test]
    fn locked_image_register_unbinds_focus_toggle() {
        let pager = minus::Pager::new();
        let cfg = crate::config::PagerConfig::default();
        let copy_fn = super::default_copy_fn();
        let locked = super::build_input_register(&pager, &cfg, true, &copy_fn);
        let unlocked = super::build_input_register(&pager, &cfg, false, &copy_fn);

        let locked_help = locked.help_text().screen;
        let unlocked_help = unlocked.help_text().screen;
        assert!(unlocked_help.contains("focus image"));
        assert!(!locked_help.contains("focus image"));
        assert!(locked_help.contains("clear selection"));
    }
}
