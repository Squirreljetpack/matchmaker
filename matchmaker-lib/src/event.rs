use crate::action::{Action, ActionExt, Actions, NullActionExt};
use crate::binds::{BindMap, BindMapExt, ResolvedBindMap, SimpleMouseEvent, TriggerKind};
use crate::message::{ActionFilter, BindDirective, Event, RenderCommand};
use crate::tui::ReplyFilter;
use anyhow::Result;
use arc_swap::ArcSwap;
use cba::bait::ResultExt;
use cba::bath::PathExt;
use cba::{_info, unwrap};
use crokey::{Combiner, KeyCombination, KeyCombinationFormat, key};
use crossterm::event::{
    Event as CrosstermEvent, EventStream, KeyModifiers, MouseEvent, MouseEventKind,
};
use futures::stream::StreamExt;
use log::{debug, error, info, warn};
use ratatui::layout::Rect;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::time::{self};

pub type RenderSender<A = NullActionExt> = mpsc::UnboundedSender<RenderCommand<A>>;
pub type EventSender = mpsc::UnboundedSender<Event>;
pub type BindSender<A> = mpsc::UnboundedSender<BindDirective<A>>;

/// How long the render side gets to restore the terminal before the process
/// exits regardless.
const TEARDOWN_GRACE: time::Duration = time::Duration::from_millis(2000);

pub struct EventLoop<A: ActionExt> {
    txs: Vec<RenderSender<A>>,
    tick_interval: time::Duration,
    tick_rate_override: Option<u8>,
    interval_dirty: bool,
    paused: bool,
    skip_ticks: [bool; 2],
    dirty: bool,

    binds: Arc<ArcSwap<ResolvedBindMap<A>>>,
    original_binds: BindMap<A>,
    action_filter: Option<ActionFilter<A>>,
    combiner: Combiner,
    fmt: KeyCombinationFormat,

    mouse_events: bool,
    shift_symbol_fallback: bool,
    scroll_debounce: time::Duration,
    scroll_buffer: Vec<MouseEvent>,
    scroll_deadline: Option<std::pin::Pin<Box<time::Sleep>>>,
    event_stream: Option<EventStream>,
    optional_stream: bool,
    reply_filter: ReplyFilter,

    rx: mpsc::UnboundedReceiver<Event>,
    controller_tx: mpsc::UnboundedSender<Event>,

    bind_rx: mpsc::UnboundedReceiver<BindDirective<A>>,
    bind_tx: BindSender<A>,

    key_file: Option<PathBuf>,
    current_task: Option<tokio::task::JoinHandle<Result<()>>>,
}

impl<A: ActionExt> std::fmt::Debug for EventLoop<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventLoop")
            .field("tick_interval", &self.tick_interval)
            .field("tick_rate_override", &self.tick_rate_override)
            .field("paused", &self.paused)
            .field("binds", &self.binds)
            .field(
                "action_filter",
                &self.action_filter.as_ref().map(|_| "<fn>"),
            )
            .finish_non_exhaustive()
    }
}

impl<A: ActionExt> Default for EventLoop<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A: ActionExt> EventLoop<A> {
    pub fn new() -> Self {
        let combiner = Combiner::default();
        let fmt = KeyCombinationFormat::default();
        let (controller_tx, controller_rx) = tokio::sync::mpsc::unbounded_channel();

        let (bind_tx, bind_rx) = tokio::sync::mpsc::unbounded_channel();

        Self {
            txs: vec![],
            tick_interval: time::Duration::from_millis(200),
            tick_rate_override: None,
            interval_dirty: false,
            skip_ticks: [false, true],
            paused: false,
            dirty: true,

            binds: Arc::new(ArcSwap::from_pointee(ResolvedBindMap::new())),
            original_binds: BindMap::new(),
            action_filter: None,
            combiner,
            fmt,
            event_stream: None, // important not to initialize it too early?
            optional_stream: false,
            reply_filter: ReplyFilter::default(),
            rx: controller_rx,
            controller_tx,

            mouse_events: false,
            shift_symbol_fallback: true,
            scroll_debounce: time::Duration::from_millis(0),
            scroll_buffer: Vec::new(),
            scroll_deadline: None,
            key_file: None,
            current_task: None,

            bind_rx,
            bind_tx,
        }
    }

    /// Runs the loop without creating a crossterm event stream; input events
    /// never arrive (the input future never resolves). Intended for headless
    /// runs (e.g. tests) where there is no terminal to read from.
    pub fn as_optional(mut self) -> Self {
        self.optional_stream = true;
        self
    }

    pub fn with_binds(binds: BindMap<A>) -> Self {
        let mut ret = Self::new();
        ret.original_binds = binds.clone();
        let mode = MODE.lock().unwrap();
        let resolved = binds.resolve_semantics(&mode);
        ret.binds = Arc::new(ArcSwap::from_pointee(resolved));
        #[cfg(not(debug_assertions))]
        log::trace!("Resolved with mode {mode:?}: {:?}", ret.binds);
        ret
    }

    pub fn record_last_key(&mut self, path: PathBuf) -> &mut Self {
        self.key_file = Some(path);
        self
    }

    pub fn with_tick_rate(mut self, tick_rate: u8) -> Self {
        self.tick_interval = time::Duration::from_secs_f64(1.0 / tick_rate as f64);
        self
    }

