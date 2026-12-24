//! The thread that holds the connection of a terminal. The page tells it what
//! someone does, and finds in a mailbox what the host says.
use super::{
    Connection, KeptScreens, Message, Stream,
    commands::{Bell, Delivery},
    connect_device, new_renderer,
    pace::Pace,
    panes::{Lines, Mailbox, Rendered},
    remote_operation,
};
use anyhow::{Result, anyhow};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};
use togle_native_reach::{
    ClosedPane, NoTerminalAccess, TerminalInUse, TerminalPlace, TerminalStream, TerminalUpdate,
};
use togle_native_terminal::{Terminal, canvas::ScreenPlace};
use togle_session::{Provider, Wheel};

/// The size of a terminal until its host says how large it is.
const COLUMNS: u16 = 52;
const ROWS: u16 = 32;
/// Nobody sees a page that was not drawn for this long.
const LOOKS: Duration = Duration::from_secs(2);
/// After this time its stream ends.
const AWAY: Duration = Duration::from_secs(6);
/// How long the worker listens to the host before it looks after the page.
const LISTENS: Duration = Duration::from_millis(500);
/// The last keys get this long to arrive before their terminal closes.
const ARRIVES: Duration = Duration::from_secs(1);

/// What the page and its worker both hold.
#[derive(Clone)]
pub(super) struct Shared {
    mailbox: Arc<Mutex<Mailbox>>,
    notice: Arc<Mutex<Option<String>>>,
    looked: Arc<Mutex<Instant>>,
    visible: Arc<AtomicBool>,
    pub bell: Bell,
    page: egui::Context,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub fn new(page: egui::Context) -> Self {
        Self {
            mailbox: Arc::default(),
            notice: Arc::default(),
            looked: Arc::new(Mutex::new(Instant::now())),
            visible: Arc::new(AtomicBool::new(true)),
            bell: Bell::default(),
            page,
        }
    }

    pub fn mailbox(&self) -> MutexGuard<'_, Mailbox> {
        lock(&self.mailbox)
    }

    pub fn notice(&self) -> MutexGuard<'_, Option<String>> {
        lock(&self.notice)
    }

    pub fn say(&self, notice: impl Into<String>) {
        *self.notice() = Some(notice.into());
        self.wake();
    }

    /// What was said before is over.
    fn hush(&self) {
        if self.notice().take().is_some() {
            self.wake();
        }
    }

    /// The page was drawn, or kept its stream behind another page.
    pub fn look(&self, visible: bool) {
        *lock(&self.looked) = Instant::now();
        self.visible.store(visible, Ordering::Release);
    }

    fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }

    /// What someone just typed shows in the same frame.
    pub fn draw_again(&self) {
        self.page.request_discard("someone typed");
    }

    /// The page draws what is new without waiting for its next turn.
    fn wake(&self) {
        if self.is_visible() {
            self.page.request_repaint();
        }
    }

    /// A page behind Chat may never be drawn again. Remove even the slot
    /// for its open screen, so dropping it cannot cache the revoked pixels.
    /// A closed master, unlike a denial, has no error to display.
    pub(super) fn withdraw(
        &self,
        screens: &KeptScreens,
        host: &str,
        task: &str,
        denial: Option<String>,
    ) {
        screens.forget(|key| key.host == host && key.task == task);
        *self.mailbox() = Mailbox {
            master_closed: denial.is_none(),
            denied: denial.is_some(),
            result: denial.map(Err),
            ..Default::default()
        };
        self.page.request_repaint();
    }
}

pub(super) struct Worker {
    pub root: PathBuf,
    pub host: String,
    pub task: String,
    pub screens: KeptScreens,
    pub agent: Option<Provider>,
    /// The selected split. None is the terminal of the agent.
    pub pane: Option<String>,
    pub connection: Option<Box<Connection>>,
    /// Whoever used the device until now. It has one stream at a time.
    pub before: Vec<Stream>,
    pub input: Receiver<Delivery>,
    pub shared: Shared,
    pub generation: u32,
}

/// An open stream, and what the page does not know of it yet.
struct Reading {
    stream: TerminalStream,
    renderer: Terminal,
    published: bool,
    place: Option<ScreenPlace>,
    /// How many rows back an older host shows its terminal.
    history: u32,
    pace: Pace,
    /// How many of the typed bytes the program had time to show.
    taken: Option<u64>,
    /// Receipts of keys that the host may not have yet.
    keys: Vec<Arc<()>>,
    added: Option<String>,
    closed: Option<String>,
    edited: bool,
}

