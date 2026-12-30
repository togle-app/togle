pub(crate) mod turns;
use crate::shell::{self, Printed};
use anyhow::{Context, Result, anyhow};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use togle_native_ghostty::Terminal;
use togle_session::{Cell, CellStyle, Frame, PackedFrame, Screen, ScreenView};
use turns::Ask;
#[cfg(all(test, unix))]
pub(crate) use turns::DeviceDrawing;
pub(crate) use turns::{DeferError, HeldNotify, PtyInput, PtyResize, TurnInput, TurnTimings, Want};

const MAX_HOLD: Duration = Duration::from_secs(1);
const RESIZE_QUIET: Duration = Duration::from_millis(30);
const QUEUE_CAPACITY: usize = 128;

type ChangeNotify = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct RendererConfig {
    pub library: PathBuf,
    pub input: PtyInput,
    pub on_change: Option<ChangeNotify>,
    pub pty_resize: Option<PtyResize>,
    pub on_held_output: Option<HeldNotify>,
    pub on_main_changed: Option<ChangeNotify>,
    pub turn_input: Arc<Mutex<TurnInput>>,
    pub timings: TurnTimings,
}

pub fn check_library(path: &std::path::Path) -> Result<()> {
    let mut terminal = unsafe { Terminal::load(path, 40, 8) }?;
    let frame = terminal.frame()?;
    anyhow::ensure!(
        frame.rows.len() == 8,
        "Ghostty did not initialize the staged terminal"
    );
    Ok(())
}

/// A picture that takes longer than this is as good as none.
#[cfg(not(test))]
pub(crate) fn patience() -> Duration {
    Duration::from_millis(400)
}

#[cfg(test)]
thread_local!(static PATIENCE: std::cell::Cell<Duration> = const {
    std::cell::Cell::new(Duration::from_secs(20))
});

/// A test that holds the renderer has more time, because its computer can be
/// busy. One about this limit sets its own.
#[cfg(test)]
pub(crate) fn patience() -> Duration {
    PATIENCE.get()
}

#[cfg(test)]
pub(crate) fn with_patience<T>(limit: Duration, work: impl FnOnce() -> T) -> T {
    let before = PATIENCE.replace(limit);
    let done = work();
    PATIENCE.set(before);
    done
}

type Inspection = Box<dyn FnOnce(Option<&Frame>) + Send>;

pub(crate) enum Render {
    Data(Vec<u8>),
    Resize(u16, u16),
    OtherSizes(Vec<(u16, u16)>),
    Hurry,
    #[cfg(all(test, unix))]
    DeviceDrawing((u16, u16), SyncSender<Option<DeviceDrawing>>),
    #[cfg(all(test, unix))]
    TurnStats(SyncSender<turns::TurnStats>),
    Snapshot(Ask),
    Inspect(Inspection),
    /// Someone begins to type at the prompt.
    Begin,
    CancelLine,
    Printed(SyncSender<Result<Printed>>),
}