    /// Tick interval in effect: the tick rate override when set, the base
    /// tick rate otherwise.
    fn effective_tick_interval(&self) -> time::Duration {
        self.tick_rate_override
            .map(|rate| time::Duration::from_secs_f64(1.0 / rate.max(1) as f64))
            .unwrap_or(self.tick_interval)
    }

    pub fn get_binds_ptr(&self) -> Arc<ArcSwap<ResolvedBindMap<A>>> {
        self.binds.clone()
    }

    pub fn binds(&self) -> Arc<ResolvedBindMap<A>> {
        self.binds.load_full()
    }

    /// Returns a reference to the original (unresolved) bind map.
    /// Useful for operations that need access to the full bind map with mode information,
    /// such as help display or trace checking.
    pub fn original_binds(&self) -> &BindMap<A> {
        &self.original_binds
    }

    pub fn add_tx(&mut self, handler: RenderSender<A>) -> &mut Self {
        self.txs.push(handler);
        self
    }

    pub fn with_mouse_events(mut self, enabled: bool) -> Self {
        self.mouse_events = enabled;
        self
    }

    pub fn with_shift_symbol_fallback(mut self, enabled: bool) -> Self {
        self.shift_symbol_fallback = enabled;
        self
    }

    pub fn with_scroll_debounce(mut self, ms: u64) -> Self {
        self.scroll_debounce = time::Duration::from_millis(ms);
        self
    }

    pub fn clear_txs(&mut self) {
        self.txs.clear();
    }

    pub fn controller(&self) -> EventSender {
        self.controller_tx.clone()
    }
    pub fn bind_controller(&self) -> BindSender<A> {
        self.bind_tx.clone()
    }

    fn get_bind(&self, kind: TriggerKind) -> Option<Actions<A>> {
        let binds = self.binds.load();
        binds.get(&kind).cloned()
    }

    fn get_key_bind(&self, key: KeyCombination) -> Option<Actions<A>> {
        let binds = self.binds.load();
        if let Some(actions) = binds.get(&TriggerKind::Key(key)) {
            return Some(actions.clone());
        }
        if self.shift_symbol_fallback {
            for fallback in shift_symbol_fallbacks(key) {
                if let Some(actions) = binds.get(&TriggerKind::Key(fallback)) {
                    return Some(actions.clone());
                }
            }
        }
        None
    }

    fn handle_event(&mut self, e: Event) {
        debug!("Received event: {e}");
        self.dirty = true;

        for flag in e.iter() {
            match flag {
                Event::Pause => {
                    self.paused = true;
                    self.send(RenderCommand::Ack);
                    self.event_stream = None; // drop because EventStream "buffers" event
                }
                Event::Redraw => {
                    self.send(RenderCommand::Redraw);
                }
                Event::Synced | Event::Resynced => {
                    self.skip_ticks[0] = true;
                }
                Event::PreviewFinished => {
                    self.skip_ticks[1] = true;
                }
                Event::Restarted | Event::Reloaded => {
                    self.skip_ticks[0] = false;
                }
                Event::PreviewStarted => {
                    self.skip_ticks[1] = false;
                }
                _ => {}
            }

            if let Some(actions) = self.get_bind(TriggerKind::Event(flag)) {
                self.send_actions(actions, None);
            }
        }
    }

    fn handle_rebind(&mut self, e: BindDirective<A>) {
        debug!("Received: {e:?}");

        match e {
            BindDirective::Bind(k, v) => {
                self.original_binds.insert(k, v);
            }

            BindDirective::PushBind(k, v) => {
                self.original_binds.entry(k).or_default().0.push(v);
            }

            BindDirective::Unbind(k) => {
                self.original_binds.shift_remove(&k);
            }

            BindDirective::PopBind(k) => {
                if let Some(actions) = self.original_binds.get_mut(&k) {
                    actions.0.pop();

                    if actions.0.is_empty() {
                        self.original_binds.shift_remove(&k);
                    }
                }
            }

            BindDirective::SetMode(s) => {
                set_mode(&s);
            }

            BindDirective::PushMode(s) => {
                let trimmed = s.trim();
                if !trimmed.is_empty()
                    && let Ok(mut mode) = MODE.lock()
                {
                    mode.push(trimmed.into());
                }
            }

            BindDirective::PopMode(s) => {
                if let Ok(mut mode) = MODE.lock() {
                    if s.is_empty() {
                        mode.pop();
                    } else {
                        mode.retain(|m| m.as_ref() != s);
                    }
                }
            }

            BindDirective::SetActionFilter(filter) => {
                self.action_filter = filter;
            }

            BindDirective::OverrideTickrate(rate) => {
                self.tick_rate_override = rate;
                self.interval_dirty = true;
                return;
            }

            BindDirective::Action(action) => {
                self.send_actions(std::iter::once(action), None);
                return;
            }
        }
        self.resolve_and_store_binds();
    }

    fn resolve_and_store_binds(&self) {
        let mut binds = self.original_binds.clone();
        if let Some(filter) = &self.action_filter {
            crate::binds::remap_concrete_actions(&mut binds, |a| filter(a));
        }
        let mode = MODE.lock().unwrap();
        let resolved = binds.resolve_semantics(&mode);
        self.binds.store(Arc::new(resolved));
    }

