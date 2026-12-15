use ansi_to_tui::IntoText;
use arc_swap::ArcSwap;
use cba::broc::{CommandExt, EnvVars};
use log::{debug, error, warn};
use ratatui::text::{Line, Text};
use std::io::BufReader;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch::{Receiver, Sender, channel};
use tokio::task::JoinHandle;

use super::{AppendOnly, Override, pty};
use crate::config::PreviewerConfig;
use crate::event::EventSender;
use crate::message::Event;
use crate::preview::Preview;
#[cfg(feature = "image")]
use crate::preview::image_header::HeaderParser;
use crate::utils::text::{scrub_line_styles, scrub_text_styles};

#[derive(Debug, Default, strum_macros::Display, Clone)]
pub enum PreviewMessage {
    Run(String, EnvVars),
    Set(Text<'static>),
    Unset,
    #[default]
    Stop,
    Pause,
    Unpause,
}

#[derive(Debug)]
pub struct Previewer {
    /// The receiver for [`PreviewMessage`]'s.
    rx: Receiver<PreviewMessage>,
    /// Storage for newline-terminated preview command output
    lines: AppendOnly<Line<'static>>,
    /// Storage for trailing un-terminated line of preview command output
    last_line: Arc<ArcSwap<Option<Line<'static>>>>,
    /// Storage for preview override (text or image)
    override_: Arc<Mutex<Override>>,
    /// Bumped whenever the previewer starts showing something else.
    generation: Arc<AtomicUsize>,

    paused: bool,
    /// Maintain a queue of child processes to improve cleanup reliability
    procs: Vec<Child>,
    /// The currently executing child process
    current: Option<(Child, JoinHandle<()>)>,

    pub config: PreviewerConfig,
    last: String,
    /// Event loop controller
    event_controller_tx: Option<EventSender>,
}

impl Previewer {
    pub fn new(config: PreviewerConfig) -> (Self, Sender<PreviewMessage>) {
        let (tx, rx) = channel(PreviewMessage::Stop);

        let new = Self {
            rx,
            lines: AppendOnly::new(),
            last_line: Default::default(),
            override_: Default::default(),
            generation: Default::default(),
            paused: false,

            procs: Vec::new(),
            current: None,

            config,
            last: Default::default(),
            event_controller_tx: None,
        };

        (new, tx)
    }

    pub fn view(&self) -> Preview {
        Preview::new(
            self.lines.clone(),
            self.last_line.clone(),
            self.override_.clone(),
            self.generation.clone(),
        )
    }

    /// Wake the renderer: what the preview shows changed.
    // We don't need to check whether we have been superseded
    // since this is not called off thread
    fn signal_dirty(&self) {
        if let Some(event_tx) = &self.event_controller_tx {
            let _ = event_tx.send(Event::PreviewFinished);
        }
    }

    pub fn set_override(&self, value: Override) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.override_.lock() {
            *guard = value;
            self.signal_dirty();
        }
    }

    pub fn set_text(&self, text: Text<'static>) {
        self.set_override(Override::Text(text));
    }

    pub fn clear_override(&self) {
        self.set_override(Override::None);
    }

    fn clear_preview(&mut self) {
        self.lines.clear();
        self.last_line.store(Default::default());
        self.clear_override();
        self.last.clear();
    }

    pub fn has_override(&self) -> bool {
        let guard = self.override_.lock();
        guard.is_ok_and(|s| s.is_set())
    }