fn filled_rows(frame: &Frame) -> usize {
    frame
        .rows
        .iter()
        .filter(|row| row.iter().any(|cell| !cell.text.trim().is_empty()))
        .count()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncEvent {
    Open { end: usize },
    Close { end: usize },
}

#[derive(Clone, Copy)]
enum SyncState {
    Normal,
    Esc,
    EscIntermediate,
    CsiStart,
    CsiPrivate {
        params: [u8; 32],
        len: usize,
        overflow: bool,
    },
    CsiOther,
    StringSeq {
        esc: bool,
    },
}

struct SyncParser {
    state: SyncState,
}

impl Default for SyncParser {
    fn default() -> Self {
        Self {
            state: SyncState::Normal,
        }
    }
}

impl SyncParser {
    fn next_event(&mut self, bytes: &[u8], start: usize) -> Option<SyncEvent> {
        for (offset, &byte) in bytes[start..].iter().enumerate() {
            let index = start + offset;
            match self.state {
                SyncState::Normal => {
                    if byte == 0x1b {
                        self.state = SyncState::Esc;
                    }
                }
                SyncState::Esc => {
                    self.state = match byte {
                        b'[' => SyncState::CsiStart,
                        b']' | b'P' | b'_' | b'^' | b'X' => SyncState::StringSeq { esc: false },
                        0x20..=0x2f => SyncState::EscIntermediate,
                        0x1b => SyncState::Esc,
                        _ => SyncState::Normal,
                    };
                }
                SyncState::EscIntermediate => {
                    self.state = match byte {
                        0x20..=0x2f => SyncState::EscIntermediate,
                        0x1b => SyncState::Esc,
                        _ => SyncState::Normal,
                    };
                }
                SyncState::CsiStart => {
                    self.state = match byte {
                        b'?' => SyncState::CsiPrivate {
                            params: [0; 32],
                            len: 0,
                            overflow: false,
                        },
                        0x40..=0x7e | 0x18 | 0x1a => SyncState::Normal,
                        0x1b => SyncState::Esc,
                        _ => SyncState::CsiOther,
                    };
                }
                SyncState::CsiPrivate {
                    mut params,
                    mut len,
                    mut overflow,
                } => match byte {
                    b'0'..=b'9' | b';' => {
                        if len < params.len() {
                            params[len] = byte;
                            len += 1;
                        } else {
                            overflow = true;
                        }
                        self.state = SyncState::CsiPrivate {
                            params,
                            len,
                            overflow,
                        };
                    }
                    b'h' | b'l' => {
                        self.state = SyncState::Normal;
                        if !overflow && params[..len].split(|&b| b == b';').any(|p| p == b"2026") {
                            let end = index + 1;
                            return Some(if byte == b'h' {
                                SyncEvent::Open { end }
                            } else {
                                SyncEvent::Close { end }
                            });
                        }
                    }
                    0x40..=0x7e | 0x18 | 0x1a => self.state = SyncState::Normal,
                    0x1b => self.state = SyncState::Esc,
                    0x00..=0x1f => {}
                    _ => self.state = SyncState::CsiOther,
                },
                SyncState::CsiOther => {
                    self.state = match byte {
                        0x40..=0x7e | 0x18 | 0x1a => SyncState::Normal,
                        0x1b => SyncState::Esc,
                        _ => SyncState::CsiOther,
                    };
                }
                SyncState::StringSeq { esc } => {
                    self.state = match (esc, byte) {
                        (_, 0x07) | (true, b'\\') => SyncState::Normal,
                        (_, 0x1b) => SyncState::StringSeq { esc: true },
                        _ => SyncState::StringSeq { esc: false },
                    };
                }
            }
        }
        None
    }
}

struct ResizeHold {
    started: Instant,
    last_data: Instant,
    old_filled: usize,
    rows: usize,
    checked_empty: bool,
}

#[derive(Default)]
struct Gate {
    parser: SyncParser,
    sync_open: bool,
    sync_started: Option<Instant>,
    sync_timed_out: bool,
    resize: Option<ResizeHold>,
}

impl Gate {
    fn active_sync(&self) -> bool {
        self.sync_open && !self.sync_timed_out
    }

    fn holding(&self) -> bool {
        self.active_sync() || self.resize.is_some()
    }

    fn deadline(&self) -> Option<Instant> {
        let sync_deadline = self
            .active_sync()
            .then_some(self.sync_started)
            .flatten()
            .map(|at| at + MAX_HOLD);
        let resize_deadline = self.resize.as_ref().map(|hold| {
            let cap = hold.started + MAX_HOLD;
            if !self.active_sync() && !hold.checked_empty {
                cap.min(hold.last_data + RESIZE_QUIET)
            } else {
                cap
            }
        });
        match (sync_deadline, resize_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn notify(on_change: Option<&ChangeNotify>) {
        if let Some(callback) = on_change {
            callback();
        }
    }

    fn settle(
        &mut self,
        now: Instant,
        terminal: &mut Terminal,
        revision: &mut u64,
        next_rev: &mut u64,
        live: &mut Picture,
        on_change: Option<&ChangeNotify>,
    ) {
        if self.active_sync()
            && self
                .sync_started
                .is_some_and(|at| now.saturating_duration_since(at) >= MAX_HOLD)
        {
            self.sync_timed_out = true;
            if self.resize.is_none() {
                *next_rev = next_rev.wrapping_add(1);
                *revision = *next_rev;
                let _ = live.current(terminal, *revision);
                Self::notify(on_change);
            }
        }
        let active_sync = self.active_sync();
        let Some(hold) = self.resize.as_mut() else {
            return;
        };
        if now.saturating_duration_since(hold.started) >= MAX_HOLD {
            self.resize = None;
            if active_sync {
                self.sync_timed_out = true;
            }
            *next_rev = next_rev.wrapping_add(1);
            *revision = *next_rev;
            let _ = live.current(terminal, *revision);
            Self::notify(on_change);
            return;
        }
        if !active_sync
            && !hold.checked_empty
            && now.saturating_duration_since(hold.last_data) >= RESIZE_QUIET
        {
            if let Ok((frame, view)) = terminal.screen() {
                let need = hold.old_filled.min(hold.rows);
                if filled_rows(&frame) * 2 >= need {
                    self.resize = None;
                    *next_rev = next_rev.wrapping_add(1);
                    *revision = *next_rev;
                    let kept = terminal.kept().ok();
                    live.replace(*revision, frame, view, kept);
                    Self::notify(on_change);
                } else {
                    hold.checked_empty = true;
                }
            } else {
                hold.checked_empty = true;
            }
        }
    }

    fn feed(
        &mut self,
        bytes: &[u8],
        now: Instant,
        terminal: &mut Terminal,
        revision: &mut u64,
        next_rev: &mut u64,
        live: &mut Picture,
    ) -> bool {
        let mut cursor = 0;
        let mut should_notify = false;
        while let Some(event) = self.parser.next_event(bytes, cursor) {
            match event {
                SyncEvent::Open { end } => {
                    terminal.write(&bytes[cursor..end]);
                    if !self.active_sync() && self.resize.is_none() {
                        let _ = live.current(terminal, *revision);
                    }
                    if !self.sync_open {
                        self.sync_open = true;
                        self.sync_started = Some(now);
                        self.sync_timed_out = false;
                    }
                    cursor = end;
                }
                SyncEvent::Close { end } => {
                    terminal.write(&bytes[cursor..end]);
                    self.sync_open = false;
                    self.sync_started = None;
                    self.sync_timed_out = false;
                    if let Some(hold) = self.resize.as_mut() {
                        hold.last_data = now;
                        hold.checked_empty = false;
                    } else {
                        *next_rev = next_rev.wrapping_add(1);
                        *revision = *next_rev;
                        if end < bytes.len() {
                            let _ = live.current(terminal, *revision);
                        }
                        should_notify = true;
                    }
                    cursor = end;
                }
            }
        }
        if cursor < bytes.len() {
            terminal.write(&bytes[cursor..]);
            if let Some(hold) = self.resize.as_mut() {
                hold.last_data = now;
                hold.checked_empty = false;
            } else if !self.active_sync() {
                *next_rev = next_rev.wrapping_add(1);
                *revision = *next_rev;
                should_notify = true;
            }
        }
        should_notify
    }

    fn resize(
        &mut self,
        cols: u16,
        rows: u16,
        now: Instant,
        terminal: &mut Terminal,
        revision: u64,
        live: &mut Picture,
    ) {
        if !self.holding() {
            let _ = live.current(terminal, revision);
        }
        let (started, old_filled) = match self.resize.as_ref() {
            Some(existing) => (existing.started, existing.old_filled),
            None => (now, live.0.as_ref().map_or(0, |v| filled_rows(&v.frame))),
        };
        if terminal.resize(cols, rows).is_ok() {
            self.resize = Some(ResizeHold {
                started,
                last_data: now,
                old_filled,
                rows: usize::from(rows),
                checked_empty: false,
            });
        }
    }
}

#[derive(Clone)]
pub struct Renderer(SyncSender<Render>);

impl Renderer {
    #[cfg(test)]
    pub fn start(library: PathBuf, input: PtyInput) -> Result<Self> {
        Self::start_with_notify(library, input, None)
    }

    #[cfg(test)]
    pub(crate) fn start_with_notify(
        library: PathBuf,
        input: PtyInput,
        on_change: Option<ChangeNotify>,
    ) -> Result<Self> {
        Self::start_configured(RendererConfig {
            library,
            input,
            on_change,
            pty_resize: None,
            on_held_output: None,
            on_main_changed: None,
            turn_input: Arc::new(Mutex::new(TurnInput::new())),
            timings: TurnTimings::default(),
        })
    }

    pub(crate) fn start_configured(config: RendererConfig) -> Result<Self> {
        let (requests, queue) = mpsc::sync_channel(QUEUE_CAPACITY);
        let (initialized, ready) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let RendererConfig {
                library,
                input,
                on_change,
                pty_resize,
                on_held_output,
                on_main_changed,
                turn_input,
                timings,
            } = config;
            // The engine stays on this thread. Only Rust values cross the channel.
            // `raw` (inside `Turns`) alone enables PTY replies so queries are
            // answered strictly for the exact current PTY size.
            let startup = unsafe { Terminal::load(&library, 80, 24) }.and_then(|terminal| {
                let engine = terminal.engine();
                let turns = turns::Turns::new(
                    engine,
                    (80, 24),
                    pty_resize,
                    on_held_output,
                    on_main_changed,
                    turn_input,
                    timings,
                )?;
                Ok((terminal, turns))
            });
            let (mut terminal, mut turns) = match startup {
                Ok(pair) => {
                    let _ = initialized.send(Ok(()));
                    pair
                }
                Err(error) => {
                    let _ = initialized.send(Err(error));
                    return;
                }
            };
            let mut revision: u64 = 1;
            let mut next_rev: u64 = 1;
            let mut live = Picture::default();
            let mut gate = Gate::default();
            loop {
                let gate_deadline = gate.deadline();
                let turn_deadline = turns.deadline(revision, gate.holding());
                let deadline = match (gate_deadline, turn_deadline) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                let request = match deadline {
                    None => match queue.recv() {
                        Ok(request) => request,
                        Err(_) => break,
                    },
                    Some(deadline) => {
                        let wait = deadline.saturating_duration_since(Instant::now());
                        match queue.recv_timeout(wait) {
                            Ok(request) => request,
                            Err(RecvTimeoutError::Timeout) => {
                                let now = Instant::now();
                                gate.settle(
                                    now,
                                    &mut terminal,
                                    &mut revision,
                                    &mut next_rev,
                                    &mut live,
                                    on_change.as_ref(),
                                );
                                turns.maybe_run_turn(&mut turns::TurnContext {
                                    main: &mut terminal,
                                    revision: &mut revision,
                                    next_rev: &mut next_rev,
                                    live: &mut live,
                                    gate: &mut gate,
                                    queue: &queue,
                                    input: &input,
                                    on_change: on_change.as_ref(),
                                });
                                if turns.is_disconnected() {
                                    break;
                                }
                                continue;
                            }
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                };
                match request {
                    Render::Data(bytes) => {
                        let now = Instant::now();
                        turns.observe_main_data(&bytes, now, &input);
                        let should_notify = gate.feed(
                            &bytes,
                            now,
                            &mut terminal,
                            &mut revision,
                            &mut next_rev,
                            &mut live,
                        );
                        if should_notify {
                            Gate::notify(on_change.as_ref());
                        }
                        gate.settle(
                            now,
                            &mut terminal,
                            &mut revision,
                            &mut next_rev,
                            &mut live,
                            on_change.as_ref(),
                        );
                    }
                    Render::Resize(cols, rows) => {
                        let mut ctx = turns::TurnContext {
                            main: &mut terminal,
                            revision: &mut revision,
                            next_rev: &mut next_rev,
                            live: &mut live,
                            gate: &mut gate,
                            queue: &queue,
                            input: &input,
                            on_change: on_change.as_ref(),
                        };
                        let _ = turns.resize_main(cols, rows, &mut ctx, false);
                    }
                    Render::OtherSizes(sizes) => {
                        turns.set_other_sizes(sizes);
                        let mut ctx = turns::TurnContext {
                            main: &mut terminal,
                            revision: &mut revision,
                            next_rev: &mut next_rev,
                            live: &mut live,
                            gate: &mut gate,
                            queue: &queue,
                            input: &input,
                            on_change: on_change.as_ref(),
                        };
                        turns.tell_view(&mut ctx);
                    }
                    Render::Hurry => {}
                    #[cfg(all(test, unix))]
                    Render::DeviceDrawing(size, reply) => {
                        let _ = reply.send(turns.device_drawing(size));
                    }
                    #[cfg(all(test, unix))]
                    Render::TurnStats(reply) => {
                        let _ = reply.send(turns.stats);
                    }
                    Render::Inspect(inspect) => {
                        gate.settle(
                            Instant::now(),
                            &mut terminal,
                            &mut revision,
                            &mut next_rev,
                            &mut live,
                            on_change.as_ref(),
                        );
                        let frame = if gate.holding() && live.0.is_some() {
                            live.0.as_ref().map(|p| p.frame.as_ref())
                        } else {
                            live.current(&mut terminal, revision)
                                .ok()
                                .map(|p| p.frame.as_ref())
                        };
                        inspect(frame);
                    }
                    Render::Begin => {
                        gate.settle(
                            Instant::now(),
                            &mut terminal,
                            &mut revision,
                            &mut next_rev,
                            &mut live,
                            on_change.as_ref(),
                        );
                        // Without it the next output has a guessed start.
                        let frame = if gate.holding() && live.0.is_some() {
                            live.0.as_ref().map(|p| Arc::clone(&p.frame))
                        } else {
                            live.current(&mut terminal, revision)
                                .ok()
                                .map(|p| Arc::clone(&p.frame))
                        };
                        if let Some(frame) = frame {
                            let _ = shell::begin(&mut terminal, &frame);
                        }
                    }
                    Render::CancelLine => {
                        let _ = terminal.cancel_line();
                    }
                    Render::Printed(reply) => {
                        let _ = reply.send(shell::read(&mut terminal));
                    }
                    Render::Snapshot(ask) => {
                        gate.settle(
                            Instant::now(),
                            &mut terminal,
                            &mut revision,
                            &mut next_rev,
                            &mut live,
                            on_change.as_ref(),
                        );
                        let held = gate.holding();
                        let mut ctx = turns::TurnContext {
                            main: &mut terminal,
                            revision: &mut revision,
                            next_rev: &mut next_rev,
                            live: &mut live,
                            gate: &mut gate,
                            queue: &queue,
                            input: &input,
                            on_change: on_change.as_ref(),
                        };
                        turns.ask(ask, held, &mut ctx);
                        // A program that never stops writing leaves no other
                        // time for it.
                        if turns.is_asked() {
                            turns.maybe_run_turn(&mut ctx);
                        }
                    }
                }
            }
        });
        ready
            .recv()
            .context("Ghostty renderer stopped during startup")??;
        Ok(Self(requests))
    }

    /// Shows the frame that a test keeps here.
    #[cfg(test)]
    pub fn drawn(screen: std::sync::Arc<std::sync::Mutex<Frame>>) -> Self {
        let (requests, queue) = mpsc::sync_channel(QUEUE_CAPACITY);
        thread::spawn(move || {
            for request in queue {
                match request {
                    Render::Snapshot(Ask { reply, .. }) => {
                        let _ = reply.send(Ok(Snapshot::owned(Screen {
                            revision: 0,
                            frame: Some(screen.lock().unwrap().clone()),
                            exit_code: None,
                            history_rows: 0,
                            kept: Some(0),
                            view: None,
                        })));
                    }
                    Render::Inspect(inspect) => inspect(Some(&screen.lock().unwrap())),
                    Render::Printed(reply) => {
                        let _ = reply.send(Ok(Printed::default()));
                    }
                    #[cfg(unix)]
                    Render::DeviceDrawing(_, reply) => {
                        let _ = reply.send(None);
                    }
                    #[cfg(unix)]
                    Render::TurnStats(reply) => {
                        let _ = reply.send(turns::TurnStats::default());
                    }
                    Render::Data(_)
                    | Render::Resize(_, _)
                    | Render::OtherSizes(_)
                    | Render::Hurry
                    | Render::Begin
                    | Render::CancelLine => {}
                }
            }
        });
        Self(requests)
    }

    /// Its screen is always the one that the asking one has.
    #[cfg(all(test, feature = "reach-setup"))]
    pub fn unchanged() -> Self {
        let (requests, queue) = mpsc::sync_channel(QUEUE_CAPACITY);
        thread::spawn(move || {
            for request in queue {
                match request {
                    Render::Snapshot(Ask { want, reply }) => {
                        let _ = reply.send(Ok(Snapshot::owned(Screen {
                            revision: want.seen.unwrap_or_default(),
                            frame: None,
                            exit_code: None,
                            history_rows: 0,
                            kept: Some(0),
                            view: None,
                        })));
                    }
                    #[cfg(unix)]
                    Render::DeviceDrawing(_, reply) => {
                        let _ = reply.send(None);
                    }
                    #[cfg(unix)]
                    Render::TurnStats(reply) => {
                        let _ = reply.send(turns::TurnStats::default());
                    }
                    _ => {}
                }
            }
        });
        Self(requests)
    }

    /// Says when someone asks for the screen, and answers with the next one
    /// that the test sends.
    #[cfg(test)]
    pub fn held() -> (Self, mpsc::Receiver<()>, mpsc::Sender<Frame>) {
        let (requests, queue) = mpsc::sync_channel(QUEUE_CAPACITY);
        let (ask, asked) = mpsc::channel();
        let (show, shown) = mpsc::channel();
        thread::spawn(move || {
            for request in queue {
                match request {
                    Render::Snapshot(Ask { reply, .. }) => {
                        let _ = ask.send(());
                        let Ok(frame) = shown.recv() else { return };
                        let _ = reply.send(Ok(Snapshot::owned(Screen {
                            revision: 0,
                            frame: Some(frame),
                            exit_code: None,
                            history_rows: 0,
                            kept: Some(0),
                            view: None,
                        })));
                    }
                    #[cfg(unix)]
                    Render::DeviceDrawing(_, reply) => {
                        let _ = reply.send(None);
                    }
                    #[cfg(unix)]
                    Render::TurnStats(reply) => {
                        let _ = reply.send(turns::TurnStats::default());
                    }
                    _ => {}
                }
            }
        });
        (Self(requests), asked, show)
    }

    /// Keep the allocation when the owner has to wait for space. A dead
    /// renderer no longer consumes bytes, but raw PTY history still does.
    pub(super) fn try_feed(&self, bytes: &[u8]) -> Result<(), Vec<u8>> {
        match self.0.try_send(Render::Data(bytes.to_vec())) {
            Err(mpsc::TrySendError::Full(Render::Data(bytes))) => Err(bytes),
            _ => Ok(()),
        }
    }

    pub(super) fn feed_pending(&self, bytes: Vec<u8>) {
        let _ = self.0.send(Render::Data(bytes));
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.0
            .try_send(Render::Resize(cols, rows))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))
    }

    pub(crate) fn set_other_sizes(&self, sizes: Vec<(u16, u16)>) {
        let _ = self.0.try_send(Render::OtherSizes(sizes));
    }

    pub(crate) fn hurry(&self) {
        let _ = self.0.try_send(Render::Hurry);
    }

    #[cfg(all(test, unix))]
    pub(crate) fn device_drawing(&self, size: (u16, u16)) -> Result<Option<DeviceDrawing>> {
        let (reply, read) = mpsc::sync_channel(1);
        self.0
            .try_send(Render::DeviceDrawing(size, reply))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))?;
        read.recv_timeout(Duration::from_secs(2))
            .context("Ghostty renderer did not answer")
    }

    #[cfg(all(test, unix))]
    pub(crate) fn turn_stats(&self) -> Result<turns::TurnStats> {
        let (reply, read) = mpsc::sync_channel(1);
        self.0
            .try_send(Render::TurnStats(reply))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))?;
        read.recv_timeout(Duration::from_secs(2))
            .context("Ghostty renderer did not answer")
    }

    #[cfg(test)]
    pub(crate) fn try_fill_queue_for_test(&self) -> bool {
        self.0.try_send(Render::Resize(80, 24)).is_err()
    }

    /// Inspect the cached live frame without cloning it. The callback runs
    /// on the renderer thread and must never wait for the PTY. A full queue
    /// drops it so that the monitor can retry on its next observation.
    pub(crate) fn inspect(&self, inspect: impl FnOnce(Option<&Frame>) + Send + 'static) {
        let _ = self.0.try_send(Render::Inspect(Box::new(inspect)));
    }

    /// Notes the row of the cursor as the start of a command. It never waits,
    /// because the key that follows it must not wait either.
    pub(crate) fn begin(&self) {
        let _ = self.0.try_send(Render::Begin);
    }

    pub(crate) fn cancel_line(&self) {
        let _ = self.0.try_send(Render::CancelLine);
    }

    /// The last command of a shell and what it printed.
    pub(crate) fn printed(&self) -> Result<Printed> {
        let (reply, read) = mpsc::sync_channel(1);
        self.0
            .try_send(Render::Printed(reply))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))?;
        read.recv_timeout(Duration::from_secs(2))
            .context("Ghostty renderer did not answer")?
    }

    pub fn snapshot(&self, revision: Option<u64>, history_rows: u32) -> Result<Screen> {
        Ok(self.read(revision, history_rows, false)?.raw())
    }

    #[cfg(test)]
    fn snapshot_for_viewer(&self, revision: Option<u64>, history_rows: u32) -> Result<Screen> {
        Ok(self.read(revision, history_rows, true)?.raw())
    }

    pub(crate) fn read(&self, seen: Option<u64>, back: u32, viewer: bool) -> Result<Snapshot> {
        self.read_for(Want {
            seen,
            back,
            viewer,
            ..Want::default()
        })
    }

    pub(crate) fn read_for(&self, want: Want) -> Result<Snapshot> {
        self.ask_for(want)?
            .recv_timeout(patience())
            .context("Ghostty renderer did not answer")?
    }

    /// The same for someone who waits later, or for many at once.
    pub(crate) fn ask_for(&self, want: Want) -> Result<mpsc::Receiver<Result<Snapshot>>> {
        let (reply, read) = mpsc::sync_channel(1);
        self.0
            .try_send(Render::Snapshot(Ask { want, reply }))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))?;
        Ok(read)
    }
}