impl Worker {
    /// Hands on the connection of a page that was put away.
    pub fn run(mut self) -> Option<Box<Connection>> {
        let ended = self.serve();
        let connection = ended.unwrap_or_else(|error| {
            // A closed split already fell back to the master. If the master
            // is also closed, refresh the item and its grants instead of
            // offering to reconnect a nonexistent terminal.
            let denied = error.is::<NoTerminalAccess>();
            if denied || (error.is::<ClosedPane>() && self.pane.is_none()) {
                self.shared.withdraw(
                    &self.screens,
                    &self.host,
                    &self.task,
                    denied.then(|| error.to_string()),
                );
            } else {
                self.shared.mailbox().result = Some(Err(error.to_string()));
            }
            None
        });
        self.shared.wake();
        connection
    }

    /// The lifecycle callback runs even when the UI surface cannot draw.
    fn paused(&self) -> bool {
        crate::foreground::generation() != self.generation
    }

    fn serve(&mut self) -> Result<Option<Box<Connection>>> {
        let mut connection = self.connection.take();
        for before in self.before.drain(..) {
            connection = before.join().ok().flatten().or(connection);
        }
        if self.paused() {
            return Ok(None);
        }
        let reader = match connection {
            Some(connection) if connection.host == self.host => connection.reader,
            Some(connection) => connection.reader.select_device(self.host.clone())?,
            None => connect_device(self.root.clone(), self.host.clone())?,
        };
        let pane = self.pane.as_deref();
        let (stream, mut updates) = TerminalStream::open(reader, &self.task, pane, COLUMNS, ROWS)?;
        log::info!("Paired Terminal connected");
        if self.pane.is_some() {
            log::info!("Paired Terminal restored a split");
        }
        let waker = stream.waker();
        self.shared.bell.calls(move || waker.wake());
        let mut reading = Reading {
            stream,
            renderer: new_renderer(COLUMNS, ROWS)?,
            published: false,
            place: None,
            history: 0,
            pace: Pace::new(Instant::now()),
            taken: None,
            keys: Vec::new(),
            added: None,
            closed: None,
            edited: false,
        };
        let mut seen = None;
        loop {
            if self.paused() {
                reading.stream.close();
                return Ok(None);
            }
            let since = lock(&self.shared.looked).elapsed();
            if since >= AWAY {
                reading.stream.close();
                return Err(anyhow!("Terminal disconnected while the app was away."));
            }
            let visible = self.shared.is_visible() && since < LOOKS;
            reading.stream.set_visible(visible);
            self.confirm(&mut reading);
            let says = (
                reading.stream.yolo(),
                reading.stream.panes().cloned(),
                reading.stream.agent_status(),
            );
            let news = !updates.is_empty() || reading.edited || reading.closed.is_some();
            let changed = seen.as_ref() != Some(&says);
            if news || changed {
                self.publish(&mut reading, updates)?;
                if changed && !self.shared.is_visible() {
                    self.shared.page.request_repaint();
                }
                seen = Some(says);
            }
            let command = self.command(&reading);
            if self.paused() {
                reading.stream.close();
                return Ok(None);
            }
            let answer = match command {
                Ok((message, receipt)) => self.answer(&mut reading, message, receipt),
                Err(RecvTimeoutError::Timeout) => reading.live(),
                Err(RecvTimeoutError::Disconnected) => {
                    let works = self.settle(&mut reading)?;
                    let host = self.host.clone();
                    let reader = reading.stream.into_connection();
                    return Ok(works.then(|| Box::new(Connection { host, reader })));
                }
            };
            updates = match answer {
                Err(error) if error.is::<ClosedPane>() && self.pane.is_some() => {
                    reading.closed = self.pane.take();
                    let updates = self.select(&mut reading)?;
                    log::info!("Paired Terminal returned to the primary pane");
                    updates
                }
                Err(error) if error.is::<TerminalInUse>() => {
                    self.refused(&mut reading, &error);
                    Vec::new()
                }
                answer => answer?,
            };
        }
    }

    /// What the page wants next. A timeout says that the screen has its turn.
    fn command(&self, reading: &Reading) -> Result<Delivery, RecvTimeoutError> {
        if reading.stream.is_live() {
            // The bell ends the wait for the screen, so commands wait here.
            return self.input.recv_timeout(Duration::ZERO);
        }
        match reading.pace.wait(Instant::now()) {
            // Commands can come one after another. The screen is due.
            Duration::ZERO => Err(RecvTimeoutError::Timeout),
            wait => self.input.recv_timeout(wait),
        }
    }

