//! Read-only screen updates. All panes on one host share one extra client.
//! The keyboard connection is independent of this reader. Each watch has
//! exactly one answer, so a slow or hidden window cannot collect a backlog.
use eframe::egui::{Context, Id};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, Reply, Screen, ScreenView};

const ACTIVE: Duration = Duration::from_millis(8);
const QUIET: Duration = Duration::from_millis(40);
pub(super) const BURST: Duration = Duration::from_millis(180);
pub(super) const BACKOFF: Duration = Duration::from_secs(5);

pub(super) struct Watch {
    // Dropping the last reference cancels this exact request, including an
    // in-flight read that returns after a resize, a scroll or a reconnect.
    alive: Arc<Context>,
    answer: Receiver<Option<Posted>>,
    sender: SyncSender<Command>,
    active_until: Instant,
    typing_until: Instant,
    /// Relative to the last painted viewport, before any anchor correction.
    requested: u32,
}

enum Command {
    Watch(Request),
    Input(Weak<Context>),
}

pub(super) struct View {
    /// None forces a fresh frame even if only the history offset changed.
    pub revision: Option<u64>,
    pub history_rows: u32,
    pub scrolled: Option<u64>,
    pub previous: Option<Box<Picture>>,
    /// Someone typed here a moment ago.
    pub typing: bool,
}

// An animated CLI can write new terminal bytes without changing a single
// cell. Compare the compact runs before allocating thousands of cells or
// waking the window. The comparison also includes modes, links and cursor.
pub(super) struct Picture {
    view: ScreenView,
    kept: Option<u64>,
}

type Update = (Screen, Option<Box<Picture>>);

/// A screen on its way to the window. It is empty once a frame took it.
type Posted = Arc<Mutex<Option<Update>>>;

impl Picture {
    fn from_screen(screen: &Screen) -> Option<Box<Self>> {
        let view = screen.view.as_ref()?;
        view.packed.as_ref()?;
        Some(Box::new(Self {
            view: view.clone(),
            kept: screen.kept,
        }))
    }

    fn matches(&self, screen: &Screen) -> bool {
        self.kept == screen.kept && screen.view.as_ref() == Some(&self.view)
    }
}

/// Lines printed while reading history push the desired row further back.
/// Keep the same one-correction limit even for a constantly scrolling CLI.
pub(super) fn anchored_rows(scrolled: Option<u64>, screen: &Screen) -> Option<u32> {
    if screen.history_rows == 0 {
        return None;
    }
    let more = screen.view.as_ref()?.scrolled.saturating_sub(scrolled?);
    let rows = u64::from(screen.history_rows)
        .saturating_add(more)
        .min(u64::from(super::HISTORY)) as u32;
    (rows > screen.history_rows).then_some(rows)
}

struct Request {
    alive: Weak<Context>,
    answer: SyncSender<Option<Posted>>,
    session: u64,
    view: View,
    next: Instant,
    active_until: Instant,
    /// Until then a newer screen takes the place of the posted one.
    typing_until: Instant,
    posted: Option<Posted>,
}

impl Watch {
    /// Let a slow history request finish while the wheel keeps moving. The
    /// UI holds the newest target, so a hundred events cost at most one
    /// additional read. Never show a page past the target or away from it.
    pub(super) fn progresses(&self, painted: u32, target: u32) -> bool {
        target > 0
            && self.requested > 0
            && ((painted < self.requested && self.requested <= target)
                || (painted > self.requested && self.requested >= target))
    }

    /// A completed page can include extra rows printed during the read.
    /// Keep the target anchored to the same lines as that intermediate page.
    pub(super) fn remaining(&self, target: u32, screen: &Screen) -> Option<u32> {
        if target == self.requested || target == 0 || screen.history_rows == 0 {
            return None;
        }
        let shown = screen.history_rows;
        let limit = if shown < self.requested {
            // The renderer clamped our first request at the top of history.
            shown
        } else {
            screen
                .kept
                .unwrap_or(u64::MAX)
                .min(u64::from(super::HISTORY)) as u32
        };
        let next = target
            .saturating_add(shown.saturating_sub(self.requested))
            .min(limit);
        (next != shown).then_some(next)
    }

    pub(super) fn start(
        ctx: &Context,
        endpoint: &Path,
        session: u64,
        view: View,
        active: bool,
    ) -> Option<Self> {
        let id = Id::new(("terminal-screen-reader", endpoint));
        let sender = ctx.data(|d| d.get_temp::<SyncSender<Command>>(id));
        let sender = match sender {
            Some(sender) => sender,
            None => {
                // Never connect to the host or start a thread under a UI lock.
                let endpoint = endpoint.to_owned();
                let (sender, requests) = mpsc::sync_channel(32);
                std::thread::Builder::new()
                    .name("terminal-screen-reader".into())
                    .spawn(move || read(endpoint, requests))
                    .ok()?;
                ctx.data_mut(|d| d.insert_temp(id, sender.clone()));
                sender
            }
        };
        Self::submit(ctx, session, view, active, sender)
    }