/// Live pixels stay shared until the reader has inspected and encoded them.
/// This keeps packing and any required raw copies off the PTY renderer thread.
pub(crate) struct Snapshot {
    screen: Screen,
    live: Option<Arc<Frame>>,
}

impl Snapshot {
    pub(crate) fn owned(screen: Screen) -> Self {
        Self { screen, live: None }
    }

    /// All of it but the pixels.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn screen(&self) -> &Screen {
        &self.screen
    }

    pub(crate) fn frame(&self) -> Option<&Frame> {
        self.live.as_deref().or(self.screen.frame.as_ref())
    }

    pub(crate) fn raw(mut self) -> Screen {
        if let Some(frame) = self.live {
            self.screen.frame = Some(Arc::unwrap_or_clone(frame));
        }
        self.screen
    }

    pub(crate) fn sent(mut self, packed: bool) -> Screen {
        if packed
            && let Some(frame) = &self.live
            && let Some(view) = &mut self.screen.view
        {
            view.packed = Some(PackedFrame::pack(frame));
            return self.screen;
        }
        self.raw().sent(packed)
    }
}

// Byte revisions still advance on every write. A viewer can keep its own
// revision while every observed picture since that revision is identical.
// History requests and consumers tracking raw output keep their original semantics.
#[derive(Default)]
struct Picture(Option<Visible>);