    // todo: should its return type carry info
    pub async fn run(&mut self) {
        // log::trace!("{:?}", self.binds.load());
        if !self.optional_stream {
            self.event_stream = Some(EventStream::new());
        }
        let mut interval = time::interval(self.tick_interval);
        interval.set_missed_tick_behavior(time::MissedTickBehavior::Skip);

        // Registered once for the whole loop; recreated per-iteration they
        // would miss signals arriving between polls. Restored automatically
        // when `EventLoop::run` exits so callers are not left with swallowed
        // signals.
        let mut signals = SignalListener::new();

        if let Some(path) = self.key_file.clone() {
            // log::debug!("Cleaning up temp files @ {path:?}");
            tokio::spawn(async move {
                cleanup_tmp_files(&path).await._elog();
            });
        }

        // this loops infinitely until all readers are closed
        loop {
            self.txs.retain(|tx| !tx.is_closed());
            if self.txs.is_empty() {
                log::trace!("Event loop completed");
                break;
            }

            // Recreate the tick interval when the override changed. A fresh
            // tokio interval resolves its first tick immediately, so this
            // yields one prompt tick at the new rate instead of looping.
            if self.interval_dirty {
                interval = time::interval(self.effective_tick_interval());
                interval.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
                self.interval_dirty = false;
            }

            // wait for resume signal
            while self.paused {
                tokio::select! {
                    biased;

                    // While paused, a foreground child owns the terminal and
                    // receives ^C directly; consume SIGINT so it is not queued
                    // and replayed on resume.
                    sig = signals.recv() => {
                        match sig {
                            ReceivedSignal::Int => {
                                debug!("Ignoring SIGINT while paused");
                            }
                            ReceivedSignal::Terminate(status) => {
                                info!("Received termination signal while paused, exiting with {status}");
                                self.exit_after_teardown(status);
                            }
                        }
                    }

                    event = self.rx.recv() => {
                        if let Some(event) = event {
                            if matches!(event, Event::Resume) {
                                debug!("Resumed from pause");
                                signals.drain_sigint();
                                self.paused = false;
                                self.dirty = true;
                                if !self.optional_stream {
                                    flush_tty_input();
                                    self.event_stream = Some(EventStream::new());
                                }
                                self.send(RenderCommand::Ack);
                                self.send(RenderCommand::Redraw);
                                break;
                            }
                        } else {
                            error!("Event controller closed while paused.");
                            break;
                        }
                    }
                }
            }

            // // flush controller events
            // while let Ok(event) = self.rx.try_recv() {
            //    self.handle_event(event)
            // }

            let event = if let Some(stream) = &mut self.event_stream {
                futures::future::Either::Left(stream.next())
            } else if self.optional_stream {
                futures::future::Either::Right(futures::future::pending())
            } else {
                continue; // event stream is removed when paused by handle_event
            };

            let should_tick = self.tick_rate_override.is_some()
                || !self.skip_ticks.iter().all(|x| *x)
                || self.dirty;

            let tick_fut = if should_tick {
                futures::future::Either::Left(interval.tick())
            } else {
                futures::future::Either::Right(futures::future::pending())
            };

            tokio::select! {
                biased;

                _ = tick_fut => {
                    _info!("event tick": self.dirty);
                    self.send(RenderCommand::Tick);
                    self.dirty = false;
                }

                // In case ctrl-c manifests as a signal instead of a key (non-unix)
                _ = tokio::signal::ctrl_c(), if cfg!(not(unix)) => {
                    self.record_key("ctrl-c".into());
                    if let Some(actions) = self.get_bind(TriggerKind::Key(key!(ctrl-c))) {
                        self.send_actions(actions, Some("ctrl-c".into()));
                    } else {
                        self.send(RenderCommand::quit());
                        info!("Received ctrl-c");
                    }
                }

                // OS-level termination: leave through the normal teardown
                // path so raw mode, mouse capture etc. are restored, with the
                // shell-conventional exit status for each signal.
                sig = signals.recv() => {
                    match sig {
                        ReceivedSignal::Int => {
                            info!("Received termination signal, exiting with 130");
                            self.exit_after_teardown(130);
                        }
                        ReceivedSignal::Terminate(status) => {
                            info!("Received termination signal, exiting with {status}");
                            self.exit_after_teardown(status);
                        }
                    }
                }

                // Scroll debounce deadline — flush all buffered scroll events
                // together so the render loop processes them as a single batch.
                _ = scroll_deadline_future(&mut self.scroll_deadline) => {
                    self.flush_scroll_buffer();
                    self.scroll_deadline = None;
                }

                Some(event) = self.rx.recv() => {
                    self.handle_event(event)
                }

                Some(directive) = self.bind_rx.recv() => {
                    self.handle_rebind(directive)
                }

                // Input ready
                maybe_event = event => {

                    match maybe_event {
                        Some(Ok(event)) => {
                            if !matches!(
                                event,
                                CrosstermEvent::Mouse(MouseEvent {
                                    kind: crossterm::event::MouseEventKind::Moved,
                                    ..
                                })
                            )
                                && matches!(event,  CrosstermEvent::Key {..}) {
                                    info!("Event {event:?}");
                                }
                            match event {
                                CrosstermEvent::Key(k) => {
                                    if self.reply_filter.swallows(k) {
                                        debug!("dropped terminal reply: {k:?}");
                                        continue;
                                    }
                                    if let Some(key) = self.combiner.transform(k) {
                                        info!("{key:?}");
                                        let key = KeyCombination::normalized(key);
                                        if let Some(actions) = self.get_key_bind(key) {
                                            self.record_key(key.to_string());
                                            self.send_actions(actions, Some(key.to_string()));
                                        } else if let Some(c) = key_code_as_letter(key) {                                            self.send(RenderCommand::Action(Action::Char(c)));
                                        } else {
                                            let mut matched = true;
                                            // a basic set of keys to ensure basic usability
                                            match key {
                                                key!(ctrl-c) | key!(esc) => {
                                                    self.send(RenderCommand::quit())
                                                },
                                                key!(up) => self.send_action(Action::Up(1)),
                                                key!(down) => self.send_action(Action::Down(1)),
                                                key!(enter) => self.send_action(Action::Accept),
                                                key!(right) => self.send_action(Action::ForwardChar),
                                                key!(left) => self.send_action(Action::BackwardChar),
                                                key!(ctrl-right) => self.send_action(Action::ForwardWord),
                                                key!(ctrl-left) => self.send_action(Action::BackwardWord),
                                                key!(backspace) => self.send_action(Action::DeleteChar),
                                                key!(ctrl-backspace) | key!(alt-backspace) => self.send_action(Action::DeleteWord),
                                                key!(ctrl-u) => self.send_action(Action::ClearQuery),
                                                key!(alt-h) => self.send_action(Action::Help("".to_string())),
                                                key!(alt-'w') => self.send_action(Action::ToggleWrap),
                                                key!(alt-shift-'w') => self.send_action(Action::TogglePreviewWrap),
                                                _ => {
                                                    matched = false
                                                }
                                            }
                                            if matched {
                                                self.record_key(key.to_string());
                                            }
                                        }
                                    }
                                }
                                CrosstermEvent::Mouse(mouse) => {
                                    if !self.mouse_events {
                                        continue;
                                    };
                                    if let Some(actions) = self.get_bind(TriggerKind::Mouse(SimpleMouseEvent {
                                        kind: mouse.kind,
                                        modifiers: mouse.modifiers,
                                    })) {
                                        self.send_actions(actions, None);
                                    } else if !matches!(mouse.kind, MouseEventKind::Moved) {
                                        if is_scroll_kind(&mouse.kind) && !self.scroll_debounce.is_zero()
                                        {
                                            // Buffer scroll events and reset/start the debounce timer.
                                            // When the timer fires, all buffered scrolls are flushed
                                            // together so the render loop sees them as a single batch.
                                            self.scroll_buffer.push(mouse);
                                            self.scroll_deadline =
                                                Some(Box::pin(time::sleep(self.scroll_debounce)));
                                        } else {
                                            // mouse binds can be disabled by overriding with empty action
                                            // preview scroll can be disabled by overriding scroll event with scroll action
                                            self.send(RenderCommand::Mouse(mouse));
                                        }
                                    }
                                }
                                CrosstermEvent::Resize(width, height) => {
                                    self.send(RenderCommand::Resize(Rect::new(0, 0, width, height)));
                                }
                                #[allow(unused_variables)]
                                CrosstermEvent::Paste(content) => {
                                    #[cfg(feature = "bracketed-paste")]
                                    {
                                        self.send(RenderCommand::Paste(content));
                                    }
                                    #[cfg(not(feature = "bracketed-paste"))]
                                    {
                                        unreachable!()
                                    }
                                }
                                // CrosstermEvent::FocusLost => {
                                // }
                                // CrosstermEvent::FocusGained => {
                                // }
                                _ => {},
                            }
                        }
                        // The event source only errors once it has nothing left
                        // to read from, and a stream that keeps yielding errors
                        // would spin the loop.
                        Some(Err(e)) => {
                            warn!("Failed to read crossterm event: {e}");
                            self.exit_after_teardown(129);
                            break
                        }
                        None => {
                            warn!("Reader closed");
                            self.exit_after_teardown(129);
                            break
                        }
                    }
                }
            }
        }
    }