    /// Hands back the receipts of keys once the host has them.
    fn confirm(&self, reading: &mut Reading) {
        if !reading.keys.is_empty() && !reading.stream.typing() {
            reading.keys.clear();
            self.shared.hush();
        }
        if let Some(notice) = reading.stream.take_notice() {
            self.shared.say(notice);
        }
    }

    /// The host turned the last keys away, and the terminal is still there.
    fn refused(&self, reading: &mut Reading, error: &anyhow::Error) {
        reading.keys.clear();
        self.shared.mailbox().refused = true;
        self.shared.say(error.to_string());
    }

    /// Keys on their way arrive before their terminal closes. Returns whether
    /// the host has them all.
    fn settle(&self, reading: &mut Reading) -> Result<bool> {
        let end = Instant::now() + ARRIVES;
        while reading.stream.typing() && Instant::now() < end {
            match reading.stream.follow(Duration::from_millis(50)) {
                Err(error) if error.is::<TerminalInUse>() => self.refused(reading, &error),
                Err(error) if error.is::<NoTerminalAccess>() => return Err(error),
                Err(_) => break,
                Ok(_) => {}
            }
        }
        reading.keys.clear();
        Ok(!reading.stream.typing())
    }

    /// The agent whose own terminal is selected.
    fn agent(&self) -> Option<Provider> {
        self.agent.filter(|_| self.pane.is_none())
    }

    fn publish(&self, reading: &mut Reading, updates: Vec<TerminalUpdate>) -> Result<()> {
        let newest = updates.iter().rposition(|update| update.reset);
        let mut changed = !reading.published;
        for (index, update) in updates.into_iter().enumerate() {
            reading.taken = reading.taken.max(update.taken);
            // Some only say what the program has read. A whole screen takes
            // the place of all before it.
            let shows = update.reset || !update.bytes.is_empty();
            if shows && newest.is_none_or(|newest| index >= newest) {
                reading.place = apply(&mut reading.renderer, update, self.agent())?;
                changed = true;
            }
        }
        let frame = if changed {
            let frame = reading.renderer.frame()?;
            if let Some(place) = &mut reading.place {
                place.cursor = reading.renderer.cursor_shape()?;
            }
            reading.published = true;
            Some(frame)
        } else {
            None
        };
        let result = Rendered {
            pane: self.pane.clone(),
            frame,
            place: reading.place,
            taken: reading.taken,
            instant: reading.stream.is_live(),
            history: reading.history,
            yolo: reading.stream.yolo(),
            offer: reading.stream.panes().cloned(),
            agent_status: reading.stream.agent_status(),
        };
        let mut mailbox = self.shared.mailbox();
        mailbox.publish(result);
        mailbox.closed.extend(reading.closed.take());
        if reading.added.is_some() {
            mailbox.added = reading.added.take();
        }
        mailbox.edited |= std::mem::take(&mut reading.edited);
        drop(mailbox);
        self.shared.wake();
        Ok(())
    }

    /// Reads the selected terminal from its beginning.
    fn select(&self, reading: &mut Reading) -> Result<Vec<TerminalUpdate>> {
        let pane = self.pane.as_deref();
        let updates = reading.stream.select(&self.task, pane, COLUMNS, ROWS)?;
        reading.renderer = reading.renderer.engine().terminal(COLUMNS, ROWS)?;
        reading.published = false;
        reading.place = None;
        reading.history = 0;
        reading.pace = Pace::new(Instant::now());
        reading.taken = None;
        reading.keys.clear();
        Ok(updates)
    }