/// Nobody can tell these two apart. An empty cell looks like one with a space,
/// and a program that draws again can swap them.
fn looks_same(one: &Frame, two: &Frame) -> bool {
    let blank = |cell: &Cell| matches!(cell.text.as_str(), "" | " ");
    let marks = CellStyle::INVERSE | CellStyle::UNDERLINE | CellStyle::STRIKE | CellStyle::OVERLINE;
    let plain = |cell: &Cell| blank(cell) && !cell.style.has(marks);
    let ground = |cell: &Cell| (cell.background, cell.style.background, cell.selected);
    let cell = |(a, b): (&Cell, &Cell)| a == b || plain(a) && plain(b) && ground(a) == ground(b);
    let row = |(a, b): (&Vec<Cell>, &Vec<Cell>)| a.len() == b.len() && a.iter().zip(b).all(cell);
    one.cursor == two.cursor
        && one.background == two.background
        && one.rows.len() == two.rows.len()
        && one.rows.iter().zip(&two.rows).all(row)
}

struct Visible {
    since: u64,
    revision: u64,
    frame: Arc<Frame>,
    view: ScreenView,
    kept: Option<u64>,
}

impl Picture {
    fn replace(&mut self, revision: u64, frame: Frame, view: ScreenView, kept: Option<u64>) {
        if let Some(old) = &mut self.0
            && revision > old.revision
            && old.kept == kept
            && old.view == view
            && looks_same(&old.frame, &frame)
        {
            old.revision = revision;
            return;
        }
        self.0 = Some(Visible {
            since: revision,
            revision,
            frame: Arc::new(frame),
            view,
            kept,
        });
    }