    fn send(&self, action: RenderCommand<A>) {
        for tx in &self.txs {
            tx.send(action.clone())
                .unwrap_or_else(|_| debug!("Failed to send {action}"));
        }
    }

    /// Ask the render side to restore the terminal and exit, without waiting on
    /// it: a renderer stuck on a dead terminal never processes the request, and
    /// the process would then keep running with no input source left.
    fn exit_after_teardown(&self, status: i32) {
        self.send(RenderCommand::quit_with(status));
        tokio::spawn(async move {
            time::sleep(TEARDOWN_GRACE).await;
            std::process::exit(status);
        });
    }

    fn record_key(&mut self, content: String) {
        let Some(path) = self.key_file.clone() else {
            return;
        };

        // Cancel previous task if still running
        if let Some(handle) = self.current_task.take() {
            handle.abort();
        }

        let handle = tokio::spawn(write_to_file(path, content));

        self.current_task = Some(handle);
    }

    fn send_actions(&mut self, actions: impl IntoIterator<Item = Action<A>>, key: Option<String>) {
        for action in actions {
            match action {
                Action::PrintKey => {
                    if let Some(k) = &key {
                        self.send(Action::Print(k.clone()).into());
                    }
                }
                Action::Semantic(s) => {
                    if let Some(actions) = self.get_bind(TriggerKind::Semantic(s)) {
                        self.send_actions(actions, None);
                    }
                }
                #[cfg(not(debug_assertions))]
                Action::Trace(_) => {}
                _ => self.send(action.into()),
            }
        }
    }

    pub fn print_key(&self, key_combination: KeyCombination) -> String {
        self.fmt.to_string(key_combination)
    }