    /// Start while handling the gesture. Waiting until the next UI pass
    /// would cancel each request in that same pass during continuous scroll.
    pub(super) fn replace(self, session: u64, view: View) -> Option<Self> {
        Self::submit(&self.alive, session, view, true, self.sender)
    }

    fn submit(
        ctx: &Context,
        session: u64,
        view: View,
        active: bool,
        sender: SyncSender<Command>,
    ) -> Option<Self> {
        let (watch, request) = Self::new(ctx, session, view, active, sender);
        watch.sender.try_send(Command::Watch(request)).ok()?;
        Some(watch)
    }

    fn new(
        ctx: &Context,
        session: u64,
        view: View,
        active: bool,
        sender: SyncSender<Command>,
    ) -> (Self, Request) {
        let alive = Arc::new(ctx.clone());
        let requested = view.history_rows;
        let (answer, receive) = mpsc::sync_channel(1);
        let now = Instant::now();
        let active_until = if active { now + BURST } else { now };
        let typing_until = if view.typing { now + BURST } else { now };
        let request = Request {
            alive: Arc::downgrade(&alive),
            answer,
            session,
            view,
            next: if active { now } else { now + QUIET },
            active_until,
            typing_until,
            posted: None,
        };
        (
            Self {
                alive,
                answer: receive,
                sender,
                active_until,
                typing_until,
                requested,
            },
            request,
        )
    }

    /// A key can arrive during a read or after its answer was posted. Keep
    /// that answer. Waking a quiet reader is only a latency hint, so never
    /// wait for queue space and never replace another pane's watch.
    pub(super) fn input(&mut self, now: Instant) {
        if self.active_until.min(self.typing_until) <= now + ACTIVE
            && self
                .sender
                .try_send(Command::Input(Arc::downgrade(&self.alive)))
                .is_ok()
        {
            self.active_until = now + BURST;
            self.typing_until = now + BURST;
        }
    }

    /// Empty until the revision changes or the process exits. A failed
    /// second connection falls back to the pane's original client.
    pub(super) fn update(&self) -> Result<Update, TryRecvError> {
        let posted = self.answer.try_recv()?.ok_or(TryRecvError::Disconnected)?;
        let update = posted.lock().unwrap().take();
        update.ok_or(TryRecvError::Disconnected)
    }
}

impl Request {
    fn finish(&self, screen: Option<Posted>) {
        if let Some(ctx) = self.alive.upgrade()
            && self.answer.try_send(screen).is_ok()
        {
            // A nonzero delay asks egui for one pass. Its usual next-frame
            // allowance makes this immediate without a second idle redraw.
            ctx.request_repaint_after(Duration::from_millis(1));
        }
    }

    /// Gives a screen to the window. A program that writes a lot fills the
    /// place before the letter comes that someone waits for, and the next
    /// frame can be far. The newest screen is there for it.
    fn post(&mut self, update: Update) {
        if let Some(posted) = &self.posted {
            if let Some(waiting) = &mut *posted.lock().unwrap() {
                if update.0.frame.is_some() {
                    *waiting = update;
                } else {
                    // The program ended, and its last picture still waits.
                    waiting.0.exit_code = update.0.exit_code;
                }
            }
            return;
        }
        let posted = Arc::new(Mutex::new(Some(update)));
        self.finish(Some(Arc::clone(&posted)));
        self.posted = Some(posted);
    }

    /// Whether a frame can still take a newer screen than the posted one.
    fn refreshes(&self, now: Instant) -> bool {
        let waits = |posted: &Posted| posted.lock().unwrap().is_some();
        now < self.typing_until
            && self.view.history_rows == 0
            && self.posted.as_ref().is_some_and(waits)
    }

    /// The window has these pixels, or the next frame takes them.
    fn shows(&self, screen: &Screen) -> bool {
        let same = |old: &Option<Box<Picture>>| old.as_ref().is_some_and(|old| old.matches(screen));
        match &self.posted {
            Some(posted) => {
                let posted = posted.lock().unwrap();
                posted.as_ref().is_some_and(|(_, old)| same(old))
            }
            None => same(&self.view.previous),
        }
    }