    fn current(&mut self, terminal: &mut Terminal, revision: u64) -> Result<&Visible> {
        if self.0.as_ref().is_none_or(|v| v.revision != revision) {
            let (frame, view) = terminal.screen()?;
            self.replace(revision, frame, view, terminal.kept().ok());
        }
        Ok(self.0.as_ref().unwrap())
    }

    fn snapshot(
        &mut self,
        terminal: &mut Terminal,
        revision: u64,
        seen: Option<u64>,
        rows: u32,
        viewer: bool,
    ) -> Result<Snapshot> {
        if seen == Some(revision) {
            return Ok(Snapshot::owned(Screen {
                revision,
                history_rows: rows,
                frame: None,
                view: None,
                kept: terminal.kept().ok(),
                exit_code: None,
            }));
        }
        if rows > 0 {
            let (frame, history_rows, view) = terminal.history(rows)?;
            return Ok(Snapshot::owned(Screen {
                revision,
                history_rows,
                frame: Some(frame),
                view: Some(view),
                kept: terminal.kept().ok(),
                exit_code: None,
            }));
        }
        Ok(self.current(terminal, revision)?.render(seen, viewer))
    }
}

impl Visible {
    fn render(&self, seen: Option<u64>, viewer: bool) -> Snapshot {
        let same = seen.filter(|rev| viewer && (self.since..=self.revision).contains(rev));
        Snapshot {
            live: same.is_none().then(|| Arc::clone(&self.frame)),
            screen: Screen {
                revision: same.unwrap_or(self.revision),
                frame: None,
                view: same.is_none().then(|| self.view.clone()),
                kept: self.kept,
                history_rows: 0,
                exit_code: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Cell, Rgb};

    fn filled(cols: usize, rows: usize) -> Visible {
        let cell = Cell {
            text: "x".into(),
            foreground: Rgb(1, 2, 3),
            background: Rgb::default(),
            style: Default::default(),
            selected: false,
        };
        Visible {
            since: 5,
            revision: 7,
            kept: Some(54),
            frame: Arc::new(Frame {
                rows: vec![vec![cell; cols]; rows],
                cursor: Some((2, 1)),
                background: Rgb::default(),
            }),
            view: ScreenView {
                pastes: true,
                ..ScreenView::default()
            },
        }
    }

    #[test]
    fn packed_viewers_share_live_cells_and_match_owned_screens() -> Result<()> {
        let visible = filled(80, 24);
        for packed in [true, false] {
            let snapshot = visible.render(None, true);
            assert!(snapshot.screen.frame.is_none());
            assert!(std::ptr::eq(
                snapshot.frame().unwrap(),
                visible.frame.as_ref()
            ));
            let sent = snapshot.sent(packed);
            assert_eq!(Arc::strong_count(&visible.frame), 1);
            let expected = visible.render(None, true).raw().sent(packed);
            assert_eq!(serde_json::to_vec(&sent)?, serde_json::to_vec(&expected)?);
            assert_eq!(sent.frame.is_none(), packed);
            let mut history = visible.render(None, false).raw();
            history.history_rows = 10;
            let history = Snapshot::owned(history).sent(packed);
            assert_eq!(history.history_rows, 10);
            assert_eq!(history.frame.is_none(), packed);
        }
        Ok(())
    }

    #[test]
    #[ignore = "Run optimized with --ignored --nocapture to compare viewer encoding costs"]
    fn benchmark_live_viewer_packing() {
        use std::{hint::black_box, time::Instant};
        for (cols, rows) in [(80, 24), (200, 60)] {
            let visible = filled(cols, rows);
            for shared in [false, true] {
                let start = Instant::now();
                for _ in 0..200 {
                    let snapshot = black_box(&visible).render(None, true);
                    black_box(if shared {
                        snapshot.sent(true)
                    } else {
                        snapshot.raw().sent(true)
                    });
                }
                eprintln!(
                    "{cols}x{rows} shared={shared} averaging {:?} per frame",
                    start.elapsed() / 200
                );
            }
        }
    }

    #[test]
    fn nobody_can_tell_an_empty_cell_from_a_space() {
        let frame = |cell: Cell| Frame {
            rows: vec![vec![cell; 3]],
            background: Rgb::default(),
            cursor: None,
        };
        let cell = |text: &str| Cell {
            text: text.into(),
            foreground: Rgb(9, 9, 9),
            background: Rgb::default(),
            style: CellStyle::default(),
            selected: false,
        };
        let empty = frame(cell(""));
        assert!(looks_same(&empty, &frame(cell(" "))));
        let mut other = cell(" ");
        other.foreground = Rgb(1, 2, 3);
        assert!(looks_same(&empty, &frame(other.clone())));
        // This color shows once the cell has a line under it.
        other.style.flags = CellStyle::UNDERLINE;
        assert!(!looks_same(&empty, &frame(other)));
        let mut other = cell(" ");
        other.background = Rgb(1, 2, 3);
        assert!(!looks_same(&empty, &frame(other)));
        assert!(!looks_same(&empty, &frame(cell("x"))));
        let mut moved = frame(cell(""));
        moved.cursor = Some((1, 0));
        assert!(!looks_same(&empty, &moved));
    }

    #[test]
    fn duplicates_skip_only_matching_viewers_and_preserve_raw_output() {
        let mut cache = Picture::default();
        let mut frame = Frame {
            rows: vec![vec![Cell {
                style: Default::default(),
                text: "a".into(),
                foreground: Rgb(1, 2, 3),
                background: Rgb::default(),
                selected: false,
            }]],
            cursor: None,
            background: Rgb::default(),
        };
        let mut view = ScreenView::default();
        for rev in [7, 8, 10] {
            cache.replace(rev, frame.clone(), view.clone(), Some(0));
        }
        let v = cache.0.as_ref().unwrap();
        for seen in [7, 8] {
            let same = v.render(Some(seen), true).raw();
            assert_eq!(same.revision, seen);
            assert!(same.frame.is_none() && same.view.is_none());
        }
        for (seen, viewer) in [
            (None, true),
            (Some(6), true),
            (Some(7), false),
            (Some(11), true),
        ] {
            let full = v.render(seen, viewer).raw();
            assert_eq!(full.revision, 10);
            assert_eq!(full.frame.as_ref(), Some(&frame));
        }
        for rev in 11..=15 {
            match rev {
                11 => frame.cursor = Some((0, 0)),
                12 => frame.rows[0][0].foreground = Rgb(3, 2, 1),
                13 => view.pastes = true,
                14 => view.scrolled += 1,
                _ => {}
            }
            cache.replace(rev, frame.clone(), view.clone(), Some(u64::from(rev == 15)));
            assert!(
                cache
                    .0
                    .as_ref()
                    .unwrap()
                    .render(Some(rev - 1), true)
                    .frame()
                    .is_some()
            );
        }
    }

    #[test]
    fn repeated_terminal_redraws_do_not_cross_the_viewer_connection() -> Result<()> {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let (input, _) = mpsc::sync_channel(1);
        let renderer = Renderer::start(library.into(), PtyInput::Screen(input))?;
        let redraw = b"\x1b[HWorking...\x1b[K";
        renderer.feed_pending(redraw.to_vec());
        let seen = renderer.snapshot_for_viewer(None, 0)?.revision;
        let mut unchanged = 0;
        let mut bytes = 0;
        for _ in 0..128 {
            renderer.feed_pending(redraw.to_vec());
            let reply = renderer.snapshot_for_viewer(Some(seen), 0)?.sent(true);
            assert_eq!(reply.revision, seen);
            assert!(reply.frame.is_none() && reply.view.is_none());
            unchanged += 1;
            bytes += serde_json::to_vec(&reply)?.len();
        }
        let raw = renderer.snapshot(Some(seen), 0)?;
        assert_eq!(raw.revision, seen + 128);
        assert!(raw.frame.is_some());
        let full = serde_json::to_vec(&raw.sent(true))?.len();
        eprintln!(
            "{unchanged} identical redraws: {bytes} bytes in viewer screen bodies, {full} bytes for one packed picture"
        );
        assert!(bytes < unchanged * full);
        renderer.feed_pending(b"\x1b[2;4H".to_vec());
        let moved = renderer.snapshot_for_viewer(Some(seen), 0)?;
        assert!(moved.frame.is_some());
        renderer.feed_pending(b"\x1b[?2004h".to_vec());
        let mode = renderer.snapshot_for_viewer(Some(moved.revision), 0)?;
        assert!(mode.view.unwrap().pastes);
        assert!(renderer.snapshot_for_viewer(None, 0)?.frame.is_some());
        Ok(())
    }

    fn text_of(frame: &Frame) -> String {
        frame
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| {
                        if cell.text.is_empty() {
                            " "
                        } else {
                            cell.text.as_str()
                        }
                    })
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn inspect_text(renderer: &Renderer) -> String {
        let (tx, rx) = mpsc::sync_channel(1);
        renderer.inspect(move |frame| {
            let _ = tx.send(frame.map(text_of).unwrap_or_default());
        });
        rx.recv_timeout(Duration::from_secs(2)).unwrap()
    }

    #[test]
    fn sync_parser_tracks_split_reads_multi_params_and_ignores_osc() {
        let mut parser = SyncParser::default();
        let collect = |parser: &mut SyncParser, bytes: &[u8]| {
            let mut cursor = 0;
            let mut events = Vec::new();
            while let Some(event) = parser.next_event(bytes, cursor) {
                cursor = match event {
                    SyncEvent::Open { end } | SyncEvent::Close { end } => end,
                };
                events.push(event);
            }
            events
        };

        // Split byte-by-byte across ESC[?2026h and ESC[?1;2026;25l.
        let mut seen = Vec::new();
        for chunk in b"hi\x1b[?2026hmid\x1b[?1;2026;25l".chunks(1) {
            seen.extend(collect(&mut parser, chunk));
        }
        assert_eq!(seen.len(), 2);
        assert!(matches!(seen[0], SyncEvent::Open { end: 1 }));
        assert!(matches!(seen[1], SyncEvent::Close { end: 1 }));

        // OSC / DCS / APC strings containing literal ESC[?2026h must be ignored.
        assert!(collect(&mut parser, b"\x1b]0;\x1b[?2026h\x07").is_empty());
        assert!(collect(&mut parser, b"\x1bP\x1b[?2026h\x1b\\").is_empty());
        assert!(collect(&mut parser, b"\x1b_\x1b[?2026h\x1b\\").is_empty());

        // Charset escape \x1b(] must not enter string mode and hide a following 2026h.
        assert_eq!(
            collect(&mut parser, b"\x1b(]\x1b[?2026h"),
            vec![SyncEvent::Open { end: 11 }]
        );

        // Overflowing private parameter list is safely ignored.
        let long = format!("\x1b[?{}2026h", "1;".repeat(20));
        assert!(collect(&mut parser, long.as_bytes()).is_empty());
    }

    #[test]
    fn synchronized_output_hides_half_frames_even_when_command_is_split() -> Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let (input, _) = mpsc::sync_channel(1);
        let changes = Arc::new(AtomicUsize::new(0));
        let counter = changes.clone();
        let notify = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let renderer =
            Renderer::start_with_notify(library.into(), PtyInput::Screen(input), Some(notify))?;

        renderer.feed_pending(b"\x1b[HBEFORE".to_vec());
        let before = renderer.snapshot_for_viewer(None, 0)?;
        assert!(text_of(before.frame.as_ref().unwrap()).contains("BEFORE"));
        let notified_before = changes.load(Ordering::SeqCst);

        // Split ESC[?2026h across two reads. Flush the first chunk before
        // snapshotting the notify count so the async queue doesn't race.
        renderer.feed_pending(b"\x1b[?20".to_vec());
        let _ = inspect_text(&renderer);
        let mid_notify = changes.load(Ordering::SeqCst);
        renderer.feed_pending(b"26h\x1b[H\x1b[2JHALF".to_vec());
        let held = renderer.snapshot_for_viewer(Some(before.revision), 0)?;
        assert_eq!(held.revision, before.revision);
        assert!(held.frame.is_none());
        let held_full = renderer.snapshot_for_viewer(None, 0)?;
        assert!(text_of(held_full.frame.as_ref().unwrap()).contains("BEFORE"));
        assert!(!text_of(held_full.frame.as_ref().unwrap()).contains("HALF"));
        assert!(inspect_text(&renderer).contains("BEFORE"));
        assert!(!inspect_text(&renderer).contains("HALF"));
        assert_eq!(changes.load(Ordering::SeqCst), mid_notify);

        // Close first picture and immediately open a second one in the same chunk.
        renderer.feed_pending(b" DONE\x1b[?2026l\x1b[?2026h\x1b[H\x1b[2JHALF2".to_vec());
        let done = renderer.snapshot_for_viewer(Some(before.revision), 0)?;
        let done_text = text_of(done.frame.as_ref().unwrap());
        assert!(done_text.contains("HALF DONE"), "{done_text}");
        assert!(!done_text.contains("HALF2"), "{done_text}");
        assert!(changes.load(Ordering::SeqCst) > notified_before);
        let inspect = inspect_text(&renderer);
        assert!(
            inspect.contains("HALF DONE") && !inspect.contains("HALF2"),
            "{inspect}"
        );

        // Close second picture.
        renderer.feed_pending(b"\x1b[?2026l".to_vec());
        let second = renderer.snapshot_for_viewer(Some(done.revision), 0)?;
        assert!(text_of(second.frame.as_ref().unwrap()).contains("HALF2"));
        Ok(())
    }

    #[test]
    fn synchronized_output_releases_after_one_second_cap() -> Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let (input, _) = mpsc::sync_channel(1);
        let changes = Arc::new(AtomicUsize::new(0));
        let counter = changes.clone();
        let notify = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let renderer =
            Renderer::start_with_notify(library.into(), PtyInput::Screen(input), Some(notify))?;

        renderer.feed_pending(b"\x1b[HREADY".to_vec());
        let ready = renderer.snapshot_for_viewer(None, 0)?;
        let notified_before = changes.load(Ordering::SeqCst);

        renderer.feed_pending(b"\x1b[?2026h\x1b[H\x1b[2JSTUCK".to_vec());
        let still_held = renderer.snapshot_for_viewer(None, 0)?;
        assert!(text_of(still_held.frame.as_ref().unwrap()).contains("READY"));
        assert_eq!(changes.load(Ordering::SeqCst), notified_before);

        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1600) {
            if changes.load(Ordering::SeqCst) > notified_before {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(changes.load(Ordering::SeqCst) > notified_before);
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(900), "{elapsed:?}");
        let released = renderer.snapshot_for_viewer(Some(ready.revision), 0)?;
        assert!(text_of(released.frame.as_ref().unwrap()).contains("STUCK"));
        Ok(())
    }

