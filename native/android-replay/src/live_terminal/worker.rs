//! The thread that holds the connection of a terminal. The page tells it what
//! someone does, and finds in a mailbox what the host says.
use super::{
    Answer, Connection, Help, KeptScreens, Message, Operation, Stream, chat_update,
    commands::{Bell, Delivery},
    connect_device, new_renderer,
    pace::Pace,
    panes::{Lines, Mailbox, Rendered},
    remote_operation,
    room::Size,
    shells::Tell,
};
use anyhow::{Result, anyhow};
use eframe::egui;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender},
    },
    time::{Duration, Instant},
};
use togle_native_reach::{
    ClosedPane, NoTerminalAccess, TerminalInUse, TerminalPlace, TerminalStream, TerminalUpdate,
};
use togle_native_terminal::{Terminal, canvas::ScreenPlace};
use togle_session::{Provider, TerminalMarks, Wheel};

/// The size of a terminal before the phone drew any.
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
    size: Arc<Mutex<Size>>,
    pub bell: Bell,
    page: egui::Context,
}

/// The size of the terminal that this phone showed last. The next one begins
/// with it, and mostly keeps it.
fn last_size() -> egui::Id {
    egui::Id::new("live-terminal-size")
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub fn new(page: egui::Context) -> Self {
        let size = page.data(|data| data.get_temp(last_size()));
        Self {
            size: Arc::new(Mutex::new(size.unwrap_or((COLUMNS, ROWS)))),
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

    /// The columns and rows that the page has room for.
    pub fn size(&self) -> Size {
        *lock(&self.size)
    }

    pub fn set_size(&self, size: Size) {
        *lock(&self.size) = size;
        self.page
            .data_mut(|data| data.insert_temp(last_size(), size));
        self.bell.ring();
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
    /// The conversation that the host reads right now.
    pub chat: Option<ChatRead>,
}

/// A read of the conversation beside the keys, and who waits for it.
pub(super) struct ChatRead {
    host: String,
    task: String,
    reply: SyncSender<Answer>,
}

/// The conversation that this asks for, when the host can answer it while
/// keys and screens go on. An older host does one thing after another.
fn beside(operation: &Operation, live: bool) -> Option<(&String, &String)> {
    match operation {
        Operation::Chat(host, task) if live => Some((host, task)),
        _ => None,
    }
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
    keys: Writes,
    /// What the page wants to know about the shell. The host answers one
    /// question at a time, and the first one may be with it.
    questions: VecDeque<(Help, Tell)>,
    asked: bool,
    added: Option<String>,
    closed: Option<String>,
    edited: bool,
}

#[derive(Default)]
struct Writes {
    /// One receipt per complete gesture or key group, even if a relay write
    /// combines several of them or splits one between two packets.
    sent: VecDeque<(u64, Option<Arc<()>>)>,
    bytes: u64,
    /// The stream had no room for this chunk. It still owns its receipt and
    /// must go in before another command, including a pane switch.
    pending: Option<Delivery>,
}

impl Writes {
    fn offer(
        &mut self,
        pane: Option<String>,
        bytes: String,
        receipt: Option<Arc<()>>,
        post: impl FnOnce(&str) -> Result<Option<Duration>>,
    ) -> Result<Option<Duration>> {
        let wait = post(&bytes)?;
        if wait.is_some() {
            self.pending = Some((Message::Keys { pane, bytes }, receipt));
        } else {
            self.accepted(bytes.len(), receipt);
        }
        Ok(wait)
    }

    fn accepted(&mut self, length: usize, receipt: Option<Arc<()>>) {
        let bytes = length as u64;
        self.bytes += bytes;
        self.sent.push_back((bytes, receipt));
    }

    fn confirm(&mut self, pending: u64) -> bool {
        let before = self.sent.len();
        while let Some(&(bytes, _)) = self.sent.front() {
            if self.bytes - bytes < pending {
                break;
            }
            self.bytes -= bytes;
            self.sent.pop_front();
        }
        self.sent.len() != before
    }
}

#[derive(Default)]
struct Batch {
    changed: bool,
    marks: TerminalMarks,
    /// The count of the newest screen. Without a new one it says that the one
    /// from before still stands.
    frame_taken: Option<u64>,
    taken: Option<u64>,
}

/// A full screen replaces the ones before it. Receipts can arrive on
/// either side of that screen and only describe the keys the host took.
fn apply_batch(
    updates: Vec<TerminalUpdate>,
    mut draw: impl FnMut(&TerminalUpdate) -> Result<()>,
) -> Result<Batch> {
    let newest = updates.iter().rposition(|update| update.reset);
    let mut batch = Batch::default();
    for (index, update) in updates.into_iter().enumerate() {
        batch.taken = batch.taken.max(update.taken);
        let shows = update.reset || !update.bytes.is_empty();
        if shows && newest.is_none_or(|newest| index >= newest) {
            draw(&update)?;
            batch.frame_taken = update.taken;
            batch.marks = update.marks;
            batch.changed = true;
        } else if update.still && !batch.changed {
            batch.frame_taken = batch.frame_taken.max(update.taken);
        }
    }
    Ok(batch)
}

impl Worker {
    /// Hands on the connection of a page that was put away.
    pub fn run(mut self) -> Option<Box<Connection>> {
        let ended = self.serve();
        let chat = self.chat.take();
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
            // Its page learns why, for example that the host is offline.
            if let Some(chat) = chat {
                let _ = chat.reply.send(Err(error));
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
        let (cols, rows) = self.shared.size();
        let (stream, mut updates) = TerminalStream::open(reader, &self.task, pane, cols, rows)?;
        log::info!("Paired Terminal connected");
        if self.pane.is_some() {
            log::info!("Paired Terminal restored a split");
        }
        let waker = stream.waker();
        self.shared.bell.calls(move || waker.wake());
        let mut reading = Reading {
            stream,
            renderer: new_renderer(cols, rows)?,
            published: false,
            place: None,
            history: 0,
            pace: Pace::new(Instant::now()),
            taken: None,
            keys: Writes::default(),
            questions: VecDeque::new(),
            asked: false,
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
            reading.stream.shows(self.shared.size());
            self.confirm(&mut reading);
            let says = (
                reading.stream.yolo(),
                reading.stream.usage(),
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
            if let Some(update) = reading.stream.take_history() {
                self.publish_lines(&reading, update.ok())?;
            }
            self.ask_shell(&mut reading)?;
            self.tell_chat(&mut reading);
            let command = self.command(&mut reading);
            if self.paused() {
                reading.stream.close();
                return Ok(None);
            }
            let answer = match command {
                Ok((message, receipt)) => self.answer(&mut reading, message, receipt),
                Err(RecvTimeoutError::Timeout) => reading.live(),
                Err(RecvTimeoutError::Disconnected) => {
                    // The host can take the last keys after it has read the
                    // conversation, so their time starts then.
                    let works = self.finish_chat(&mut reading)?;
                    let works = self.settle(&mut reading)? && works;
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
    fn command(&self, reading: &mut Reading) -> Result<Delivery, RecvTimeoutError> {
        if let Some(write) = reading.keys.pending.take() {
            return Ok(write);
        }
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
        if reading.keys.confirm(reading.stream.pending_bytes()) {
            if reading.keys.sent.is_empty() {
                *self.shared.notice() = None;
            }
            // Another swipe can go through before the rest of this burst
            // arrives, even if the acknowledgement had no screen.
            self.shared.wake();
        }
        if let Some(notice) = reading.stream.take_notice() {
            self.shared.say(notice);
        }
    }

    /// The host turned the last keys away, and the terminal is still there.
    fn refused(&self, reading: &mut Reading, error: &anyhow::Error) {
        reading.keys = Writes::default();
        self.shared.mailbox().refused = true;
        self.shared.say(error.to_string());
    }

    /// Keys on their way arrive before their terminal closes. Returns whether
    /// the host has them all.
    fn settle(&mut self, reading: &mut Reading) -> Result<bool> {
        reading.stream.cancel_history();
        let end = Instant::now() + ARRIVES;
        while reading.stream.typing() && Instant::now() < end {
            self.tell_chat(reading);
            // Nobody shows an answer of a shell any more, and one that waits
            // would let every look return at once.
            reading.stream.take_shell();
            match reading.stream.follow(Duration::from_millis(50)) {
                Err(error) if error.is::<TerminalInUse>() => self.refused(reading, &error),
                Err(error) if error.is::<NoTerminalAccess>() => return Err(error),
                Err(_) => break,
                Ok(_) => {}
            }
        }
        reading.keys = Writes::default();
        Ok(!reading.stream.typing())
    }

    /// The agent whose own terminal is selected.
    fn agent(&self) -> Option<Provider> {
        self.agent.filter(|_| self.pane.is_none())
    }

    fn publish(&self, reading: &mut Reading, updates: Vec<TerminalUpdate>) -> Result<()> {
        let batch = apply_batch(updates, |update| {
            reading.place = apply(&mut reading.renderer, update, self.agent())?;
            Ok(())
        })?;
        let frame = if !reading.published || batch.changed {
            let frame = reading.renderer.frame()?;
            if let Some(place) = &mut reading.place {
                place.cursor = reading.renderer.cursor_shape()?;
            }
            reading.published = true;
            Some(frame)
        } else {
            None
        };
        reading.taken = reading.taken.max(batch.taken);
        let result = Rendered {
            pane: self.pane.clone(),
            frame,
            marks: batch.marks,
            place: reading.place,
            frame_taken: batch.frame_taken,
            taken: reading.taken,
            instant: reading.stream.is_live(),
            helps: reading.stream.shell_helps(),
            history: reading.history,
            yolo: reading.stream.yolo(),
            usage: reading.stream.usage(),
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

    fn publish_lines(&self, reading: &Reading, update: Option<TerminalUpdate>) -> Result<()> {
        let page = match update {
            Some(update) => drawn(&reading.renderer, update, self.agent())?,
            None => None,
        };
        self.shared.mailbox().lines = Some(Lines {
            pane: self.pane.clone(),
            page,
        });
        self.shared.wake();
        Ok(())
    }

    /// Hands the page what the host said about the shell, and asks the next
    /// question.
    fn ask_shell(&self, reading: &mut Reading) -> Result<()> {
        if let Some(said) = reading.stream.take_shell() {
            reading.asked = false;
            if let Some((_, tell)) = reading.questions.pop_front() {
                // Nobody may wait for it any more.
                let _ = tell.send(said);
                self.shared.wake();
            }
        }
        if !reading.asked
            && let Some((help, _)) = reading.questions.front()
        {
            reading.stream.ask_shell(*help)?;
            reading.asked = true;
        }
        Ok(())
    }

    /// Hands over the conversation once the host has read it.
    fn tell_chat(&mut self, reading: &mut Reading) {
        if self.chat.is_none() {
            return;
        }
        let said = match reading.stream.take_chat() {
            Some(said) => said,
            None if reading.stream.is_live() => return,
            None => Err(anyhow!("The terminal changed during the request.")),
        };
        if let Some(ChatRead { host, task, reply }) = self.chat.take() {
            let update = chat_update(host, task, said);
            // Nobody may wait for it any more.
            let _ = reply.send(update.map(|update| (update, None)));
            self.shared.wake();
        }
    }

    /// The page was put away while the host reads the conversation. Another
    /// page can still wait for it. Returns whether the connection works.
    fn finish_chat(&mut self, reading: &mut Reading) -> Result<bool> {
        // Nobody takes a page or an answer about the shell any more. One that
        // is there would end every wait at once.
        reading.stream.cancel_history();
        loop {
            reading.stream.take_shell();
            self.tell_chat(reading);
            if self.chat.is_none() {
                return Ok(true);
            }
            if self.paused() {
                return Ok(false);
            }
            match reading.stream.follow(LISTENS) {
                Err(error) if error.is::<TerminalInUse>() => self.refused(reading, &error),
                Err(error) => return Err(error),
                Ok(_) => {}
            }
        }
    }

    /// Reads the selected terminal from its beginning.
    fn select(&self, reading: &mut Reading) -> Result<Vec<TerminalUpdate>> {
        self.shared.mailbox().lines = None;
        let pane = self.pane.as_deref();
        let (cols, rows) = self.shared.size();
        let updates = reading.stream.select(&self.task, pane, cols, rows)?;
        reading.renderer = reading.renderer.engine().terminal(cols, rows)?;
        reading.published = false;
        reading.place = None;
        reading.history = 0;
        reading.pace = Pace::new(Instant::now());
        reading.taken = None;
        reading.keys = Writes::default();
        reading.questions.clear();
        reading.asked = false;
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
                if reading.stream.is_live() {
                    let held = bytes.len();
                    let wait = reading.keys.offer(pane, bytes, receipt, |keys| {
                        reading.stream.try_type_keys(keys)
                    })?;
                    if let Some(wait) = wait {
                        // Keep publishing screens and handle revocations while
                        // the relay makes room. The page can wake this wait.
                        return reading.stream.follow_blocked(wait.min(LISTENS), held);
                    }
                    // A continuous key repeat should not starve incoming
                    // screens, revocations or receipts.
                    return reading.stream.follow(Duration::ZERO);
                }
                let updates = reading.stream.input(&bytes)?;
                reading.keys.accepted(bytes.len(), receipt);
                reading.pace.typed(Instant::now());
                Ok(updates)
            }
            Message::Yolo {
                enabled,
                reviewed,
                seen,
            } => match reading.stream.set_yolo(enabled, reviewed, seen.as_deref()) {
                Ok(updates) => {
                    *self.shared.notice() = None;
                    reading.pace.read(Instant::now());
                    Ok(updates)
                }
                Err(error) => self.go_on(error),
            },
            Message::Lines { pane, load } => {
                if pane == self.pane && reading.history == 0 {
                    if reading.stream.is_live() {
                        (reading.stream).request_history(load.rows, load.drawing)?;
                    } else {
                        let (update, _) = reading.stream.history(load.rows)?;
                        self.publish_lines(reading, Some(update))?;
                    }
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
            Message::Shell { pane, help, tell } => {
                // Without an answer the page says so.
                if pane == self.pane && reading.stream.shell_helps() {
                    reading.questions.push_back((help, tell));
                } else {
                    drop(tell);
                    self.shared.wake();
                }
                Ok(Vec::new())
            }
            Message::Query(operation, reply) => {
                if let Some((host, task)) = beside(&operation, reading.stream.is_live()) {
                    self.chat = Some(ChatRead {
                        host: host.clone(),
                        task: task.clone(),
                        reply,
                    });
                    reading.stream.ask_chat(task)?;
                    return Ok(Vec::new());
                }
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
        drawing: at.drawing,
    })
}

/// Returns where the screen stands among the lines of its terminal, when that
/// is known.
fn apply(
    renderer: &mut Terminal,
    update: &TerminalUpdate,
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
    live: &Terminal,
    update: TerminalUpdate,
    agent: Option<Provider>,
) -> Result<Option<(togle_native_terminal::Frame, ScreenPlace, TerminalMarks)>> {
    let Some(at) = place(update.place, update.above, agent) else {
        return Ok(None);
    };
    // Share the loaded engine, but never let a historical escape sequence
    // modify the parser state of the live terminal.
    let (cols, rows) = update.size.unwrap_or((COLUMNS, ROWS));
    let mut renderer = live.engine().terminal(cols, rows)?;
    renderer.write(&update.bytes);
    Ok(Some((renderer.frame()?, at, update.marks)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backpressure_keeps_the_unaccepted_chunk_and_its_receipt_in_order() {
        let mut writes = Writes::default();
        let earlier = Arc::new(());
        let last = Arc::new(());
        writes.accepted(2, Some(earlier.clone()));
        let delay = Duration::from_millis(32);
        let wait = writes
            .offer(
                Some("shell".into()),
                "tail\r".into(),
                Some(last.clone()),
                |_| Ok(Some(delay)),
            )
            .unwrap();
        assert_eq!(wait, Some(delay));
        // The host can acknowledge the prefix before the suffix has room.
        assert!(writes.confirm(0));
        assert_eq!(Arc::strong_count(&earlier), 1);
        assert_eq!(Arc::strong_count(&last), 2);
        let (Message::Keys { pane, bytes }, receipt) = writes.pending.take().unwrap() else {
            panic!("Expected the original keys");
        };
        assert_eq!(pane.as_deref(), Some("shell"));
        let mut accepted = Vec::new();
        let wait = writes
            .offer(pane, bytes, receipt, |keys| {
                accepted.push(keys.to_owned());
                Ok(None)
            })
            .unwrap();
        assert!(wait.is_none() && writes.pending.is_none());
        assert_eq!(accepted, ["tail\r"]);
        assert!(!writes.confirm(1));
        assert_eq!(Arc::strong_count(&last), 2);
        assert!(writes.confirm(0));
        assert_eq!(Arc::strong_count(&last), 1);
    }

    #[test]
    fn a_partial_acknowledgement_frees_a_swipe_before_the_whole_burst_arrives() {
        let mut writes = Writes::default();
        let gestures = [Arc::new(()), Arc::new(()), Arc::new(())];
        for (gesture, length) in gestures.iter().zip([12, 18, 8]) {
            writes.accepted(length, Some(gesture.clone()));
        }
        assert!(!writes.confirm(38));
        assert!(writes.confirm(26));
        assert_eq!(Arc::strong_count(&gestures[0]), 1);
        assert_eq!(Arc::strong_count(&gestures[1]), 2);
        // The second gesture is still missing one byte. A fourth one fits.
        assert!(!writes.confirm(9));
        writes.accepted(15, None);
        assert!(writes.confirm(23));
        assert_eq!(Arc::strong_count(&gestures[1]), 1);
        assert_eq!(Arc::strong_count(&gestures[2]), 2);
        assert!(!writes.confirm(23));
        assert!(writes.confirm(0));
        assert_eq!(Arc::strong_count(&gestures[2]), 1);
        assert!(writes.sent.is_empty());
    }

    #[test]
    fn only_a_read_of_the_conversation_goes_beside_the_keys() {
        use togle_native_reach::DeviceAction;
        let names = || ("pc".to_owned(), "7".to_owned());
        let (host, task) = names();
        let read = Operation::Chat(host, task);
        let (host, task) = names();
        assert_eq!(beside(&read, true), Some((&host, &task)));
        assert_eq!(beside(&read, false), None, "an older host");
        let action = DeviceAction::reply("Go on".into()).unwrap();
        let act = Operation::Act(host, task, None, action);
        assert_eq!(beside(&act, true), None, "its order counts");
    }

    #[test]
    fn an_ambiguous_write_is_never_queued_for_retry() {
        let mut writes = Writes::default();
        let result = writes.offer(None, "run\r".into(), None, |_| {
            Err(anyhow!("Connection lost after posting"))
        });
        assert!(result.is_err());
        assert!(writes.pending.is_none());
    }

    fn update(text: &str, taken: Option<u64>) -> TerminalUpdate {
        TerminalUpdate {
            bytes: text.as_bytes().to_vec(),
            marks: TerminalMarks::default(),
            size: None,
            reset: !text.is_empty(),
            place: None,
            above: None,
            taken,
            still: false,
        }
    }

    #[test]
    fn a_screen_never_inherits_an_enter_receipt_from_another_update() {
        for taken in [None, Some(0)] {
            for receipt_first in [false, true] {
                let mut updates = vec![update("before Enter", taken), update("", Some(1))];
                if receipt_first {
                    updates.reverse();
                }
                let mut drawn = 0;
                let batch = apply_batch(updates, |update| {
                    assert_eq!(update.bytes.as_slice(), b"before Enter");
                    drawn += 1;
                    Ok(())
                })
                .unwrap();
                assert_eq!(drawn, 1);
                assert!(batch.changed);
                assert_eq!(batch.frame_taken, taken);
                assert_eq!(batch.taken, Some(1));
            }
        }
        let only = apply_batch(vec![update("", Some(2))], |_| panic!()).unwrap();
        assert!(!only.changed);
        assert_eq!((only.frame_taken, only.taken), (None, Some(2)));
    }

    #[test]
    fn a_receipt_counts_for_the_screen_from_before_when_it_still_stands() {
        let still = |taken| TerminalUpdate {
            still: true,
            ..update("", Some(taken))
        };
        let only = apply_batch(vec![still(2), update("", Some(3))], |_| panic!()).unwrap();
        assert!(!only.changed);
        assert_eq!((only.frame_taken, only.taken), (Some(2), Some(3)));
        // A new screen in the same batch keeps its own count.
        for updates in [
            vec![still(2), update("$ ", Some(1))],
            vec![update("$ ", Some(1)), still(2)],
        ] {
            let batch = apply_batch(updates, |_| Ok(())).unwrap();
            assert_eq!((batch.frame_taken, batch.taken), (Some(1), Some(2)));
        }
    }

    #[test]
    fn a_failed_redraw_cannot_publish_a_receipt_for_the_previous_screen() {
        let updates = vec![
            update("replaced", Some(1)),
            update("", Some(3)),
            update("broken", Some(2)),
        ];
        let mut drawn = 0;
        let result = apply_batch(updates, |update| {
            assert_eq!(update.bytes.as_slice(), b"broken");
            drawn += 1;
            Err(anyhow!("Failed to draw the screen"))
        });
        assert_eq!(drawn, 1);
        assert!(result.is_err());
    }
}