    fn send_action(&self, action: Action<A>) {
        self.send(RenderCommand::Action(action));
    }

    /// Drain the scroll buffer, sending every buffered scroll event through the
    /// unbounded channel back-to-back. Because `UnboundedSender::send` does not
    /// await, the events are all enqueued before the render loop's next
    /// `recv_many` call, so the render loop processes them as a single batch and
    /// performs one re-render after all of them have been applied.
    fn flush_scroll_buffer(&mut self) {
        if self.scroll_buffer.is_empty() {
            return;
        }
        let buffered = std::mem::take(&mut self.scroll_buffer);
        for mouse in buffered {
            self.send(RenderCommand::Mouse(mouse));
        }
    }
}

fn key_code_as_letter(key: KeyCombination) -> Option<char> {
    match key {
        KeyCombination {
            codes: crokey::OneToThree::One(crossterm::event::KeyCode::Char(l)),
            modifiers: KeyModifiers::NONE,
        } => Some(l),
        KeyCombination {
            codes: crokey::OneToThree::One(crossterm::event::KeyCode::Char(l)),
            modifiers: KeyModifiers::SHIFT,
        } => Some(l.to_ascii_uppercase()),
        _ => None,
    }
}

/// US-layout punctuation pairs `(unshifted, shifted)`.
const US_SYMBOL_PAIRS: [(char, char); 11] = [
    ('/', '?'),
    ('=', '+'),
    ('-', '_'),
    (',', '<'),
    ('.', '>'),
    (';', ':'),
    ('\'', '"'),
    ('[', '{'),
    (']', '}'),
    ('\\', '|'),
    ('`', '~'),
];

/// Map a US-layout unshifted punctuation key to its shifted symbol (`'/'` -> `'?'`).
fn us_shifted_symbol(base: char) -> Option<char> {
    US_SYMBOL_PAIRS
        .iter()
        .find_map(|&(b, s)| (b == base).then_some(s))
}

/// Map a US-layout shifted punctuation symbol to its unshifted base key (`'?'` -> `'/'`).
fn us_unshifted_symbol(shifted: char) -> Option<char> {
    US_SYMBOL_PAIRS
        .iter()
        .find_map(|&(b, s)| (s == shifted).then_some(b))
}

/// Fallback bind keys bridging the three encodings terminals emit for shifted
/// punctuation across platforms:
///
/// - Legacy Unix ANSI: `Char('?') | ALT` (drops `SHIFT`, translates glyph)
/// - Kitty / CSI u Unix: `Char('/') | ALT | SHIFT` (keeps `SHIFT`, base key)
/// - Windows Console API: `Char('?') | ALT | SHIFT` (keeps `SHIFT`, translates glyph)
///
/// Safety invariants:
/// - Non-`Char` keys (`Delete`, `Backspace`, `Enter`, arrows) and alphanumeric
///   characters are never translated, so `delete` vs `shift-delete`,
///   `ctrl-backspace` vs `ctrl-shift-backspace`, and `a` vs `Shift-A` stay exact.
/// - `SHIFT` is never stripped from an unshifted base key (`'/'`, `'='`, `'.'`,
///   `'\\'`, `'-'`, …), so `alt-shift-/` can never fall back to `alt-/`.
/// - Bare shifted symbols without `SHIFT` (`modifiers.is_empty()`, e.g. typing
///   `?` or `+` in the query bar) do not fall back to `shift-<base>`.
fn shift_symbol_fallbacks(key: KeyCombination) -> Vec<KeyCombination> {
    let KeyCombination {
        codes: crokey::OneToThree::One(crossterm::event::KeyCode::Char(c)),
        modifiers,
    } = key
    else {
        return Vec::new();
    };
    if c.is_alphanumeric() {
        return Vec::new();
    }

    let mut fallbacks = Vec::with_capacity(2);
    if modifiers.contains(KeyModifiers::SHIFT) {
        if let Some(shifted) = us_shifted_symbol(c) {
            // Kitty / CSI u base key + SHIFT -> legacy shifted glyph (no SHIFT),
            // then Windows-style shifted glyph + SHIFT. Never strips SHIFT on `c`.
            fallbacks.push(KeyCombination::one_key(
                crossterm::event::KeyCode::Char(shifted),
                modifiers - KeyModifiers::SHIFT,
            ));
            fallbacks.push(KeyCombination::one_key(
                crossterm::event::KeyCode::Char(shifted),
                modifiers,
            ));
        } else {
            // Windows-style shifted glyph + SHIFT -> legacy shifted glyph (no SHIFT),
            // then Kitty / CSI u base key + SHIFT.
            fallbacks.push(KeyCombination::one_key(
                crossterm::event::KeyCode::Char(c),
                modifiers - KeyModifiers::SHIFT,
            ));
            if let Some(base) = us_unshifted_symbol(c) {
                fallbacks.push(KeyCombination::one_key(
                    crossterm::event::KeyCode::Char(base),
                    modifiers,
                ));
            }
        }
    } else if !modifiers.is_empty()
        && let Some(base) = us_unshifted_symbol(c)
    {
        // Legacy Unix ANSI modified shifted glyph (e.g. `Alt+?`) -> Kitty / CSI u
        // base key + SHIFT (`alt-shift-/`), then Windows-style `alt-shift-?`.
        fallbacks.push(KeyCombination::one_key(
            crossterm::event::KeyCode::Char(base),
            modifiers | KeyModifiers::SHIFT,
        ));
        fallbacks.push(KeyCombination::one_key(
            crossterm::event::KeyCode::Char(c),
            modifiers | KeyModifiers::SHIFT,
        ));
    }
    fallbacks
}