    #[test]
    fn resize_keeps_last_finished_picture_until_closed_quiet_and_half_full() -> Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let (input, _) = mpsc::sync_channel(1);
        let changes = Arc::new(AtomicUsize::new(0));
        let counter = changes.clone();
        let notify = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let renderer =
            Renderer::start_with_notify(library.into(), PtyInput::Screen(input), Some(notify))?;

        renderer.feed_pending(
            b"\x1b[HLine 1\r\nLine 2\r\nLine 3\r\nLine 4\r\nLine 5\r\nLine 6".to_vec(),
        );
        let before = renderer.snapshot_for_viewer(None, 0)?;
        assert!(text_of(before.frame.as_ref().unwrap()).contains("Line 6"));
        let notified_before = changes.load(Ordering::SeqCst);

        renderer.resize(60, 20)?;
        renderer.feed_pending(b"\x1b[H\x1b[2J".to_vec());
        let held = renderer.snapshot_for_viewer(None, 0)?;
        assert_eq!(held.revision, before.revision);
        assert!(text_of(held.frame.as_ref().unwrap()).contains("Line 6"));
        assert!(inspect_text(&renderer).contains("Line 6"));
        assert_eq!(changes.load(Ordering::SeqCst), notified_before);

        // Only 1 row (less than half of 6) stays held past the quiet window.
        renderer.feed_pending(b"Sparse".to_vec());
        thread::sleep(Duration::from_millis(60));
        let still_held = renderer.snapshot_for_viewer(Some(before.revision), 0)?;
        assert_eq!(still_held.revision, before.revision);
        assert!(still_held.frame.is_none());
        assert_eq!(changes.load(Ordering::SeqCst), notified_before);