    fn parse_slice(valid_bytes: &[u8], try_lossy: bool, cmd_str: &str) -> Option<Text<'static>> {
        // better would be to look for utf-8 valid up to, then parse into Lines with utf-8-unchecked
        match valid_bytes.into_text() {
            Ok(mut text) => {
                scrub_text_styles(&mut text);
                Some(text)
            }
            Err(e) => {
                if try_lossy {
                    warn!("Error displaying {cmd_str} (falling back to lossy): {e:?}");
                    let lines = valid_bytes
                        .strip_suffix(b"\n")
                        .unwrap_or(valid_bytes)
                        .split(|b| *b == b'\n')
                        .map(|bytes| Line::from(String::from_utf8_lossy(bytes).into_owned()));
                    Some(Text::from_iter(lines))
                } else {
                    error!("Error displaying {cmd_str}: {e:?}");
                    None
                }
            }
        }
    }

    pub async fn run(mut self) -> Result<(), Vec<Child>> {
        let mut pending_clear: Option<tokio::time::Instant> = None;

        loop {
            match pending_clear {
                Some(deadline) => {
                    tokio::select! {
                        res = self.rx.changed() => {
                            if res.is_err() {
                                break;
                            }
                        }
                        _ = tokio::time::sleep_until(deadline) => {
                            pending_clear = None;
                            self.clear_preview();
                            continue;
                        }
                    }
                }
                None => {
                    if self.rx.changed().await.is_err() {
                        break;
                    }
                }
            }

            let mut m = self.rx.borrow_and_update().clone();

            if self.config.trim_commands
                && let PreviewMessage::Run(cmd, _) = &mut m
            {
                *cmd = cmd.trim().to_string();
            }

            log::trace!("Previewer received: {m:?}");

            if let PreviewMessage::Run(cmd, _) = &m {
                if !self.config.always_trigger && &self.last == cmd {
                    pending_clear = None;
                    // self.signal_dirty();
                    continue;
                }

                if self.config.debounce_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(self.config.debounce_ms)).await;
                }

                while self.procs.len() >= self.config.max_procs {
                    self.prune_procs();
                    if self.procs.len() < self.config.max_procs {
                        break;
                    }

                    log::error!(
                        "too many zombie processes ({}), delaying preview update ({m:?}).",
                        self.procs.len()
                    );
                    let sleep = self.config.debounce_ms.max(10);
                    tokio::time::sleep(Duration::from_millis(sleep)).await;

                    if self.rx.has_changed().unwrap_or(false) {
                        break;
                    }
                }

                if self.rx.has_changed().unwrap_or(false) {
                    continue;
                }
            }

            if !self.procs.is_empty() {
                debug!("procs: {:?}", self.procs);
            }

            {
                match m {
                    PreviewMessage::Pause => {
                        self.paused = true;
                        continue;
                    }
                    PreviewMessage::Unpause => {
                        self.paused = false;
                        continue;
                    }
                    _ if self.paused => {
                        continue;
                    }
                    PreviewMessage::Set(s) => {
                        pending_clear = None;
                        self.set_text(s.clone());
                        self.last.clear();
                        continue;
                    }
                    PreviewMessage::Unset => {
                        pending_clear = None;
                        self.clear_override();
                        self.last.clear();
                        continue;
                    }
                    _ => {}
                }
            }

            self.generation.fetch_add(1, Ordering::Relaxed);
            self.dispatch_kill();

            match m {
                PreviewMessage::Run(cmd, variables) => {
                    pending_clear = None;
                    let delay_clear = self.config.delay_clear_ms > 0;
                    self.last = cmd.clone();
                    let mut cmd_builder = Command::from_script(&cmd, &self.config.shell);

                    cmd_builder
                        .stdout(Stdio::piped())
                        .stdin(Stdio::null())
                        .stderr(Stdio::null());

                    // report the preview's size to shells that derive it from the terminal
                    let pty_guard = pty::attach_stdin(&mut cmd_builder, &variables);

                    cmd_builder.envs(variables);

                    #[cfg(unix)]
                    {
                        use std::os::unix::process::CommandExt as _;
                        cmd_builder.process_group(0);
                    }

                    if !delay_clear {
                        self.lines.clear();
                        self.last_line.store(Default::default());
                        self.clear_override();
                    }

                    if let Some(event_tx) = &self.event_controller_tx {
                        let _ = event_tx.send(Event::PreviewStarted);
                    }

                    if let Some(mut child) = cmd_builder._spawn() {
                        if let Some(stdout) = child.stdout.take() {
                            let lines = self.lines.clone();
                            let mut guard = self.lines.read();
                            let last_line_shared = self.last_line.clone();
                            let override_ = self.override_.clone();

                            let mut last_line_guard = self.last_line.load_full();
                            let cmd_str = cmd.clone();
                            let generation = Generation {
                                counter: self.generation.clone(),
                                value: self.generation.load(Ordering::Relaxed),
                                event_tx: self.event_controller_tx.clone(),
                            };

                            let handle = tokio::task::spawn_blocking(move || {
                                // keep the terminal open while the command runs
                                let _pty = pty_guard;

                                let mut reader = BufReader::new(stdout);
                                let mut raw_buf = Vec::new();
                                let mut buf = [0u8; 8192];
                                let mut first = true;
                                #[cfg(feature = "image")]
                                let mut image = HeaderParser::new(self.config.images);
                                macro_rules! init {
                                    ($value:expr) => {{
                                        if first {
                                            lines.clear();
                                            last_line_shared.store(Default::default());

                                            #[allow(unused_assignments)]
                                            {
                                                last_line_guard = last_line_shared.load_full();
                                                guard = lines.read();
                                                first = false;
                                            }

                                            // we're trying to avoid case of generation is increased, and we override with a superseded token
                                            // probably solved with double-word CAS, but not worth it i think
                                            if generation.superseded(false) {
                                                return;
                                            }
                                            if let Ok(mut guard) = override_.lock() {
                                                *guard = $value;
                                            }
                                        }
                                    }};
                                }

                                while let Ok(n) = std::io::Read::read(&mut reader, &mut buf) {
                                    if n == 0 {
                                        break;
                                    }

                                    if generation.superseded(false) {
                                        return;
                                    }
                                    #[cfg(feature = "image")]
                                    match image.feed(&buf[..n], &mut raw_buf) {
                                        HeaderParser::Path { remaining: 0, .. }
                                        | HeaderParser::Inline { remaining: 0, .. } => {
                                            // only runs once due as decode transitions state to Text
                                            #[cfg(feature = "image")]
                                            match image.decode(generation.value).unwrap() {
                                                Ok(image) => {
                                                    init!(Override::Image(image));
                                                }
                                                Err(e) => {
                                                    error!(
                                                        "Failed to load image for {cmd_str}: {e}"
                                                    );
                                                    // or always continue on image decode failure?
                                                    if !self.config.try_lossy {
                                                        break;
                                                    }
                                                }
                                            }
                                        }
                                        HeaderParser::Text => init!(Override::None),
                                        _ => {
                                            continue;
                                        }
                                    }

                                    #[cfg(not(feature = "image"))]
                                    {
                                        raw_buf.extend_from_slice(&buf[..n]);
                                        init!(Override::None);
                                    }

                                    if let Some(pos) =
                                        raw_buf.iter().rposition(|&b| b == b'\n' || b == b'\r')
                                    {
                                        let (valid_bytes, rest) = raw_buf.split_at(pos + 1);
                                        let Some(text) = Self::parse_slice(
                                            valid_bytes,
                                            self.config.try_lossy,
                                            &cmd_str,
                                        ) else {
                                            generation.superseded(true);
                                            return;
                                        };

                                        for line in text {
                                            if generation.superseded(false) {
                                                return;
                                            }
                                            guard.push(line);
                                        }

                                        raw_buf = rest.to_vec();
                                    }

                                    let parsed_last_line = if raw_buf.is_empty() {
                                        None
                                    } else {
                                        let valid_up_to = match std::str::from_utf8(&raw_buf) {
                                            Ok(_) => raw_buf.len(),
                                            Err(e) => e.valid_up_to(),
                                        };
                                        if valid_up_to > 0 {
                                            match (&raw_buf[..valid_up_to]).into_text() {
                                                Ok(t) => {
                                                    let mut line = t.into_iter().next();
                                                    if let Some(line) = &mut line {
                                                        scrub_line_styles(line);
                                                    }
                                                    line
                                                }
                                                Err(_) => None, // not try_lossy because we don't want to flash incomplete ansi seq
                                            }
                                        } else {
                                            None
                                        }
                                    };

                                    // todo: implement custom parsing so we can parse to spans incrementally
                                    let next = Arc::new(parsed_last_line);
                                    last_line_shared
                                        .compare_and_swap(&last_line_guard, Arc::clone(&next));
                                    last_line_guard = next;
                                }

                                // An unfinished header is only an error when the output
                                // actually contained part of one; empty output is not.
                                #[cfg(feature = "image")]
                                if !matches!(image, HeaderParser::Sniffing) || !raw_buf.is_empty() {
                                    image.decode(generation.value).map(|s| {
                                        s.map_err(|e| {
                                            error!("Failed to load image for {cmd_str}: {e}")
                                        })
                                    });
                                }

                                // still need to trigger the clear if no lines read
                                if delay_clear {
                                    init!(Override::None);
                                }
                                generation.superseded(true);
                            });
                            self.current = Some((child, handle))
                        } else {
                            error!("Failed to get stdout of preview command: {cmd}");
                            self.signal_dirty();
                            self.clear_override();
                        }
                    } else {
                        error!("Failed to spawn preview command: {cmd}");
                        self.signal_dirty();
                        self.clear_override();
                    }
                }
                PreviewMessage::Stop => {
                    self.last.clear();
                    if self.config.delay_clear_ms > 1 {
                        pending_clear.get_or_insert_with(|| {
                            tokio::time::Instant::now()
                                + Duration::from_millis(self.config.delay_clear_ms)
                        });
                    } else {
                        pending_clear = None;
                        self.clear_preview();
                    }
                }
                _ => {}
            }

            self.prune_procs();
        }

        self.generation.fetch_add(1, Ordering::Relaxed);
        self.dispatch_kill();
        self.prune_procs();
        if self.procs.is_empty() {
            Ok(())
        } else {
            Err(std::mem::take(&mut self.procs))
        }
    }

    fn dispatch_kill(&mut self) {
        if let Some((mut child, old)) = self.current.take() {
            kill_child(&mut child);
            self.procs.push(child);

            drop(old);
        }
    }

    pub fn connect_controller(&mut self, event_controller_tx: EventSender) {
        self.event_controller_tx = Some(event_controller_tx)
    }

    fn prune_procs(&mut self) {
        self.procs.retain_mut(|child| match child.try_wait() {
            Ok(None) => {
                kill_child(child);
                true
            }
            Ok(Some(_)) => false,
            Err(e) => {
                warn!("Error waiting on child: {e}");
                true
            }
        });
    }
}