    /// True while we are still waiting for a change.
    fn poll(&mut self, now: Instant, call: impl FnOnce(Action) -> Option<Reply>) -> bool {
        if self.alive.strong_count() == 0 {
            return false;
        }
        if self.posted.is_some() && !self.refreshes(now) {
            return false;
        }
        if now < self.next {
            return true;
        }
        let reply = call(Action::Screen {
            session: self.session,
            revision: self.view.revision,
            history_rows: self.view.history_rows,
            packed: true,
        });
        if self.alive.strong_count() == 0 {
            return false;
        }
        match reply {
            Some(Reply::Screen(mut screen))
                if Some(screen.revision) != self.view.revision || screen.exit_code.is_some() =>
            {
                if let Some(rows) = anchored_rows(self.view.scrolled, &screen) {
                    // Never unpack or show the intermediate, shifted picture.
                    self.view = View {
                        revision: None,
                        history_rows: rows,
                        scrolled: None,
                        previous: None,
                        typing: self.view.typing,
                    };
                    self.next = now;
                    return true;
                }
                if screen.exit_code.is_none()
                    && self.view.revision.is_some()
                    && self.view.history_rows == screen.history_rows
                    && self.shows(&screen)
                {
                    // Acknowledge the bytes only on this watch. A scroll,
                    // reconnect or change of pane always fetches its own image.
                    self.view.revision = Some(screen.revision);
                } else {
                    // Unpack once, here, before waking the window.
                    let previous = Picture::from_screen(&screen);
                    let Ok(frame) = screen.picture() else {
                        self.finish(None);
                        return false;
                    };
                    let (revision, ended) = (screen.revision, screen.exit_code.is_some());
                    screen.frame = frame;
                    self.post((screen, previous));
                    if ended || !self.refreshes(now) {
                        return false;
                    }
                    self.view.revision = Some(revision);
                }
            }
            Some(Reply::Screen(_)) => {}
            Some(Reply::Error(message)) if message == "Ghostty renderer is busy" => {}
            _ => {
                self.finish(None);
                return false;
            }
        }
        // Repeated byte revisions with identical pixels are idle too.
        self.next = now
            + if now < self.active_until {
                ACTIVE
            } else {
                QUIET
            };
        true
    }
}

fn receive(current: &mut Vec<Request>, command: Command, now: Instant) {
    match command {
        Command::Watch(request) => current.push(request),
        Command::Input(alive) => {
            if let Some(request) = current.iter_mut().find(|r| r.alive.ptr_eq(&alive)) {
                request.next = now;
                request.active_until = now + BURST;
                request.typing_until = now + BURST;
            }
        }
    }
}

/// Waits for a command, at most until this moment. On Windows a wait on a
/// channel can end 9 ms late, and two reads are only 8 ms apart. A short
/// sleep ends in time there. A command waits for one of them at most.
fn wait(requests: &Receiver<Command>, until: Instant) -> Result<Command, RecvTimeoutError> {
    const NAP: Duration = Duration::from_millis(2);
    let left = || until.saturating_duration_since(Instant::now());
    if !cfg!(windows) || left() > ACTIVE {
        return requests.recv_timeout(left());
    }
    loop {
        match requests.try_recv() {
            Ok(command) => return Ok(command),
            Err(TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
            Err(TryRecvError::Empty) if left().is_zero() => return Err(RecvTimeoutError::Timeout),
            Err(TryRecvError::Empty) => std::thread::sleep(left().min(NAP)),
        }
    }
}

fn read(endpoint: PathBuf, requests: Receiver<Command>) {
    let mut client = None;
    let mut current: Vec<Request> = Vec::new();
    loop {
        let next = current.iter().map(|request| request.next).min();
        let incoming = match next {
            Some(next) => wait(&requests, next),
            None if client.is_some() => requests.recv_timeout(Duration::from_secs(2)),
            None => requests.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match incoming {
            Ok(command) => receive(&mut current, command, Instant::now()),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) if current.is_empty() => {
                // Give the connection back when no terminal is visible.
                client = None;
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let mut lost = false;
        current.retain_mut(|request| {
            request.poll(Instant::now(), |action| {
                if lost {
                    return None;
                }
                if client.is_none() {
                    client = Client::connect(&endpoint).ok();
                }
                let reply = client.as_mut().and_then(|client| client.call(action).ok());
                lost = reply.is_none();
                reply
            })
        });
        if lost {
            // Verify every pane on its own connection after a host restart.
            // Do not silently reuse an old session on a new connection.
            client = None;
            for command in requests.try_iter() {
                receive(&mut current, command, Instant::now());
            }
            for request in current.drain(..) {
                request.finish(None);
            }
        }
    }
}

#[cfg(test)]
mod tests;