        // At least half full (4 of 6) publishes once quiet for 30 ms.
        renderer.feed_pending(b"\x1b[HNew 1\r\nNew 2\r\nNew 3\r\nNew 4".to_vec());
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(400) {
            if changes.load(Ordering::SeqCst) > notified_before {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(changes.load(Ordering::SeqCst) > notified_before);
        let after = renderer.snapshot_for_viewer(Some(before.revision), 0)?;
        let after_text = text_of(after.frame.as_ref().unwrap());
        assert!(after_text.contains("New 4"), "{after_text}");
        Ok(())
    }

    #[test]
    fn plain_output_without_synchronized_mode_publishes_without_delay() -> Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let (input, _) = mpsc::sync_channel(1);
        let changes = Arc::new(AtomicUsize::new(0));
        let counter = changes.clone();
        let notify = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let renderer =
            Renderer::start_with_notify(library.into(), PtyInput::Screen(input), Some(notify))?;

        let start = Instant::now();
        renderer.feed_pending(b"hello plain".to_vec());
        let snap = renderer.snapshot_for_viewer(None, 0)?;
        let elapsed = start.elapsed();
        assert!(text_of(snap.frame.as_ref().unwrap()).contains("hello plain"));
        assert!(changes.load(Ordering::SeqCst) >= 1);
        assert!(elapsed < Duration::from_millis(100), "{elapsed:?}");
        Ok(())
    }
}