    /// A receipt lasts until the host has what the command is about.
    fn answer(
        &mut self,
        reading: &mut Reading,
        message: Message,
        receipt: Option<Arc<()>>,
    ) -> Result<Vec<TerminalUpdate>> {
        match message {
            Message::Edit { token, pane, close } => {
                reading.edited = true;
                let here = pane == self.pane && reading.history == 0;
                if !here || !self.shared.is_visible() {
                    self.shared
                        .say("Check the selected terminal and try again.");
                    return Ok(Vec::new());
                }
                match reading.stream.change_pane(&token, close.as_deref()) {
                    Ok((updates, added)) => {
                        *self.shared.notice() = None;
                        reading.added = added;
                        reading.pace.read(Instant::now());
                        Ok(updates)
                    }
                    Err(error) => self.go_on(error),
                }
            }
            Message::Select(pane) => {
                *self.shared.notice() = None;
                self.settle(reading)?;
                self.pane = pane;
                let updates = self.select(reading)?;
                if self.pane.is_some() {
                    log::info!("Paired Terminal selected a split");
                }
                Ok(updates)
            }
            Message::Keys { pane, bytes } => {
                let ended = reading.stream.panes().is_some_and(|o| o.master_ended);
                if reading.history != 0 || pane != self.pane || (pane.is_none() && ended) {
                    return Ok(Vec::new());
                }
                reading.keys.extend(receipt);
                if reading.stream.is_live() {
                    // The next keys do not wait until the host has these.
                    reading.stream.type_keys(&bytes)?;
                    return Ok(Vec::new());
                }
                let updates = reading.stream.input(&bytes)?;
                reading.pace.typed(Instant::now());
                Ok(updates)
            }
            Message::Yolo(enabled, reviewed) => match reading.stream.set_yolo(enabled, reviewed) {
                Ok(updates) => {
                    *self.shared.notice() = None;
                    reading.pace.read(Instant::now());
                    Ok(updates)
                }
                Err(error) => self.go_on(error),
            },
            Message::Lines { pane, rows } => {
                if pane == self.pane && reading.history == 0 {
                    let (update, _) = reading.stream.history(rows)?;
                    let page = drawn(update, self.agent())?;
                    self.shared.mailbox().lines = Some(Lines { pane, page });
                    self.shared.wake();
                }
                Ok(Vec::new())
            }
            Message::History(by) => {
                let rows = reading.history.saturating_add_signed(by).min(50_000);
                let (update, actual) = reading.stream.history(rows)?;
                reading.history = actual;
                reading.pace.read(Instant::now());
                Ok(vec![update])
            }
            Message::Query(operation, reply) => {
                let (result, updates) = reading
                    .stream
                    .with_connection(|reader| remote_operation(reader, *operation))?;
                let _ = reply.send(result.map(|update| (update, None)));
                Ok(updates)
            }
        }
    }

    /// The host said no, and the terminal is still there.
    fn go_on(&self, error: anyhow::Error) -> Result<Vec<TerminalUpdate>> {
        if error.is::<NoTerminalAccess>() || error.is::<ClosedPane>() {
            return Err(error);
        }
        self.shared.say(error.to_string());
        Ok(Vec::new())
    }
}

impl Reading {
    /// The live screen. An older host has to be asked for it.
    fn live(&mut self) -> Result<Vec<TerminalUpdate>> {
        if self.stream.is_live() {
            return self.stream.follow(LISTENS);
        }
        let live = self.stream.read()?;
        self.pace.read(Instant::now());
        // An older host shows earlier lines in place of the live screen.
        Ok(if self.history == 0 { live } else { Vec::new() })
    }
}

/// Where a screen stands among the lines of its terminal, when its host says
/// so. An older one only counts the lines `above`.
pub(super) fn place(
    at: Option<TerminalPlace>,
    above: Option<u64>,
    agent: Option<Provider>,
) -> Option<ScreenPlace> {
    let Some(at) = at else {
        let wheel = Wheel::of_agent(agent?, None, above?);
        // The agent fills the screen, so there are no lines to number.
        return (!wheel.is_history()).then(|| ScreenPlace {
            wheel,
            ..ScreenPlace::default()
        });
    };
    let wheel = |agent| Wheel::of_agent(agent, Some(at.wheel), at.scrolled);
    Some(ScreenPlace {
        scrolled: at.scrolled,
        kept: at.kept,
        back: at.back,
        wheel: agent.map_or(at.wheel, wheel),
        mouse: matches!(at.wheel, Wheel::Mouse | Wheel::MouseBytes).then_some(at.wheel),
        cursor: Default::default(),
    })
}

/// Returns where the screen stands among the lines of its terminal, when that
/// is known.
fn apply(
    renderer: &mut Terminal,
    update: TerminalUpdate,
    agent: Option<Provider>,
) -> Result<Option<ScreenPlace>> {
    if let Some((cols, rows)) = update.size {
        if update.reset {
            *renderer = renderer.engine().terminal(cols, rows)?;
        } else {
            renderer.resize(cols, rows)?;
        }
    }
    renderer.write(&update.bytes);
    Ok(place(update.place, update.above, agent))
}

/// Earlier lines, apart from the live screen.
fn drawn(
    update: TerminalUpdate,
    agent: Option<Provider>,
) -> Result<Option<(togle_native_terminal::Frame, ScreenPlace)>> {
    let mut renderer = new_renderer(COLUMNS, ROWS)?;
    let stands = apply(&mut renderer, update, agent)?;
    stands.map(|at| Ok((renderer.frame()?, at))).transpose()
}