impl Drop for Previewer {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.dispatch_kill();
        self.prune_procs();
    }
}

struct Generation {
    counter: Arc<AtomicUsize>,
    value: usize,
    event_tx: Option<EventSender>,
}

impl Generation {
    /// Call before returning from the preview worker thread, or to check whether to return early.
    fn superseded(&self, returns_unconditionally: bool) -> bool {
        let superseded = self.value != self.counter.load(Ordering::SeqCst);
        if returns_unconditionally && !superseded // if superseded, a different thread will emit the PreviewFinished
            && let Some(event_tx) = &self.event_tx
        {
            let _ = event_tx.send(Event::PreviewFinished);
        }
        superseded
    }
}

fn kill_child(child: &mut Child) {
    let pid = child.id();

    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, kill};
        use nix::unistd::Pid;

        let pgid = Pid::from_raw(-(pid as i32));
        let _ = kill(pgid, Signal::SIGKILL);
    }
    let _ = child.kill();
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{style::Color, style::Style, text::Span};

    #[test]
    fn reset_backgrounds_are_transparent() {
        let mut text = Text::from(Line::from(Span::styled(
            "header",
            Style::default().bg(Color::Reset),
        )));
        scrub_text_styles(&mut text);
        assert_eq!(text.lines[0].spans[0].style.bg, None);
    }
}