/// Returns true if the given mouse event kind is a scroll event
/// (ScrollUp, ScrollDown, ScrollLeft, or ScrollRight).
fn is_scroll_kind(kind: &crossterm::event::MouseEventKind) -> bool {
    matches!(
        kind,
        crossterm::event::MouseEventKind::ScrollUp
            | crossterm::event::MouseEventKind::ScrollDown
            | crossterm::event::MouseEventKind::ScrollLeft
            | crossterm::event::MouseEventKind::ScrollRight
    )
}

/// Adapter for use in `tokio::select!` that awaits the optional scroll
/// debounce deadline. When no deadline is set, the future is pending forever
/// so this branch never fires.
async fn scroll_deadline_future(deadline: &mut Option<std::pin::Pin<Box<time::Sleep>>>) {
    match deadline.as_mut() {
        Some(sleep) => sleep.as_mut().await,
        None => std::future::pending().await,
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
enum ReceivedSignal {
    Int,
    Terminate(i32),
}

#[cfg(unix)]
mod unix_signals {
    use std::io::{self, Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicI32, Ordering};

    use log::error;
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, sigaction};
    use tokio::io::unix::AsyncFd;

    use super::ReceivedSignal;

    static WRITE_FD: AtomicI32 = AtomicI32::new(-1);

    extern "C" fn handle_signal(sig: nix::libc::c_int) {
        let fd = WRITE_FD.load(Ordering::Relaxed);
        if fd >= 0 {
            let byte = sig as u8;
            // SAFETY: `write` on a non-blocking fd is async-signal-safe.
            unsafe {
                nix::libc::write(fd, (&raw const byte).cast(), 1);
            }
        }
    }

    /// Scoped Unix signal listener for `SIGINT`, `SIGTERM`, and `SIGHUP`.
    ///
    /// Restores the previous `SigAction` for every registered signal on drop so
    /// host processes (and subsequent commands) do not inherit swallowed signal
    /// handlers after the picker exits.
    pub(super) struct SignalListener {
        inner: Option<ActiveSignals>,
    }

    struct ActiveSignals {
        read_fd: AsyncFd<UnixStream>,
        write_fd: UnixStream,
        previous: Vec<(Signal, SigAction)>,
        terminated: bool,
    }

    impl SignalListener {
        pub(super) fn new() -> Self {
            Self {
                inner: ActiveSignals::new(),
            }
        }

        pub(super) async fn recv(&mut self) -> ReceivedSignal {
            let Some(active) = &mut self.inner else {
                std::future::pending::<()>().await;
                unreachable!()
            };
            if active.terminated {
                std::future::pending::<()>().await;
                unreachable!()
            }

            loop {
                let Ok(mut guard) = active.read_fd.readable().await else {
                    std::future::pending::<()>().await;
                    unreachable!()
                };
                let mut byte = [0u8; 1];
                match guard.get_inner().read(&mut byte) {
                    Ok(1) => match byte[0] as nix::libc::c_int {
                        s if s == Signal::SIGINT as nix::libc::c_int => return ReceivedSignal::Int,
                        s if s == Signal::SIGTERM as nix::libc::c_int => {
                            active.terminated = true;
                            return ReceivedSignal::Terminate(143);
                        }
                        s if s == Signal::SIGHUP as nix::libc::c_int => {
                            active.terminated = true;
                            return ReceivedSignal::Terminate(129);
                        }
                        _ => continue,
                    },
                    Ok(_) => {
                        std::future::pending::<()>().await;
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        guard.clear_ready();
                    }
                    Err(_) => {
                        std::future::pending::<()>().await;
                    }
                }
            }
        }

        /// Discard any `SIGINT` queued while a foreground child owned the
        /// terminal, preserving any pending `SIGTERM`/`SIGHUP`.
        pub(super) fn drain_sigint(&mut self) {
            let Some(active) = &mut self.inner else {
                return;
            };
            let mut buf = [0u8; 64];
            let mut kept = Vec::new();
            loop {
                match active.read_fd.get_ref().read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for &b in &buf[..n] {
                            if b as nix::libc::c_int != Signal::SIGINT as nix::libc::c_int {
                                kept.push(b);
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            if !kept.is_empty() {
                let _ = (&active.write_fd).write_all(&kept);
            }
        }
    }

    impl ActiveSignals {
        fn new() -> Option<Self> {
            let (write_fd, read_fd) = UnixStream::pair()
                .map_err(|e| error!("Failed to create signal socketpair: {e}"))
                .ok()?;
            if let Err(e) = write_fd.set_nonblocking(true) {
                error!("Failed to configure signal writer: {e}");
                return None;
            }
            if let Err(e) = read_fd.set_nonblocking(true) {
                error!("Failed to configure signal reader: {e}");
                return None;
            }
            // SAFETY: `read_fd` is an owned `UnixStream` whose fd remains open
            // and exclusively owned by `AsyncFd` until dropped.
            let read_fd = unsafe { AsyncFd::register(read_fd) }
                .map_err(|e| error!("Failed to register signal reader with tokio: {e}"))
                .ok()?;

            WRITE_FD.store(write_fd.as_raw_fd(), Ordering::Release);

            let action = SigAction::new(
                SigHandler::Handler(handle_signal),
                SaFlags::SA_RESTART,
                SigSet::empty(),
            );
            let mut previous = Vec::with_capacity(3);
            for sig in [Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP] {
                match unsafe { sigaction(sig, &action) } {
                    Ok(prev) => previous.push((sig, prev)),
                    Err(e) => error!("Failed to register {sig:?} handler: {e}"),
                }
            }

            Some(Self {
                read_fd,
                write_fd,
                previous,
                terminated: false,
            })
        }
    }

    impl Drop for ActiveSignals {
        fn drop(&mut self) {
            for (sig, prev) in self.previous.drain(..) {
                let _ = unsafe { sigaction(sig, &prev) };
            }
            WRITE_FD.store(-1, Ordering::Release);
        }
    }
}

#[cfg(unix)]
use unix_signals::SignalListener;

#[cfg(not(unix))]
struct SignalListener;

#[cfg(not(unix))]
impl SignalListener {
    fn new() -> Self {
        Self
    }

    async fn recv(&mut self) -> ReceivedSignal {
        std::future::pending().await
    }

    fn drain_sigint(&mut self) {}
}

/// Discard unread bytes from the terminal input queue so keystrokes typed
/// while an external command owned the terminal are not replayed on resume.
fn flush_tty_input() {
    #[cfg(unix)]
    {
        use nix::sys::termios::{FlushArg, tcflush};
        if let Ok(tty) = std::fs::File::open("/dev/tty") {
            if let Err(e) = tcflush(&tty, FlushArg::TCIFLUSH) {
                debug!("tcflush(/dev/tty) failed: {e}");
            }
        } else if let Err(e) = tcflush(std::io::stdin(), FlushArg::TCIFLUSH) {
            debug!("tcflush(stdin) failed: {e}");
        }
    }
}

use std::path::Path;
use tokio::fs;

/// Cleanup files in the same directory with the same basename, and a .tmp extension
async fn cleanup_tmp_files(path: &Path) -> Result<()> {
    let parent = unwrap!(path.parent(); Ok(()));
    let name = unwrap!(path.file_name().and_then(|s| s.to_str()); Ok(()));

    let mut entries = fs::read_dir(parent).await?;

    while let Some(entry) = entries.next_entry().await? {
        let entry_path = entry.path();

        if let Ok(filename) = entry_path.filename()
            && let Some(e) = filename.strip_prefix(name)
            && e.starts_with('.')
            && e.ends_with(".tmp")
        {
            fs::remove_file(entry_path).await._elog();
        }
    }

    Ok(())
}

/// Spawns a thread that writes `content` to `path` atomically using a temp file.
/// Returns the `JoinHandle` so you can wait for it if desired.
pub async fn write_to_file(path: PathBuf, content: String) -> Result<()> {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();

    let tmp_path = path.with_file_name(format!("{}.{}.tmp", path.filename()?, suffix));

    // Write temp file
    fs::write(&tmp_path, &content).await?;

    // Atomically replace target
    fs::rename(&tmp_path, &path).await?;

    Ok(())
}
// -----------------------------------------
pub static MODE: std::sync::Mutex<Vec<Box<str>>> = std::sync::Mutex::new(Vec::new());

/// Set the current mode stack from a comma-separated string.
/// Empty segments are filtered out. If the lock is poisoned, the call is a no-op.
pub fn set_mode(mode: &str) {
    if let Ok(mut m) = MODE.lock() {
        *m = mode
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.into())
            .collect();
        log::trace!("Set mode: {mode}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::NullActionExt;

    #[test]
    fn test_handle_combined_events() {
        let mut loop_handle = EventLoop::<NullActionExt>::new();
        assert_eq!(loop_handle.skip_ticks, [false, true]);

        loop_handle.handle_event(Event::CursorChange | Event::Synced);
        assert!(loop_handle.skip_ticks[0]);

        loop_handle.handle_event(Event::PreviewFinished);
        assert!(loop_handle.skip_ticks[1]);
        assert!(loop_handle.skip_ticks.iter().all(|x| *x));
    }

    #[test]
    fn override_tickrate_sets_fields_and_interval() {
        let mut loop_handle = EventLoop::<NullActionExt>::new();
        assert!(loop_handle.tick_rate_override.is_none());
        assert!(!loop_handle.interval_dirty);

        loop_handle.handle_rebind(BindDirective::OverrideTickrate(Some(20)));
        assert_eq!(loop_handle.tick_rate_override, Some(20));
        assert!(loop_handle.interval_dirty);

        loop_handle.handle_rebind(BindDirective::OverrideTickrate(None));
        assert_eq!(loop_handle.tick_rate_override, None);
    }

    #[test]
    fn set_action_filter_filters_before_resolve_and_clears() {
        use crate::acs;
        use crate::binds::{PrefixFilter, Trigger, bindmap, key};

        let binds: BindMap<NullActionExt> = bindmap!(
            key!(up) => Action::Up(1),
            key!(left) => Action::BackwardChar,
            key!('x') => [Action::Trace("quit".into()), Action::Quit(1), Action::Trace(String::new())],
            key!('a') => Action::Semantic("alias_quit".into()),
            key!('b') => Action::Semantic("alias_down".into()),
            Trigger {
                kind: TriggerKind::Semantic("alias_quit".into()),
                mode: PrefixFilter::default(),
            } => Action::Quit(1),
            Trigger {
                kind: TriggerKind::Semantic("alias_down".into()),
                mode: PrefixFilter::default(),
            } => Action::Down(1),
        );

        let mut loop_handle = EventLoop::with_binds(binds);
        assert!(loop_handle.get_bind(TriggerKind::Key(key!('x'))).is_some());
        assert!(loop_handle.get_bind(TriggerKind::Key(key!('a'))).is_some());

        loop_handle.handle_rebind(BindDirective::SetActionFilter(Some(Arc::new(
            |a| match a {
                Action::BackwardChar => Some(acs![Action::ForwardChar]),
                Action::Up(_) | Action::Down(_) => None,
                _ => Some(acs![]),
            },
        ))));

        assert!(loop_handle.get_bind(TriggerKind::Key(key!(up))).is_some());
        assert_eq!(
            loop_handle.get_bind(TriggerKind::Key(key!(left))),
            Some(acs![Action::ForwardChar])
        );
        assert!(loop_handle.get_bind(TriggerKind::Key(key!('x'))).is_none());
        assert!(loop_handle.get_bind(TriggerKind::Key(key!('a'))).is_none());
        assert!(loop_handle.get_bind(TriggerKind::Key(key!('b'))).is_some());

        loop_handle.handle_rebind(BindDirective::SetActionFilter(None));
        assert!(loop_handle.get_bind(TriggerKind::Key(key!('x'))).is_some());
        assert!(loop_handle.get_bind(TriggerKind::Key(key!('a'))).is_some());
        assert_eq!(
            loop_handle.get_bind(TriggerKind::Key(key!(left))),
            Some(acs![Action::BackwardChar])
        );
    }

    #[test]
    fn shift_symbol_fallbacks_bridge_windows_kitty_and_legacy_unix() {
        use crate::acs;
        use crate::binds::{bindmap, key};
        use crossterm::event::KeyCode;

        // Windows bare `?` (Char('?') | SHIFT) -> `?`
        let win_q = KeyCombination::one_key(KeyCode::Char('?'), KeyModifiers::SHIFT);
        assert_eq!(
            shift_symbol_fallbacks(win_q),
            vec![
                key!('?'),
                KeyCombination::one_key(KeyCode::Char('/'), KeyModifiers::SHIFT),
            ]
        );

        // Windows Alt+Shift+/ (Char('?') | ALT | SHIFT) -> Alt+?, Alt+Shift+/
        let win_alt_q =
            KeyCombination::one_key(KeyCode::Char('?'), KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert_eq!(
            shift_symbol_fallbacks(win_alt_q),
            vec![
                KeyCombination::one_key(KeyCode::Char('?'), KeyModifiers::ALT),
                key!(alt - shift - '/'),
            ]
        );

        // Kitty CSI u Alt+Shift+= (Char('=') | ALT | SHIFT) -> Alt++, Alt+Shift++ (never Alt+=)
        let kitty_alt_eq = key!(alt - shift - '=');
        assert_eq!(
            shift_symbol_fallbacks(kitty_alt_eq),
            vec![
                KeyCombination::one_key(KeyCode::Char('+'), KeyModifiers::ALT),
                KeyCombination::one_key(KeyCode::Char('+'), KeyModifiers::ALT | KeyModifiers::SHIFT),
            ]
        );
        assert!(!shift_symbol_fallbacks(kitty_alt_eq).contains(&key!(alt - '=')));

        // Legacy Unix Alt+Shift+/ (Char('?') | ALT) -> Alt+Shift+/, Alt+Shift+? (never Alt+/)
        let legacy_alt_q = KeyCombination::one_key(KeyCode::Char('?'), KeyModifiers::ALT);
        assert_eq!(
            shift_symbol_fallbacks(legacy_alt_q),
            vec![key!(alt - shift - '/'), win_alt_q]
        );
        assert!(!shift_symbol_fallbacks(legacy_alt_q).contains(&key!(alt - '/')));

        // Letters, bare unshifted/shifted symbols without SHIFT, and non-Char keys
        // produce no fallbacks (protects delete vs shift-delete, bare query typing).
        assert!(
            shift_symbol_fallbacks(KeyCombination::one_key(
                KeyCode::Char('A'),
                KeyModifiers::SHIFT,
            ))
            .is_empty()
        );
        assert!(shift_symbol_fallbacks(key!('?')).is_empty());
        assert!(shift_symbol_fallbacks(key!(alt - '/')).is_empty());
        assert!(shift_symbol_fallbacks(key!(shift - delete)).is_empty());

        // Config flag disables fallback completely.
        let binds: BindMap<NullActionExt> = bindmap!(
            key!('?') => Action::SwitchPreview(None),
            key!(alt - '/') => Action::NextPreview,
        );
        let enabled = EventLoop::with_binds(binds.clone()).with_shift_symbol_fallback(true);
        assert_eq!(
            enabled.get_key_bind(win_q),
            Some(acs![Action::SwitchPreview(None)])
        );
        // Alt+Shift+/ must NOT collapse to Alt+/ when alt-shift-/ is unbound.
        assert_eq!(enabled.get_key_bind(win_alt_q), None);
        assert_eq!(enabled.get_key_bind(key!(alt - shift - '/')), None);

        let disabled = EventLoop::with_binds(binds).with_shift_symbol_fallback(false);
        assert_eq!(disabled.get_key_bind(win_q), None);
    }
}
