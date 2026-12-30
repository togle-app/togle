use crate::{
    DeviceChat, DeviceReader, LiveRequest, LiveTerminal,
    live::OLD_HOST,
    reader::{chat_report, chat_request, now, random_id, reported_status},
    rows::{CHANGES, Screens},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use flate2::read::DeflateDecoder;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::Read,
    time::{Duration, Instant},
};
use togle_session::{
    SeenRequest, TerminalMarks,
    shell::{Help, Helped, UNCLEAR},
};

const MAX_OUTPUT: usize = 384 * 1024;
/// Keys leave the relay this room for other messages.
const SPARE: usize = 3;
/// As on desktop, the first four packets can leave together. After that
/// collect the next few keys into one packet instead of exhausting the
/// relay's one-second allowance on individual key repeats.
const KEY_SLOT: Duration = Duration::from_millis(36);
const BURST: Duration = KEY_SLOT.saturating_mul(3);
/// Where keys and screens still take turns, a program gets this long to show
/// a key.
const ECHO: Duration = Duration::from_millis(80);
const REOPEN: &str = "Reopen the terminal";
/// The host gets this long to answer beside the keys and screens.
const ANSWERS: Duration = Duration::from_secs(10);
/// The same for a whole conversation, as without a terminal.
const READS: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub struct ClosedPane;

impl std::fmt::Display for ClosedPane {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This terminal closed")
    }
}

impl std::error::Error for ClosedPane {}

/// Someone types in this terminal on its host. The view of it goes on.
#[derive(Debug)]
pub struct TerminalInUse;

impl std::fmt::Display for TerminalInUse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This terminal is in use on its computer. Your keys were not sent.")
    }
}

impl std::error::Error for TerminalInUse {}

/// This device may not see the terminal, or not any more. It must not go on
/// showing what it read there.
#[derive(Debug)]
pub struct NoTerminalAccess(String);

impl std::fmt::Display for NoTerminalAccess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for NoTerminalAccess {}

/// Why the host turned a request away. Earlier hosts say it only in words.
fn refusal(code: Option<&str>, words: &str) -> anyhow::Error {
    let words: String = words.chars().take(240).collect();
    match (code, words.as_str()) {
        (Some("pane-closed"), _) => ClosedPane.into(),
        (Some("in-use"), _) | (None, "The terminal is in use on the host") => TerminalInUse.into(),
        (Some("no-access"), _)
        | (
            None,
            "Terminal access is unavailable."
            | "This session has no open terminal"
            | "This terminal is outside the shared folder",
        ) => NoTerminalAccess(words).into(),
        _ => anyhow::Error::msg(words),
    }
}

/// Where a screen stands among the lines of its terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalPlace {
    /// How many lines ever scrolled out above the live screen. The next one
    /// gets this number.
    pub scrolled: u64,
    /// How many of them the host can still show.
    pub kept: u64,
    /// How many rows this screen is back from the live one.
    pub back: u32,
    /// Who takes the wheel over the live screen.
    pub wheel: togle_session::Wheel,
    /// Where the rows above it come from, see `ScreenView` of the session. The
    /// host wants to hear it again with each request for them.
    pub drawing: Option<u64>,
}

#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "agentStatus")]
    agent_status: Option<String>,
    usage: Option<togle_session::Usage>,
    #[serde(rename = "paneOffer")]
    panes: Option<togle_session::PaneOffer>,
    #[serde(rename = "addedPane")]
    added: Option<String>,
    #[serde(rename = "paneError")]
    pane_error: Option<String>,
    #[serde(rename = "inputNotice")]
    input_notice: Option<String>,
    lease: String,
    data: String,
    next: u64,
    end: u64,
    #[serde(default)]
    reset: bool,
    #[serde(default)]
    compressed: bool,
    size: Option<Size>,
    #[serde(default)]
    links: Value,
    #[serde(default)]
    wrapped: Value,
    #[serde(rename = "historyRows", default)]
    history_rows: u32,
    scrolled: Option<u64>,
    kept: Option<u64>,
    wheel: Option<togle_session::Wheel>,
    drawing: Option<u64>,
    #[serde(rename = "nativeYolo")]
    yolo: Option<TerminalYolo>,
    /// The host sends each new screen by itself.
    #[serde(default)]
    live: bool,
    /// It is a shell, and the host answers questions about it.
    #[serde(rename = "shellHelp", default)]
    shell_help: bool,
    /// It counts how often it turned keys away.
    #[serde(default)]
    attempts: bool,
    /// It keeps one size for each device.
    #[serde(default)]
    sizes: bool,
    sequence: Option<u64>,
    taken: Option<u64>,
    /// This is only what changed, and nobody put the screen together.
    #[serde(default)]
    rows: Value,
    /// The first screen of a host that later sends only what changed.
    #[serde(skip)]
    screens: Option<Screens>,
}

impl Frame {
    /// None from a host that does not number its lines. Its count alone goes
    /// back whenever it forgets the oldest ones.
    fn place(&self) -> Option<TerminalPlace> {
        let scrolled = self.scrolled?;
        Some(TerminalPlace {
            scrolled,
            kept: self.kept?.min(scrolled),
            back: self.history_rows,
            wheel: self.wheel?,
            drawing: self.drawing,
        })
    }

    fn above(&self) -> Option<u64> {
        self.scrolled.filter(|_| self.place().is_none())
    }

    fn history_update(self) -> Result<TerminalUpdate> {
        let (size, bytes) = reset_frame(&self)?;
        Ok(TerminalUpdate {
            bytes,
            size,
            reset: true,
            place: self.place(),
            above: self.above(),
            taken: None,
            still: false,
            marks: self.into_marks(),
        })
    }

    /// Link coordinates refer to the complete host viewport. Optional
    /// metadata from an older or newer peer cannot invalidate its output.
    fn into_marks(self) -> TerminalMarks {
        let Some(size) = self.size.filter(|_| self.reset) else {
            return TerminalMarks::default();
        };
        let mut marks = TerminalMarks::default();
        if let Value::Array(links) = self.links {
            marks.links = links
                .into_iter()
                .take(200)
                .filter_map(|link| serde_json::from_value::<togle_session::TerminalLink>(link).ok())
                .filter(|link| {
                    link.row < size.rows
                        && link.from < link.to
                        && link.to <= size.cols
                        && link.url.len() <= 2048
                })
                .collect();
        }
        if let Value::Array(wrapped) = self.wrapped {
            marks.wrapped = wrapped
                .iter()
                .take(500)
                .filter_map(|row| u16::try_from(row.as_u64()?).ok())
                .filter(|&row| row < size.rows)
                .collect();
        }
        marks
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct TerminalYolo {
    state: YoloState,
    pub controlled: bool,
}

impl TerminalYolo {
    pub fn enabled(self) -> bool {
        self.state.enabled
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
struct YoloState {
    enabled: bool,
    version: u64,
}

#[derive(Deserialize)]
struct Size {
    cols: u16,
    rows: u16,
}

pub struct TerminalUpdate {
    pub bytes: Vec<u8>,
    /// Explicit hyperlinks and soft wraps in the original terminal grid.
    pub marks: TerminalMarks,
    pub size: Option<(u16, u16)>,
    pub reset: bool,
    /// Comes with each whole screen of a host that numbers its lines.
    pub place: Option<TerminalPlace>,
    /// How many lines are above the live screen of an older host, which does
    /// not number them.
    pub above: Option<u64>,
    /// How many of the bytes that were typed here the program had time to
    /// show, or never got. Only a host that sends its screens knows it.
    pub taken: Option<u64>,
    /// The host looked again for this count, and the last screen that came is
    /// still the one that it has.
    pub still: bool,
}

pub struct TerminalStream {
    agent_status: Option<togle_session::AgentStatus>,
    usage: Option<togle_session::Usage>,
    input_notice: Option<String>,
    panes: Option<togle_session::PaneOffer>,
    reader: DeviceReader,
    lease: String,
    next: u64,
    /// Pane and permission reports can arrive before their screen.
    details: u64,
    sequence: u64,
    yolo: Option<TerminalYolo>,
    visible: bool,
    shell_help: bool,
    live: Option<Live>,
}

/// What belongs to a terminal whose host sends the screens by itself.
struct Live {
    terminal: LiveTerminal,
    keys_until: Instant,
    history: History,
    question: Question,
    conversation: Conversation,
    /// The newest full screen and newest receipt-only report, in arrival order.
    kept: Vec<Frame>,
    /// Updates that were there before the host turned keys away.
    ready: Vec<TerminalUpdate>,
    /// It turned keys away, and nobody said so yet.
    refused: bool,
}

/// A speculative page belongs to this lease alone. It never replaces a live
/// screen or acknowledges input, even if it arrives during another request.
#[derive(Default)]
enum History {
    #[default]
    Idle,
    /// The rows back, and where they are from.
    Queued(u32, Option<u64>),
    Waiting {
        id: String,
        rows: u32,
        deadline: Instant,
    },
    Ready(Option<Box<Frame>>),
}

/// One question about the shell of this lease, beside its keys and screens.
/// Its answer never counts as a screen or as a receipt.
#[derive(Default)]
enum Question {
    #[default]
    Idle,
    Queued(Help),
    Waiting {
        id: String,
        help: Help,
        deadline: Instant,
    },
    Ready(Result<Helped, String>),
}

/// A read of a conversation beside the keys and screens. It has an id of its
/// own, so the answer to an earlier read goes nowhere.
#[derive(Default)]
enum Conversation {
    #[default]
    Idle,
    Queued(String),
    Waiting {
        id: String,
        task: String,
        deadline: Instant,
    },
    Ready(Box<Result<DeviceChat>>),
}

impl Conversation {
    /// The same read beside another terminal. Its answer can have come while
    /// that one opened, and then nobody took it.
    fn again(self) -> Self {
        match self {
            Self::Waiting { task, .. } => Self::Queued(task),
            other => other,
        }
    }
}

/// A refusal that ends the view of the terminal, whatever was asked.
fn ends_view(error: &anyhow::Error) -> bool {
    error.is::<NoTerminalAccess>() || error.is::<ClosedPane>()
}

/// While Chat borrows the connection, apply the same lease, input sequence
/// and bounded screen rules as during a terminal history request. A denial
/// belongs to the terminal even if the foreground operation handles errors.
pub(crate) struct Listening {
    live: Live,
    fault: Option<anyhow::Error>,
}

impl Listening {
    pub(crate) fn overhear(&mut self, note: &Value) -> Result<()> {
        if self.fault.is_none()
            && let Err(error) = self.live.overhear(note)
        {
            self.fault = Some(error);
        }
        ensure!(
            self.fault.is_none(),
            "The terminal connection changed during the request."
        );
        Ok(())
    }
}

impl Live {
    /// `size` is the one that this device opened it with.
    fn new(open: &mut Frame, size: (u16, u16)) -> Self {
        let now = Instant::now();
        let terminal = LiveTerminal::new(open.lease.clone(), open.next, open.attempts, now);
        Self {
            terminal: terminal
                .with_screens(open.screens.take())
                .with_size(open.sizes, size),
            keys_until: now,
            history: History::Idle,
            question: Question::Idle,
            conversation: Conversation::Idle,
            kept: Vec::new(),
            ready: Vec::new(),
            refused: false,
        }
    }

    fn wait(&self, now: Instant) -> Duration {
        if self.terminal.unsent() {
            self.keys_until
                .saturating_duration_since(now)
                .saturating_sub(BURST)
        } else if matches!(self.history, History::Queued(..))
            || matches!(self.question, Question::Queued(_))
            || matches!(self.conversation, Conversation::Queued(_))
        {
            Duration::ZERO
        } else {
            self.terminal.wait(now)
        }
    }

    fn next(&mut self, now: Instant, visible: bool) -> Result<Option<LiveRequest>> {
        if !self.wait(now).is_zero() {
            return Ok(None);
        }
        let keys = self.terminal.unsent();
        if let Some(next) = self.terminal.due(now)? {
            if keys {
                self.keys_until = self.keys_until.max(now) + KEY_SLOT;
            }
            return Ok(Some(next));
        }
        let deadline = now + ANSWERS;
        if let Question::Queued(help) = self.question {
            let id = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
            self.question = Question::Waiting {
                id: id.clone(),
                help,
                deadline,
            };
            let request = json!({"op": "shell", "lease": self.terminal.lease(), "ask": help});
            return Ok(Some(LiveRequest { id, request }));
        }
        let History::Queued(rows, drawing) = self.history else {
            return Ok(None);
        };
        let id = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
        self.history = History::Waiting {
            id: id.clone(),
            rows,
            deadline,
        };
        let mut request = json!({"op": "history", "lease": self.terminal.lease(),
            "rows": rows, "keepYolo": visible});
        if let Some(drawing) = drawing {
            request["drawing"] = json!(drawing);
        }
        Ok(Some(LiveRequest { id, request }))
    }

    /// The note that asks for the conversation. All keys go before it.
    fn read_chat(&mut self, now: Instant) -> Option<Value> {
        let Conversation::Queued(task) = &mut self.conversation else {
            return None;
        };
        if self.terminal.unsent() {
            return None;
        }
        let task = std::mem::take(task);
        match chat_request(&task, None) {
            Ok((id, request)) => {
                let deadline = now + READS;
                self.conversation = Conversation::Waiting { id, task, deadline };
                Some(request)
            }
            Err(error) => {
                self.conversation = Conversation::Ready(Box::new(Err(error)));
                None
            }
        }
    }

    /// Until when the host can answer what it was asked.
    fn deadline(&self) -> Option<Instant> {
        let page = match self.history {
            History::Waiting { deadline, .. } => Some(deadline),
            _ => None,
        };
        let shell = match self.question {
            Question::Waiting { deadline, .. } => Some(deadline),
            _ => None,
        };
        let chat = match self.conversation {
            Conversation::Waiting { deadline, .. } => Some(deadline),
            _ => None,
        };
        page.into_iter().chain(shell).chain(chat).min()
    }

    /// Someone can take an answer, or learn that none came in time.
    fn answered(&mut self, now: Instant) -> bool {
        if matches!(self.history, History::Waiting { deadline, .. } if deadline <= now) {
            self.history = History::Ready(None);
        }
        if matches!(self.question, Question::Waiting { deadline, .. } if deadline <= now) {
            self.question = Question::Ready(Err(UNCLEAR.to_owned()));
        }
        if matches!(self.conversation, Conversation::Waiting { deadline, .. } if deadline <= now) {
            let late = anyhow!("The host did not reply");
            self.conversation = Conversation::Ready(Box::new(Err(late)));
        }
        matches!(self.history, History::Ready(_))
            || matches!(self.question, Question::Ready(_))
            || matches!(self.conversation, Conversation::Ready(_))
    }

    /// Nobody waits for what was asked any more.
    fn forget(&mut self) {
        self.history = History::Idle;
        self.question = Question::Idle;
    }

    /// What this note says about the terminal, if it is about this one.
    fn hear(&mut self, note: &Value) -> Result<Option<Frame>> {
        let words = note["error"].as_str();
        let refusal = words.map(|words| refusal(note["code"].as_str(), words));
        let ours = match note["kind"].as_str() {
            Some("terminal-output") => {
                let lease = note["frame"]["lease"].as_str().or(note["lease"].as_str());
                lease == Some(self.terminal.lease())
            }
            Some("phone-report") => {
                if let Conversation::Waiting { id, task, .. } = &self.conversation
                    && note["n"] == id.as_str()
                {
                    let said = chat_report(task, note);
                    self.conversation = Conversation::Ready(Box::new(said));
                }
                return Ok(None);
            }
            Some("terminal-response") => {
                let id = note["id"].as_str().unwrap_or_default();
                if let Question::Waiting {
                    id: asked, help, ..
                } = &self.question
                    && asked == id
                {
                    let help = *help;
                    self.question = Question::Ready(match refusal {
                        Some(error) if ends_view(&error) => {
                            self.forget();
                            return Err(error);
                        }
                        Some(error) => Err(error.to_string()),
                        None => serde_json::from_value::<Helped>(note["shell"].clone())
                            .ok()
                            .and_then(|said| said.to(help))
                            .ok_or_else(|| UNCLEAR.to_owned()),
                    });
                    return Ok(None);
                }
                if let History::Waiting {
                    id: asked, rows, ..
                } = &self.history
                    && asked == id
                {
                    // Only losing access or the pane ends the live view.
                    // A missing page can be requested again after a pause.
                    if let Some(error) = refusal {
                        if ends_view(&error) {
                            self.forget();
                            return Err(error);
                        }
                        self.history = History::Ready(None);
                    } else {
                        let page = serde_json::from_value::<Frame>(note["frame"].clone())
                            .ok()
                            .filter(|frame| {
                                frame.lease == self.terminal.lease()
                                    && frame.reset
                                    && frame.next <= frame.end
                                    && frame.history_rows <= *rows
                            });
                        self.history = History::Ready(page.map(Box::new));
                    }
                    return Ok(None);
                }
                match &refusal {
                    Some(error) if error.is::<TerminalInUse>() => self.terminal.turned_away(id),
                    _ => self.terminal.answers(id),
                }
            }
            _ => false,
        };
        if !ours {
            return Ok(None);
        }
        if let Some(error) = refusal {
            let in_use = error.is::<TerminalInUse>();
            let goes_on = in_use && self.terminal.goes_on();
            if !goes_on {
                self.forget();
            }
            ensure!(goes_on || !in_use, OLD_HOST);
            return Err(error);
        }
        let Some(frame) = self.terminal.rebuilt(&note["frame"], Instant::now()) else {
            return Ok(None);
        };
        let frame: Frame =
            serde_json::from_value(frame.into_owned()).context("Invalid terminal output")?;
        Ok(Some(frame).filter(|frame| frame.lease == self.terminal.lease()))
    }

    /// A run of receipts must never evict the only full screen. Keep their
    /// byte count separate from the one that actually belongs to the pixels.
    fn overhear(&mut self, note: &Value) -> Result<()> {
        let mut frame = match self.hear(note) {
            Ok(Some(frame)) => frame,
            Ok(None) => return Ok(()),
            Err(error) if error.is::<TerminalInUse>() => {
                self.refused = true;
                return Ok(());
            }
            Err(error) => {
                self.kept.clear();
                self.ready.clear();
                return Err(error);
            }
        };
        if let Some(at) = self.kept.iter().position(|old| old.reset == frame.reset) {
            if self.kept[at].next > frame.next {
                return Ok(());
            }
            let old = self.kept.remove(at);
            frame.sequence = frame.sequence.max(old.sequence);
            if !frame.reset {
                frame.taken = frame.taken.max(old.taken);
            }
            frame.input_notice = frame.input_notice.or(old.input_notice);
            frame.agent_status = frame.agent_status.or(old.agent_status);
            frame.usage = frame.usage.or(old.usage);
        }
        self.kept.push(frame);
        Ok(())
    }
}

impl TerminalStream {
    pub fn open(
        mut reader: DeviceReader,
        task: &str,
        pane: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<(Self, Vec<TerminalUpdate>)> {
        let open = open_frame(&mut reader, task, pane, cols, rows)?;
        let mut stream = Self {
            agent_status: None,
            usage: None,
            panes: None,
            reader,
            lease: String::new(),
            next: 0,
            details: 0,
            sequence: 0,
            yolo: None,
            visible: false,
            shell_help: false,
            input_notice: None,
            live: None,
        };
        let updates = stream.install(open, (cols, rows))?;
        Ok((stream, updates))
    }

    pub fn select(
        &mut self,
        task: &str,
        pane: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<Vec<TerminalUpdate>> {
        self.close();
        let open = open_frame(&mut self.reader, task, pane, cols, rows)?;
        self.install(open, (cols, rows))
    }

    fn install(&mut self, mut open: Frame, size: (u16, u16)) -> Result<Vec<TerminalUpdate>> {
        self.agent_status = open.agent_status.as_deref().and_then(reported_status);
        self.usage = open.usage.clone();
        self.panes = open.panes.clone().filter(togle_session::PaneOffer::valid);
        self.lease = open.lease.clone();
        self.next = 0;
        self.details = open.next;
        self.input_notice = None;
        self.sequence = 0;
        self.yolo = open.yolo;
        self.shell_help = open.shell_help;
        let before = self.live.take().map(|live| live.conversation.again());
        self.live = open.live.then(|| Live {
            conversation: before.unwrap_or_default(),
            ..Live::new(&mut open, size)
        });
        let mut updates = Vec::new();
        self.apply(open, &mut updates)?;
        if self.live.is_none() {
            let watch = json!({"op": "watch", "lease": self.lease, "from": self.next});
            updates.extend(self.request(watch)?);
        }
        Ok(updates)
    }

    pub fn read(&mut self) -> Result<Vec<TerminalUpdate>> {
        if self.live.is_some() {
            return self.follow(Duration::ZERO);
        }
        self.request(json!({"op": "keep", "lease": self.lease, "from": self.next}))
    }

    /// Whether the host sends each new screen by itself. Then `follow` takes
    /// what came, and keys go out with `type_keys`. Nobody has to `read`.
    pub fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// Ends a `follow` that waits, from any thread.
    pub fn waker(&self) -> crate::Waker {
        self.reader.waker()
    }

    /// Whether the host may not have all keys yet.
    pub fn typing(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.terminal.typing())
    }

    /// Bytes still queued or awaiting the host's acknowledgement. Unlike
    /// `taken`, this does not wait for the program to repaint its editor.
    pub fn pending_bytes(&self) -> u64 {
        self.live
            .as_ref()
            .map_or(0, |live| live.terminal.pending_bytes())
    }

    /// Queues the keys without waiting for the host. `follow` fails
    /// with `TerminalInUse` if the host turned them away.
    pub fn type_keys(&mut self, words: &str) -> Result<()> {
        ensure!(
            self.try_type_keys(words)?.is_none(),
            "Wait for the terminal to take the previous keys"
        );
        Ok(())
    }

    /// None means the entire chunk was accepted. Only Some(wait) means no
    /// bytes were accepted and the caller should follow the stream for up to
    /// that long before retrying. Errors can follow a write and are final.
    pub fn try_type_keys(&mut self, words: &str) -> Result<Option<Duration>> {
        let live = self.live.as_mut().context(REOPEN)?;
        ensure!(!words.contains('\0'), "Invalid terminal input");
        if !live.terminal.type_keys(words) {
            ensure!(live.terminal.unsent(), "Terminal input is too long");
            return Ok(Some(
                live.wait(Instant::now())
                    .max(self.reader.room_in(SPARE + 1)),
            ));
        }
        self.say()?;
        Ok(None)
    }

    /// Says what is due, as long as the relay takes it.
    fn say(&mut self) -> Result<()> {
        let Some(live) = &mut self.live else {
            return Ok(());
        };
        let keeps = self.visible && self.yolo.is_some_and(|yolo| yolo.controlled);
        live.terminal.keep_yolo(keeps);
        while self.reader.room_in(SPARE + 1).is_zero() {
            let at = Instant::now();
            let note = if let Some(next) = live.next(at, self.visible)? {
                json!({"kind": "terminal-request",
                    "id": next.id, "at": now()?, "request": next.request})
            } else if let Some(read) = live.read_chat(at) {
                read
            } else {
                break;
            };
            self.reader.post(&note)?;
        }
        Ok(())
    }

    /// Waits for new screens, but not longer than `limit`. Comes back early
    /// when someone calls with the `waker`.
    pub fn follow(&mut self, limit: Duration) -> Result<Vec<TerminalUpdate>> {
        self.follow_blocked(limit, 0)
    }

    /// As `follow`, with one locally held chunk awaiting room on this lease.
    /// Only a refusal drops it. Keep its bytes in the viewer's receipt count
    /// without ever entering them into the outgoing queue.
    pub fn follow_blocked(&mut self, limit: Duration, held: usize) -> Result<Vec<TerminalUpdate>> {
        let live = self.live.as_mut().context(REOPEN)?;
        let mut updates = std::mem::take(&mut live.ready);
        let heard = self.wait_for(limit, &mut updates);
        if let (Err(error), Some(live)) = (heard, &mut self.live) {
            // Only a temporary input refusal leaves the same view open.
            if error.is::<TerminalInUse>() {
                live.terminal.discarded(held as u64);
                live.ready = updates;
            }
            return Err(error);
        }
        Ok(updates)
    }

    fn wait_for(&mut self, limit: Duration, updates: &mut Vec<TerminalUpdate>) -> Result<()> {
        let status = self.agent_status;
        let pending = self.pending_bytes();
        let end = Instant::now() + limit;
        self.say()?;
        self.catch_up(updates)?;
        if let Some(live) = &mut self.live
            && std::mem::take(&mut live.refused)
        {
            return Err(TerminalInUse.into());
        }
        while updates.is_empty() && self.agent_status == status && self.pending_bytes() == pending {
            let now = Instant::now();
            let live = self.live.as_mut().context(REOPEN)?;
            if live.terminal.goes_on() && live.terminal.check(now).is_err() {
                // A phone that was in the background did not read yet what the
                // host answered in time.
                self.take_all(updates)?;
                let live = self.live.as_ref().context(REOPEN)?;
                live.terminal.check(now)?;
                continue;
            }
            live.terminal.check(now)?;
            if live.deadline().is_some_and(|deadline| deadline <= now) {
                // A page or another answer can wait there unread as well.
                self.take_all(updates)?;
            }
            let live = self.live.as_mut().context(REOPEN)?;
            let due = live.wait(now).max(self.reader.room_in(SPARE + 1));
            if live.answered(now) {
                break;
            }
            let until = live.deadline().map_or(end, |deadline| end.min(deadline));
            let left = until.saturating_duration_since(now);
            // With a zero limit the drain below is sufficient. Avoid a
            // second nonblocking socket poll on every key repeat.
            if left.is_zero() {
                break;
            }
            match self.reader.listen(left.min(due))? {
                Some(note) => self.hear(&note, updates)?,
                None if due < left && now + due <= Instant::now() => self.say()?,
                None if until < end && Instant::now() >= until => continue,
                None => break,
            }
        }
        // All that is here already belongs to the same picture.
        self.take_all(updates)?;
        self.say()
    }

    /// Hears what is here already.
    fn take_all(&mut self, updates: &mut Vec<TerminalUpdate>) -> Result<()> {
        while let Some(note) = self.reader.listen(Duration::ZERO)? {
            self.hear(&note, updates)?;
        }
        Ok(())
    }

    fn hear(&mut self, note: &Value, updates: &mut Vec<TerminalUpdate>) -> Result<()> {
        let live = self.live.as_mut().context(REOPEN)?;
        match live.hear(note)? {
            Some(frame) => self.accept_live(frame, updates),
            None => Ok(()),
        }
    }

    /// Goes on with what came while another answer was awaited.
    fn catch_up(&mut self, updates: &mut Vec<TerminalUpdate>) -> Result<()> {
        let kept = self
            .live
            .as_mut()
            .map(|live| std::mem::take(&mut live.kept));
        for frame in kept.unwrap_or_default() {
            self.accept_live(frame, updates)?;
        }
        Ok(())
    }

    fn accept_live(&mut self, mut frame: Frame, updates: &mut Vec<TerminalUpdate>) -> Result<()> {
        // Refusals were handled in Live::hear before considering revisions.
        // A late success cannot confirm newer keys or replace current controls.
        if frame.next < self.next {
            return Ok(());
        }
        let live = self.live.as_mut().context(REOPEN)?;
        frame.taken = frame.taken.map(|taken| live.terminal.read(taken));
        live.terminal.came(
            frame.reset.then_some(frame.next),
            frame.sequence,
            Instant::now(),
        );
        self.beside(&frame);
        if frame.reset {
            return self.apply(frame, updates);
        }
        if frame.taken.is_some() {
            updates.push(TerminalUpdate {
                bytes: Vec::new(),
                marks: TerminalMarks::default(),
                size: None,
                reset: false,
                place: None,
                above: None,
                taken: frame.taken,
                // The number is a later one when a screen got lost.
                still: frame.next == self.next,
            });
        }
        Ok(())
    }

    /// What a frame says beside its screen.
    fn beside(&mut self, frame: &Frame) {
        if frame.next < self.details.max(self.next) {
            return;
        }
        self.details = frame.next;
        if let Some(status) = frame.agent_status.as_deref().and_then(reported_status) {
            self.agent_status = Some(status);
        }
        if let Some(usage) = &frame.usage {
            self.usage = Some(usage.clone());
        }
        self.yolo = frame.yolo;
        let notice = frame.input_notice.as_ref();
        let notice = notice.map(|text| text.chars().take(180).collect());
        if notice.is_some() || self.live.is_none() {
            self.input_notice = notice;
        }
        let offer = frame.panes.clone();
        self.panes = offer.filter(togle_session::PaneOffer::valid);
    }

    /// The view has this size now. `follow` tells the host, if it keeps one
    /// for each device.
    pub fn shows(&mut self, size: (u16, u16)) {
        if let Some(live) = &mut self.live {
            live.terminal.shows(size);
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub fn yolo(&self) -> Option<TerminalYolo> {
        self.yolo
    }

    pub fn panes(&self) -> Option<&togle_session::PaneOffer> {
        self.panes.as_ref()
    }

    /// The agent of this session, even when viewing one of its extra shells.
    /// Older hosts only send it in their session list.
    pub fn agent_status(&self) -> Option<togle_session::AgentStatus> {
        self.agent_status
    }

    pub fn usage(&self) -> Option<togle_session::Usage> {
        self.usage.clone()
    }

    /// The lease determines the agent. Closing the selected extra pane
    /// returns ClosedPane, just like typing exit in that shell.
    pub fn change_pane(
        &mut self,
        token: &str,
        close: Option<&str>,
    ) -> Result<(Vec<TerminalUpdate>, Option<String>)> {
        ensure!(
            self.visible
                && self
                    .panes
                    .as_ref()
                    .is_some_and(|offer| offer.allows(token, close)),
            "Check the open terminals before trying again."
        );
        let mut request = json!({"op":"change-pane", "lease":self.lease, "from":self.next,
            "token":token, "keepYolo":self.visible});
        if let Some(id) = close {
            request["close"] = json!(id);
        }
        self.panes = None;
        let (frame, output) = self.exchange(request)?;
        if let Some(error) = &frame.pane_error {
            bail!("{}", error.chars().take(180).collect::<String>());
        }
        let added = frame.added.clone();
        let updates = self.accept(frame, output)?;
        if close.is_none() {
            ensure!(
                self.panes()
                    .is_some_and(|offer| offer.panes.iter().any(|p| Some(&p.id) == added.as_ref())),
                "Check the open terminals before adding another."
            );
        }
        Ok((updates, added))
    }

    /// `seen` names the waiting requests that the person saw. The computer
    /// approves only these at once. An older one doesn't know the field.
    pub fn set_yolo(
        &mut self,
        enabled: bool,
        reviewed: TerminalYolo,
        seen: Option<&[SeenRequest]>,
    ) -> Result<Vec<TerminalUpdate>> {
        ensure!(
            self.visible && self.yolo == Some(reviewed),
            "Review the current YOLO setting first"
        );
        ensure!(
            reviewed.controlled || !reviewed.enabled(),
            "YOLO is controlled by a different window"
        );
        let mut request = json!({"op":"yolo", "lease":self.lease, "from":self.next,
            "enabled":enabled, "version":reviewed.state.version});
        if let Some(seen) = seen {
            request["seen"] = json!(seen);
        }
        self.request(request)
    }

    /// Let Chat use the same connection without dropping a screen, status
    /// change, receipt or revocation that arrives before the Chat reply.
    pub fn with_connection<T>(
        &mut self,
        ask: impl FnOnce(&mut DeviceReader) -> T,
    ) -> Result<(T, Vec<TerminalUpdate>)> {
        let Some(live) = self.live.take() else {
            return Ok((ask(&mut self.reader), Vec::new()));
        };
        self.reader.terminal = Some(Box::new(Listening { live, fault: None }));
        let answer = ask(&mut self.reader);
        let listening = self.reader.terminal.take().context(REOPEN)?;
        self.live = Some(listening.live);
        if let Some(error) = listening.fault {
            return Err(error);
        }
        let mut updates = Vec::new();
        self.catch_up(&mut updates)?;
        Ok((answer, updates))
    }

    /// Closes the terminal. Its connection can do something else now.
    pub fn into_connection(mut self) -> DeviceReader {
        self.close();
        self.reader
    }

    /// Prefetch one page alongside keys and live output. Follow the stream as
    /// usual and collect the answer with take_history. `drawing` is what the
    /// screen that someone reads on said about the rows above it.
    pub fn request_history(&mut self, rows: u32, drawing: Option<u64>) -> Result<()> {
        ensure!(rows <= 50_000, "Invalid terminal history position");
        let live = self.live.as_mut().context(REOPEN)?;
        if matches!(live.history, History::Idle) {
            live.history = History::Queued(rows, drawing);
            self.say()?;
        }
        Ok(())
    }

    /// A failed prefetch leaves the live screen intact and permits a retry.
    pub fn take_history(&mut self) -> Option<Result<TerminalUpdate>> {
        let live = self.live.as_mut()?;
        let History::Ready(page) = &mut live.history else {
            return None;
        };
        let page = page.take();
        live.history = History::Idle;
        Some(
            page.context("Terminal history is unavailable")
                .and_then(|frame| frame.history_update()),
        )
    }

    /// Whether the host answers questions about this shell. An agent answers
    /// in its own words, and an older host does not know the question.
    pub fn shell_helps(&self) -> bool {
        self.shell_help && self.live.is_some()
    }

    /// Asks one thing about this shell alongside keys and live output. Follow
    /// the stream as usual and collect the answer with take_shell. While the
    /// host has not answered, another question changes nothing.
    pub fn ask_shell(&mut self, help: Help) -> Result<()> {
        let live = self.live.as_mut().context(REOPEN)?;
        if matches!(live.question, Question::Idle) {
            live.question = Question::Queued(help);
            self.say()?;
        }
        Ok(())
    }

    /// A question that went wrong leaves the live screen intact.
    pub fn take_shell(&mut self) -> Option<Result<Helped, String>> {
        let live = self.live.as_mut()?;
        match std::mem::take(&mut live.question) {
            Question::Ready(said) => Some(said),
            open => {
                live.question = open;
                None
            }
        }
    }

    /// Reads the conversation of a session alongside keys and live output.
    /// Follow the stream as usual and collect the answer with take_chat. A
    /// later question takes the place of an earlier one, and the answer to
    /// that one goes nowhere.
    pub fn ask_chat(&mut self, task: &str) -> Result<()> {
        let live = self.live.as_mut().context(REOPEN)?;
        live.conversation = Conversation::Queued(task.to_owned());
        self.say()
    }

    /// A read that went wrong leaves the live screen intact.
    pub fn take_chat(&mut self) -> Option<Result<DeviceChat>> {
        let live = self.live.as_mut()?;
        match std::mem::take(&mut live.conversation) {
            Conversation::Ready(said) => Some(*said),
            open => {
                live.conversation = open;
                None
            }
        }
    }

    pub fn cancel_history(&mut self) {
        if let Some(live) = &mut self.live {
            live.history = History::Idle;
        }
    }

    pub fn history(&mut self, rows: u32) -> Result<(TerminalUpdate, u32)> {
        ensure!(rows <= 50_000, "Invalid terminal history position");
        let (frame, _) = self.exchange(
            json!({"op": "history", "lease": self.lease, "rows": rows, "keepYolo": self.visible}),
        )?;
        ensure!(
            frame.lease == self.lease && frame.reset && frame.history_rows <= rows,
            "Terminal history is unavailable"
        );
        let actual = frame.history_rows;
        self.beside(&frame);
        Ok((frame.history_update()?, actual))
    }

    pub fn input_notice(&self) -> Option<&str> {
        self.input_notice.as_deref()
    }

    /// The same, but only once.
    pub fn take_notice(&mut self) -> Option<String> {
        self.input_notice.take()
    }

    pub fn input(&mut self, text: &str) -> Result<Vec<TerminalUpdate>> {
        ensure!(
            !text.is_empty() && text.len() <= togle_session::INPUT_BYTES,
            "Invalid terminal input"
        );
        if self.live.is_some() {
            self.type_keys(text)?;
            return self.follow(ECHO);
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .context("Reopen the terminal")?;
        let sent = self.request(json!({"op": "sync", "lease": self.lease, "from": self.next,
            "sequence": self.sequence, "input": text}));
        if sent
            .as_ref()
            .is_err_and(|error| error.is::<TerminalInUse>())
        {
            // The host turned the keys away before it counted them.
            self.sequence -= 1;
            return sent;
        }
        sent.context(
            "The terminal did not confirm those keys. Check its screen before typing again.",
        )
    }

    pub fn close(&mut self) {
        self.cancel_history();
        let Ok(n) = random_id::<16>() else { return };
        let Ok(at) = now() else { return };
        let _ = self.reader.send(
            &json!({"kind": "terminal-request", "id": URL_SAFE_NO_PAD.encode(n), "at": at,
            "request": {"op": "close", "lease": self.lease}}),
        );
    }

    fn request(&mut self, mut request: Value) -> Result<Vec<TerminalUpdate>> {
        request["keepYolo"] = json!(self.visible);
        let (response, output) = self.exchange(request)?;
        self.accept(response, output)
    }

    /// Answers to keys can come before the one to this request.
    fn exchange(&mut self, request: Value) -> Result<(Frame, Vec<Frame>)> {
        exchange(&mut self.reader, self.live.as_mut(), request)
    }

    fn accept(&mut self, response: Frame, output: Vec<Frame>) -> Result<Vec<TerminalUpdate>> {
        ensure!(
            response.lease == self.lease && response.next <= response.end,
            "Invalid terminal response"
        );
        self.beside(&response);
        let mut updates = Vec::new();
        if self.live.is_some() {
            self.catch_up(&mut updates)?;
            // This is what the host said last.
            self.beside(&response);
            return Ok(updates);
        }
        for frame in output {
            if frame.lease == self.lease {
                self.apply(frame, &mut updates)?;
            }
        }
        if updates.is_empty() || response.next > self.next {
            self.apply(response, &mut updates)?;
        }
        Ok(updates)
    }

    fn apply(&mut self, frame: Frame, updates: &mut Vec<TerminalUpdate>) -> Result<()> {
        ensure!(
            frame.lease == self.lease && frame.next <= frame.end,
            "Invalid terminal response"
        );
        if frame.next < self.next || (!frame.reset && frame.next == self.next) {
            return Ok(());
        }
        let (size, bytes) = if frame.reset {
            reset_frame(&frame)?
        } else {
            ensure!(
                frame.data.len() <= 48_000 && !frame.compressed,
                "Invalid terminal output"
            );
            let units: Vec<_> = frame.data.encode_utf16().collect();
            let start = frame
                .next
                .checked_sub(units.len() as u64)
                .context("Invalid terminal position")?;
            ensure!(
                start <= self.next,
                "Terminal output fell behind. Reopen Terminal."
            );
            let offset = usize::try_from(self.next - start)?;
            (None, String::from_utf16(&units[offset..])?.into_bytes())
        };
        self.next = frame.next;
        updates.push(TerminalUpdate {
            bytes,
            size,
            reset: frame.reset,
            place: frame.place().filter(|_| frame.reset),
            above: frame.above().filter(|_| frame.reset),
            taken: frame.taken,
            still: false,
            marks: frame.into_marks(),
        });
        Ok(())
    }
}

fn open_frame(
    reader: &mut DeviceReader,
    task: &str,
    pane: Option<&str>,
    cols: u16,
    rows: u16,
) -> Result<Frame> {
    ensure!((1..=200).contains(&task.len()), "Invalid terminal session");
    let mut request = json!({"op": "open", "task": task, "size": {"cols": cols, "rows": rows},
        "screenCompression": true, "live": true, "attempts": true, "changes": CHANGES});
    if let Some(pane) = pane {
        ensure!(
            pane.strip_prefix("pane/").is_some_and(valid_id),
            "Invalid split"
        );
        request["shell"] = json!(pane);
    }
    let (open, _) = exchange(reader, None, request)?;
    ensure!(valid_id(&open.lease), "Invalid terminal lease");
    Ok(open)
}

type DecodedFrame = (Option<(u16, u16)>, Vec<u8>);

fn reset_frame(frame: &Frame) -> Result<DecodedFrame> {
    ensure!(frame.rows.is_null(), "Invalid terminal output");
    let size = frame.size.as_ref().map(|size| (size.cols, size.rows));
    ensure!(
        size.is_none_or(|(cols, rows)| (2..=500).contains(&cols) && (2..=500).contains(&rows)),
        "Invalid terminal dimensions"
    );
    let bytes = if frame.compressed {
        ensure!(frame.data.len() <= 48_000, "Terminal screen is too large");
        let data = STANDARD.decode(&frame.data)?;
        let mut bytes = Vec::new();
        DeflateDecoder::new(data.as_slice())
            .take((MAX_OUTPUT + 1) as u64)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_OUTPUT, "Terminal screen is too large");
        bytes
    } else {
        ensure!(
            frame.data.len() <= MAX_OUTPUT,
            "Terminal screen is too large"
        );
        frame.data.as_bytes().to_vec()
    };
    Ok((size, bytes))
}

fn exchange(
    reader: &mut DeviceReader,
    mut live: Option<&mut Live>,
    request: Value,
) -> Result<(Frame, Vec<Frame>)> {
    let id = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
    let opens = request["op"] == "open";
    reader
        .send(&json!({"kind": "terminal-request", "id": id, "at": now()?, "request": request}))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut updates = Vec::new();
    let mut total = 0;
    loop {
        let Some(note) = reader.receive(deadline)? else {
            continue;
        };
        if note["kind"] == "terminal-response" && note["id"] == id {
            if let Some(error) = note["error"].as_str() {
                return Err(refusal(note["code"].as_str(), error));
            }
            let (frame, screens) =
                Screens::opened(&note["frame"]).context("Invalid terminal response")?;
            let mut frame: Frame =
                serde_json::from_value(frame.into_owned()).context("Invalid terminal response")?;
            frame.screens = screens;
            return Ok((frame, updates));
        }
        if let Some(live) = &mut live {
            live.overhear(&note)?;
            continue;
        }
        // The terminal before this one can still send its last screens.
        if note["kind"] == "terminal-output" && !opens {
            let frame: Frame =
                serde_json::from_value(note["frame"].clone()).context("Invalid terminal output")?;
            total += frame.data.len();
            ensure!(
                updates.len() < 64 && total <= MAX_OUTPUT,
                "Terminal output fell behind. Reopen Terminal."
            );
            updates.push(frame);
        }
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 22
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::Wheel;

    fn frame(more: Value) -> Frame {
        let mut frame = json!({"lease": "a", "data": "", "next": 4, "end": 4, "reset": true,
            "historyRows": 30, "size": {"cols": 80, "rows": 24}});
        for (name, value) in more.as_object().unwrap() {
            frame[name] = value.clone();
        }
        serde_json::from_value(frame).unwrap()
    }

    #[test]
    fn link_spans_are_optional_bounded_and_belong_to_full_screens() {
        let more = json!({
            "links": [
                {"row":1, "from":3, "to":9, "url":"https://example.test/path"},
                {"row":24, "from":3, "to":9, "url":"https://outside.test"},
                {"row":1, "from":3, "to":81, "url":"https://outside.test"},
                {"row":1, "from":3, "to":3, "url":"https://empty.test"},
                {"row":1, "from":3, "to":9, "url":"a".repeat(2049)},
                null
            ],
            "wrapped":[1, 23, 24, -1, 70000, null]
        });
        let marks = frame(more.clone()).into_marks();
        assert_eq!(marks.wrapped, [1, 23]);
        assert_eq!(marks.links.len(), 1);
        assert_eq!(marks.links[0].url, "https://example.test/path");
        let mut partial = frame(more);
        partial.reset = false;
        assert_eq!(partial.into_marks(), TerminalMarks::default());
        assert_eq!(frame(json!({})).into_marks(), TerminalMarks::default());
    }

    #[test]
    fn a_screen_says_where_it_stands_and_who_takes_the_wheel() {
        let sent = frame(json!({"scrolled": 900, "kept": 400, "wheel": "mouse"}));
        let place = TerminalPlace {
            scrolled: 900,
            kept: 400,
            back: 30,
            wheel: Wheel::Mouse,
            drawing: None,
        };
        assert_eq!(sent.place(), Some(place));
        let own = frame(json!({"scrolled": 9, "kept": 4, "wheel": "history", "drawing": 7}));
        assert_eq!(own.place().unwrap().drawing, Some(7));
        let newer = frame(json!({"scrolled": 9, "kept": 40, "wheel": "something_newer"}));
        let place = newer.place().unwrap();
        assert_eq!((place.kept, place.wheel), (9, Wheel::History));
    }

    #[test]
    fn an_older_host_sends_screens_without_a_place() {
        for sent in [
            json!({}),
            json!({"scrolled": 900}),
            json!({"scrolled": 900, "wheel": "history"}),
            json!({"scrolled": null, "kept": null, "wheel": null}),
        ] {
            let above = sent["scrolled"].as_u64();
            let sent = frame(sent);
            assert_eq!((sent.place(), sent.above()), (None, above));
        }
        let newer = frame(json!({"scrolled": 900, "kept": 400, "wheel": "history"}));
        assert_eq!(newer.above(), None);
    }

    #[test]
    fn a_refusal_keeps_its_reason() {
        let in_use = "The terminal is in use on the host";
        assert!(refusal(Some("in-use"), "Later words").is::<TerminalInUse>());
        assert!(refusal(None, in_use).is::<TerminalInUse>());
        assert!(refusal(Some("pane-closed"), "").is::<ClosedPane>());
        for words in [
            "Terminal access is unavailable.",
            "This session has no open terminal",
        ] {
            let error = refusal(None, words);
            assert!(error.is::<NoTerminalAccess>() && error.to_string() == words);
        }
        assert!(refusal(Some("no-access"), "Later words").is::<NoTerminalAccess>());
        let other = refusal(None, &"x".repeat(900));
        assert!(!other.is::<NoTerminalAccess>() && other.to_string().len() == 240);
    }

    use crate::{
        Sent,
        reader::tests::{Computer, paired},
        rows::tests as rows,
    };

    const LEASE: &str = "llllllllllllllllllllll";

    fn shows(number: u64, words: &str, more: Value) -> Value {
        let mut frame = json!({"lease": LEASE, "data": words, "next": number, "end": number,
            "reset": true, "historyRows": 0, "size": {"cols": 80, "rows": 24}, "live": true});
        for (name, value) in more.as_object().unwrap() {
            frame[name] = value.clone();
        }
        frame
    }

    fn sends(computer: &mut Computer, frame: Value) {
        computer.says(json!({"kind": "terminal-output", "frame": frame}));
    }

    fn answers(computer: &mut Computer, asked: &Value, more: Value) {
        let mut note = json!({"kind": "terminal-response", "id": asked["id"]});
        for (name, value) in more.as_object().unwrap() {
            note[name] = value.clone();
        }
        computer.says(note);
    }

    /// Opens the terminal of a computer that then goes on as `host` says.
    fn open(host: impl FnOnce(&mut Computer) + Send + 'static) -> TerminalStream {
        open_on(json!({"attempts": true}), host)
    }

    /// The same with what this computer says about itself.
    fn open_on(about: Value, host: impl FnOnce(&mut Computer) + Send + 'static) -> TerminalStream {
        let (stream, updates) = open_at(shows(1, "$ ", about), host);
        assert_eq!(updates[0].bytes, b"$ ");
        stream
    }

    /// The same with this first screen.
    fn open_at(
        first: Value,
        host: impl FnOnce(&mut Computer) + Send + 'static,
    ) -> (TerminalStream, Vec<TerminalUpdate>) {
        let (reader, mut computer) = paired();
        std::thread::spawn(move || {
            let asked = computer.hears();
            assert_eq!(asked["request"]["op"], "open");
            assert_eq!(asked["request"]["live"], true);
            assert_eq!(asked["request"]["attempts"], true);
            assert_eq!(asked["request"]["changes"], CHANGES);
            // The last screen of an earlier terminal is on its way.
            computer.says(json!({"kind": "terminal-output", "lease": "gone", "error": "Gone"}));
            answers(&mut computer, &asked, json!({"frame": first}));
            host(&mut computer);
            // The phone lets go first.
            while computer.listens() {}
        });
        let (stream, updates) = TerminalStream::open(reader, "7", None, 80, 24).unwrap();
        assert!(stream.is_live());
        (stream, updates)
    }

    const HELLO: &str = "This computer has a long greeting for everyone.";

    fn screen(number: u64, words: [&str; 3]) -> crate::Shown {
        rows::shown(number, 0, &[HELLO, words[0], words[1], words[2]])
    }

    /// Only what changed since the last screen that the phone confirmed.
    fn part(host: &mut Sent, new: &crate::Shown, more: Value) -> Value {
        let mut frame = rows::frame(host, new);
        frame["lease"] = json!(LEASE);
        frame["live"] = json!(true);
        for (name, value) in more.as_object().unwrap() {
            frame[name] = value.clone();
        }
        frame
    }

    fn opens(host: &mut Sent) -> Value {
        let more = json!({"changes": CHANGES, "attempts": true});
        let first = part(host, &screen(1, ["$ ", "", ""]), more);
        host.confirmed(1);
        first
    }

    #[test]
    fn a_change_shows_the_whole_screen_also_beside_a_chat_read() {
        let mut host = Sent::default();
        let first = opens(&mut host);
        let (mut stream, updates) = open_at(first, move |computer| {
            let part = |host: &mut Sent, number, words| {
                let part = part(host, &screen(number, words), json!({"taken": 0}));
                assert_eq!(part["rows"]["base"], 1);
                part
            };
            sends(computer, part(&mut host, 2, ["$ l", "", ""]));
            assert_eq!(computer.hears()["kind"], "want");
            // This one gets lost, and the next ones do not need it.
            part(&mut host, 3, ["$ ls", "", ""]);
            sends(computer, part(&mut host, 4, ["$ ls", "a.txt", ""]));
            sends(computer, part(&mut host, 5, ["$ ls", "a.txt", "b.txt"]));
            computer.says(json!({"kind":"tasks","tasks":[]}));
        });
        let text = |number, words| screen(number, words).rows.text().into_bytes();
        assert_eq!(updates[0].bytes, text(1, ["$ ", "", ""]));
        let updates = stream.follow(Duration::from_secs(5)).unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].bytes, text(2, ["$ l", "", ""]));
        let (report, updates) = stream.with_connection(DeviceReader::tasks).unwrap();
        assert!(report.is_ok());
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].bytes, text(5, ["$ ls", "a.txt", "b.txt"]));
        assert_eq!(updates[0].size, Some((80, 4)));
    }

    #[test]
    fn a_change_that_does_not_fit_shows_nothing_and_a_whole_screen_follows() {
        let mut host = Sent::default();
        let first = opens(&mut host);
        let (mut stream, _) = open_at(first, move |computer| {
            assert_eq!(computer.hears()["request"]["input"], "l");
            let more = json!({"sequence": 1, "taken": 1, "agentStatus": "waiting"});
            let next = screen(2, ["$ l", "", ""]);
            let mut wrong = part(&mut host, &next, more.clone());
            wrong["rows"]["at"] = json!([2]);
            sends(computer, wrong);
            let request = computer.hears()["request"].clone();
            assert_eq!(
                (&request["op"], &request["whole"]),
                (&json!("keep"), &json!(true))
            );
            assert_eq!(request["from"], 1);
            host.clear();
            sends(computer, part(&mut host, &next, more));
        });
        stream.type_keys("l").unwrap();
        assert!(stream.follow(Duration::from_secs(5)).unwrap().is_empty());
        // What came beside the picture counts at once.
        assert!(!stream.typing());
        assert_eq!(
            stream.agent_status(),
            Some(togle_session::AgentStatus::Waiting)
        );
        let updates = stream.follow(Duration::from_secs(5)).unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(
            updates[0].bytes,
            screen(2, ["$ l", "", ""]).rows.text().as_bytes()
        );
        assert_eq!(updates[0].taken, Some(1));
    }

    #[test]
    fn a_change_never_shows_on_a_phone_that_did_not_agree_to_it() {
        let mut host = Sent::default();
        opens(&mut host);
        let mut stream = open(move |computer| {
            sends(
                computer,
                part(&mut host, &screen(2, ["$ l", "", ""]), json!({})),
            );
        });
        assert!(stream.follow(Duration::from_secs(5)).is_err());
        let page = part(&mut Sent::default(), &screen(2, ["", "", ""]), json!({}));
        let page = serde_json::from_value::<Frame>(page).unwrap();
        assert!(page.history_update().is_err());
    }

    /// The messages that version 5506ef3b sends for a plain shell.
    const EARLIER: [&str; 3] = [
        r#"{"attempts":true,"data":"\u001b[0m\u001b[?25l\u001b[2J\u001b[1;1H\u001b[0m$\u001b[0m\u001b[1;3H\u001b[?25h\u001b[1 q","end":3,"historyRows":0,"kept":0,"lease":"llllllllllllllllllllll","live":true,"next":3,"reset":true,"scrolled":0,"shellHelp":true,"size":{"cols":80,"rows":31},"wheel":"history"}"#,
        r#"{"compressed":true,"data":"fdQ7CsJQFIThhdzmLCEz17ywsBW3kEowkkBM8IHr98bppzpw+KuvmDRUjzScWC9p4CUNOOKcyi8iENdY5nWM7R6fqZzlFt/x9Z63tbSlKw1dk9Vk1xzUHFxTq6ld06hpXNOqaV3Tqelc06vpXYPqH6Gy0a5doK00RA1LDVnDWkPYsNiQNqw2xA3LDXnDekPgsOCQOKw4JU4rTonTilPitOKUOK04JU4rTonTilPitOKUOK04JU4rTonTimeJZyu+z0vWqpSVmcrCxPMH","end":9,"historyRows":0,"kept":0,"lease":"llllllllllllllllllllll","live":true,"next":9,"reset":true,"scrolled":0,"sequence":1,"shellHelp":true,"size":{"cols":80,"rows":31},"taken":1,"wheel":"history"}"#,
        r#"{"data":"","end":9,"lease":"llllllllllllllllllllll","live":true,"next":9,"sequence":2,"shellHelp":true,"taken":2}"#,
    ];

    #[test]
    fn an_earlier_computer_shows_its_screens_as_before() {
        let [first, next, word] =
            EARLIER.map(|frame| serde_json::from_str::<Value>(frame).unwrap());
        let words = Value::as_str(&first["data"]).unwrap().as_bytes().to_vec();
        let (mut stream, updates) = open_at(first, move |computer| {
            assert_eq!(computer.hears()["request"]["sequence"], 1);
            sends(computer, next);
            let request = computer.hears()["request"].clone();
            assert_eq!(
                (&request["from"], &request["whole"]),
                (&json!(9), &Value::Null)
            );
            sends(computer, word);
        });
        assert_eq!(updates[0].bytes, words);
        assert!(stream.shell_helps());
        stream.type_keys("l").unwrap();
        let shown = follow(&mut stream).unwrap();
        assert_eq!((shown.len(), shown[0].1), (1, Some(1)));
        let shown = &shown[0].0;
        assert!(shown.contains("\x1b[30;1H  30 a line of the old version\x1b[0m\x1b[31;1H"));
        assert_eq!(shown.matches("a line of the old version").count(), 30);
        stream.type_keys("s").unwrap();
        assert_eq!(follow(&mut stream).unwrap(), [(String::new(), Some(2))]);
        assert!(!stream.typing());
    }

    fn follow(stream: &mut TerminalStream) -> Result<Vec<(String, Option<u64>)>> {
        let updates = stream.follow(Duration::from_secs(5))?;
        let words = |update: TerminalUpdate| String::from_utf8(update.bytes).unwrap();
        Ok(updates
            .into_iter()
            .map(|update| (update.taken, words(update)))
            .map(|(taken, words)| (words, taken))
            .collect())
    }

    #[test]
    fn a_chat_read_preserves_concurrent_terminal_output_and_status() {
        let mut stream = open(|computer| {
            assert_eq!(computer.hears()["kind"], "want");
            sends(
                computer,
                shows(2, "question", json!({"agentStatus":"waiting"})),
            );
            computer.says(json!({"kind":"tasks","tasks":[]}));
        });
        let (report, updates) = stream.with_connection(DeviceReader::tasks).unwrap();
        assert!(report.unwrap().tasks.is_empty());
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].bytes, b"question");
        assert_eq!(
            stream.agent_status(),
            Some(togle_session::AgentStatus::Waiting)
        );
    }

    #[test]
    fn receipts_during_chat_keep_the_newest_screen_and_its_own_byte_count() {
        let mut stream = open(|computer| {
            assert_eq!(computer.hears()["kind"], "want");
            sends(computer, shows(4, "latest", json!({"taken": 2})));
            sends(computer, shows(3, "late", json!({"taken": 1})));
            for taken in 3..=6 {
                sends(
                    computer,
                    shows(4, "", json!({"reset": false, "taken": taken})),
                );
            }
            computer.says(json!({"kind":"tasks","tasks":[]}));
        });
        let (report, updates) = stream.with_connection(DeviceReader::tasks).unwrap();
        assert!(report.is_ok());
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].bytes, b"latest");
        assert_eq!(updates[0].taken, Some(2));
        assert!(!updates[1].reset && updates[1].bytes.is_empty());
        assert_eq!(updates[1].taken, Some(6));
    }

    #[test]
    fn a_late_screen_cannot_restore_old_pane_or_yolo_controls() {
        let mut stream = open(|_| {});
        let mut updates = Vec::new();
        let latest = json!({
            "reset": false, "inputNotice": "Closed",
            "paneOffer": {"masterEnded": true, "token": LEASE, "panes": []}
        });
        let stale = json!({
            "inputNotice": "Old", "paneOffer": {"token": LEASE, "panes": []},
            "nativeYolo": {"state":{"enabled":true, "version":2}, "controlled":true}
        });
        // A status report for a newer revision can arrive before its pixels.
        for frame in [
            shows(4, "", latest),
            shows(3, "previous", stale.clone()),
            shows(2, "late", stale),
        ] {
            stream
                .accept_live(serde_json::from_value(frame).unwrap(), &mut updates)
                .unwrap();
        }
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].bytes, b"previous");
        assert!(stream.panes().unwrap().master_ended);
        assert!(stream.yolo().is_none());
        assert_eq!(stream.input_notice(), Some("Closed"));
    }

    #[test]
    fn a_receipt_says_whether_the_last_screen_still_stands() {
        let mut stream = open(|_| {});
        let mut updates = Vec::new();
        let count = |taken| json!({"reset": false, "taken": taken});
        for frame in [
            shows(2, "$ ", json!({"taken": 0})),
            shows(2, "", count(1)),
            // Its screen got lost on the way.
            shows(3, "", count(2)),
        ] {
            stream
                .accept_live(serde_json::from_value(frame).unwrap(), &mut updates)
                .unwrap();
        }
        let seen: Vec<_> = updates
            .iter()
            .map(|news| (news.taken, news.still))
            .collect();
        assert_eq!(seen, [(Some(0), false), (Some(1), true), (Some(2), false)]);
    }

    #[test]
    fn a_denial_during_a_chat_read_still_closes_the_terminal() {
        let mut stream = open(|computer| {
            assert_eq!(computer.hears()["kind"], "want");
            sends(computer, shows(4, "do not display", json!({})));
            computer.says(json!({"kind":"terminal-output","lease":LEASE,
                "frame":{"lease":LEASE,"next":1},
                "code":"no-access","error":"Terminal access is unavailable."}));
        });
        let blocked = stream.with_connection(|reader| reader.tasks().ok());
        assert!(
            blocked
                .err()
                .is_some_and(|err| err.is::<NoTerminalAccess>())
        );
        let live = stream.live.as_ref().unwrap();
        assert!(live.kept.is_empty() && live.ready.is_empty());
    }

    #[test]
    fn a_status_change_does_not_need_screen_output_and_stale_screens_cannot_undo_it() {
        use togle_session::AgentStatus;
        let mut stream = open(|computer| {
            sends(
                computer,
                json!({
                    "lease": LEASE, "data": "", "next": 1, "end": 1, "agentStatus": "ready"
                }),
            );
        });
        assert_eq!(stream.agent_status(), None, "older host on open");
        assert!(follow(&mut stream).unwrap().is_empty());
        assert_eq!(stream.agent_status(), Some(AgentStatus::Ready));
        let mut updates = Vec::new();
        let status = |n, state| {
            serde_json::from_value(shows(n, "same", json!({"agentStatus": state}))).unwrap()
        };
        stream
            .accept_live(status(3, "waiting"), &mut updates)
            .unwrap();
        stream
            .accept_live(status(2, "working"), &mut updates)
            .unwrap();
        assert_eq!(stream.agent_status(), Some(AgentStatus::Waiting));
        stream.install(status(1, "failed"), (80, 24)).unwrap();
        assert_eq!(stream.agent_status(), Some(AgentStatus::Failed));
        stream.install(status(1, "future-state"), (80, 24)).unwrap();
        assert_eq!(stream.agent_status(), None);
    }

    #[test]
    fn keys_do_not_wait_and_screens_come_by_themselves() {
        let mut stream = open(|computer| {
            // Both keys are here before the host says a word.
            for (at, key) in ["l", "s"].into_iter().enumerate() {
                let request = computer.hears()["request"].clone();
                assert_eq!(
                    (&request["op"], &request["input"]),
                    (&json!("sync"), &json!(key))
                );
                assert_eq!(request["sequence"], at + 1);
            }
            sends(
                computer,
                shows(3, "$ ls", json!({"sequence": 2, "taken": 2})),
            );
            // One that comes late shows nothing older.
            sends(
                computer,
                shows(2, "$ l", json!({"sequence": 1, "taken": 1})),
            );
        });
        stream.type_keys("l").unwrap();
        stream.type_keys("s").unwrap();
        let shown = follow(&mut stream).unwrap();
        assert_eq!(shown, [("$ ls".to_owned(), Some(2))]);
        // A call from another thread ends the wait.
        let waker = stream.waker();
        let start = Instant::now();
        let caller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            waker.wake();
        });
        while start.elapsed() < Duration::from_millis(30) {
            assert!(follow(&mut stream).unwrap().is_empty());
        }
        caller.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn prefetch_allows_keys_and_screens_before_the_page_and_never_confirms_input() {
        let mut stream = open(|computer| {
            let page = computer.hears();
            assert_eq!(page["request"]["op"], "history");
            assert_eq!(page["request"]["rows"], 3);
            assert_eq!(computer.hears()["request"]["input"], "x");
            sends(
                computer,
                shows(
                    2,
                    "$ x",
                    json!({
                        "sequence": 1, "taken": 1, "agentStatus": "working"
                    }),
                ),
            );
            // The phone must have displayed that screen before we answer.
            assert_eq!(computer.hears()["request"]["input"], "y");
            let old = shows(
                2,
                "older",
                json!({
                    "historyRows": 3, "sequence": 2, "taken": 2, "agentStatus": "waiting"
                }),
            );
            answers(computer, &page, json!({"frame": old}));
        });
        stream.request_history(3, None).unwrap();
        stream.type_keys("x").unwrap();
        assert_eq!(follow(&mut stream).unwrap(), [("$ x".to_owned(), Some(1))]);
        assert!(stream.take_history().is_none());
        stream.type_keys("y").unwrap();
        assert!(follow(&mut stream).unwrap().is_empty());
        let page = stream.take_history().unwrap().unwrap();
        assert_eq!(page.bytes, b"older");
        assert_eq!(page.taken, None);
        assert_eq!(stream.pending_bytes(), 1);
        assert_eq!(
            stream.agent_status(),
            Some(togle_session::AgentStatus::Working)
        );
        assert!(stream.take_history().is_none());
    }

    #[test]
    fn canceled_or_wrong_lease_pages_are_not_drawn_during_a_chat_read() {
        let mut stream = open(|computer| {
            let old = computer.hears();
            let current = computer.hears();
            assert_eq!(computer.hears()["kind"], "want");
            answers(
                computer,
                &old,
                json!({"frame":shows(2, "canceled", json!({}))}),
            );
            answers(
                computer,
                &current,
                json!({"frame":shows(2, "wrong", json!({"lease":"gone"}))}),
            );
            computer.says(json!({"kind":"tasks","tasks":[]}));
        });
        stream.request_history(3, None).unwrap();
        stream.cancel_history();
        stream.request_history(6, None).unwrap();
        let (report, updates) = stream.with_connection(DeviceReader::tasks).unwrap();
        assert!(report.is_ok() && updates.is_empty());
        assert!(stream.take_history().unwrap().is_err());
    }

    #[test]
    fn an_expired_prefetch_releases_its_slot_without_closing_the_stream() {
        let mut stream = open(|computer| {
            let old = computer.hears();
            let current = computer.hears();
            answers(computer, &old, json!({"frame":shows(1, "late", json!({}))}));
            answers(
                computer,
                &current,
                json!({"frame":shows(2, "retry", json!({}))}),
            );
        });
        stream.request_history(3, None).unwrap();
        let History::Waiting { deadline, .. } = &mut stream.live.as_mut().unwrap().history else {
            panic!("history request was not posted");
        };
        *deadline = Instant::now();
        assert!(stream.follow(Duration::ZERO).unwrap().is_empty());
        assert!(stream.take_history().unwrap().is_err());
        stream.request_history(3, None).unwrap();
        assert!(follow(&mut stream).unwrap().is_empty());
        assert_eq!(stream.take_history().unwrap().unwrap().bytes, b"retry");
    }

    #[test]
    fn a_history_denial_withdraws_access_even_during_a_chat_read() {
        let mut stream = open(|computer| {
            let asked = computer.hears();
            assert_eq!(computer.hears()["kind"], "want");
            sends(computer, shows(2, "discard", json!({})));
            answers(
                computer,
                &asked,
                json!({"code":"no-access", "error":"Revoked"}),
            );
        });
        stream.request_history(3, None).unwrap();
        let result = stream.with_connection(DeviceReader::tasks);
        assert!(
            result
                .err()
                .is_some_and(|error| error.is::<NoTerminalAccess>())
        );
        assert!(stream.take_history().is_none());
        assert!(stream.live.as_ref().unwrap().kept.is_empty());
    }

    fn output(line: &str) -> Value {
        json!({"shell": {"output": {"command": "ls", "lines": [line]}}})
    }

    fn lines(said: Option<Result<Helped, String>>) -> Vec<String> {
        match said {
            Some(Ok(Helped::Output(output))) => output.lines,
            other => panic!("not an output: {other:?}"),
        }
    }

    #[test]
    fn keys_and_screens_go_on_while_the_host_reads_a_shell() {
        let mut stream = open(|computer| {
            let asked = computer.hears();
            assert_eq!(
                asked["request"],
                json!({"op": "shell", "lease": LEASE, "ask": "output"})
            );
            assert_eq!(computer.hears()["request"]["input"], "x");
            sends(
                computer,
                shows(2, "$ x", json!({"sequence": 1, "taken": 1})),
            );
            assert_eq!(computer.hears()["request"]["input"], "y");
            // Signs that nobody sees go no further than this phone.
            answers(computer, &asked, output("one\u{1b}[31m\u{200b}two"));
        });
        stream.ask_shell(Help::Output).unwrap();
        // One question at a time.
        stream.ask_shell(Help::Port).unwrap();
        stream.type_keys("x").unwrap();
        assert_eq!(follow(&mut stream).unwrap(), [("$ x".to_owned(), Some(1))]);
        assert!(stream.take_shell().is_none());
        stream.type_keys("y").unwrap();
        assert!(follow(&mut stream).unwrap().is_empty());
        assert_eq!(lines(stream.take_shell()), ["onetwo"]);
        assert!(stream.take_shell().is_none());
        // An answer about a shell says nothing about the keys.
        assert_eq!(stream.pending_bytes(), 1);
    }

    /// The host answers a read of the conversation.
    fn reports(computer: &mut Computer, asked: &Value, progress: &str) {
        let report = json!({"task": "7", "activity": [], "progress": progress});
        computer.says(json!({"kind": "phone-report", "n": asked["n"], "report": report}));
    }

    fn progress(said: Option<Result<DeviceChat>>) -> String {
        said.expect("no answer").unwrap().progress.unwrap()
    }

    #[test]
    fn keys_and_screens_go_on_while_the_host_reads_the_conversation() {
        let mut stream = open(|computer| {
            let asked = computer.hears();
            assert_eq!(asked["kind"], "phone-read");
            assert_eq!(asked["query"]["task"], "7");
            assert_eq!(asked["query"]["view"], "chat");
            assert_eq!(computer.hears()["request"]["input"], "x");
            sends(
                computer,
                shows(2, "$ x", json!({"sequence": 1, "taken": 1})),
            );
            assert_eq!(computer.hears()["request"]["input"], "y");
            reports(computer, &asked, "Reads the files");
        });
        stream.ask_chat("7").unwrap();
        stream.type_keys("x").unwrap();
        assert_eq!(follow(&mut stream).unwrap(), [("$ x".to_owned(), Some(1))]);
        assert!(stream.take_chat().is_none());
        stream.type_keys("y").unwrap();
        assert!(follow(&mut stream).unwrap().is_empty());
        assert_eq!(progress(stream.take_chat()), "Reads the files");
        assert!(stream.take_chat().is_none());
        // The conversation says nothing about the keys.
        assert_eq!(stream.pending_bytes(), 1);
    }

    #[test]
    fn keys_that_wait_for_their_turn_go_before_a_read_of_the_conversation() {
        let mut live = Live::new(&mut frame(json!({})), (80, 24));
        let start = Instant::now();
        for _ in 0..4 {
            assert!(live.terminal.type_keys("x"));
            assert!(live.next(start, true).unwrap().is_some());
        }
        assert!(live.terminal.type_keys("y"));
        live.conversation = Conversation::Queued("7".into());
        assert!(live.next(start, true).unwrap().is_none());
        assert!(live.read_chat(start).is_none());
        let later = start + KEY_SLOT;
        let keys = live.next(later, true).unwrap().unwrap();
        assert_eq!(keys.request["input"], "y");
        assert_eq!(live.read_chat(later).unwrap()["kind"], "phone-read");
        assert!(live.read_chat(later).is_none());
    }

    #[test]
    fn an_answer_to_an_earlier_read_of_the_conversation_goes_nowhere() {
        let mut stream = open(|computer| {
            let asked = [computer.hears(), computer.hears()];
            assert_ne!(asked[0]["n"], asked[1]["n"]);
            for (asked, words) in asked.iter().zip(["earlier", "later"]) {
                reports(computer, asked, words);
            }
            // This one stays without an answer.
            let lost = computer.hears();
            let next = computer.hears();
            reports(computer, &lost, "late");
            reports(computer, &next, "next");
        });
        stream.ask_chat("7").unwrap();
        stream.ask_chat("7").unwrap();
        assert!(follow(&mut stream).unwrap().is_empty());
        assert_eq!(progress(stream.take_chat()), "later");
        stream.ask_chat("7").unwrap();
        let live = stream.live.as_mut().unwrap();
        let Conversation::Waiting { deadline, .. } = &mut live.conversation else {
            panic!("the read was not posted");
        };
        *deadline = Instant::now();
        assert!(stream.follow(Duration::ZERO).unwrap().is_empty());
        assert!(stream.take_chat().unwrap().is_err());
        stream.ask_chat("7").unwrap();
        assert!(follow(&mut stream).unwrap().is_empty());
        assert_eq!(progress(stream.take_chat()), "next");
    }

    #[test]
    fn a_read_of_the_conversation_goes_on_in_the_next_pane() {
        let mut stream = open(|computer| {
            let lost = computer.hears();
            assert_eq!(computer.hears()["request"]["op"], "close");
            let asked = computer.hears();
            assert_eq!(asked["request"]["op"], "open");
            reports(computer, &lost, "nobody takes it");
            answers(
                computer,
                &asked,
                json!({"frame": shows(1, "$ ", json!({"attempts": true}))}),
            );
            let again = computer.hears();
            assert_eq!(again["kind"], "phone-read");
            assert_ne!(again["n"], lost["n"]);
            reports(computer, &again, "here");
        });
        stream.ask_chat("7").unwrap();
        assert_eq!(stream.select("7", None, 80, 24).unwrap().len(), 1);
        assert!(follow(&mut stream).unwrap().is_empty());
        assert_eq!(progress(stream.take_chat()), "here");
    }

    #[test]
    fn a_denial_while_the_host_reads_the_conversation_ends_the_terminal() {
        let mut stream = open(|computer| {
            assert_eq!(computer.hears()["kind"], "phone-read");
            computer.says(json!({"kind": "terminal-output", "lease": LEASE,
                "code": "no-access", "error": "Terminal access is unavailable."}));
        });
        stream.ask_chat("7").unwrap();
        assert!(follow(&mut stream).unwrap_err().is::<NoTerminalAccess>());
        assert!(stream.take_chat().is_none());
    }

    #[test]
    fn a_page_and_a_question_about_the_shell_never_mix() {
        let mut stream = open(|computer| {
            let page = computer.hears();
            assert_eq!(page["request"]["op"], "history");
            let asked = computer.hears();
            assert_eq!(asked["request"]["ask"], json!("port"));
            let older = shows(2, "older", json!({"historyRows": 3}));
            answers(computer, &page, json!({"frame": older}));
            answers(computer, &asked, json!({"shell": {"port": null}}));
        });
        stream.request_history(3, None).unwrap();
        stream.ask_shell(Help::Port).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        let (mut page, mut said) = (None, None);
        while (page.is_none() || said.is_none()) && Instant::now() < end {
            assert!(follow(&mut stream).unwrap().is_empty());
            page = page.or_else(|| stream.take_history());
            said = said.or_else(|| stream.take_shell());
        }
        assert_eq!(page.unwrap().unwrap().bytes, b"older");
        assert_eq!(said, Some(Ok(Helped::Port(None))));
    }

    #[test]
    fn an_answer_to_something_else_and_a_refusal_leave_the_terminal_open() {
        let mut stream = open(|computer| {
            let port = computer.hears();
            answers(computer, &port, output("not a port"));
            let asked = computer.hears();
            let words = "An agent runs in this terminal.";
            answers(computer, &asked, json!({"error": words, "code": "other"}));
            // This one stays without an answer.
            let lost = computer.hears();
            let next = computer.hears();
            answers(computer, &lost, output("late"));
            answers(computer, &next, output("new"));
        });
        let mut ask = |help| {
            stream.ask_shell(help).unwrap();
            assert!(follow(&mut stream).unwrap().is_empty());
            stream.take_shell()
        };
        assert_eq!(ask(Help::Port), Some(Err(UNCLEAR.to_owned())));
        let refused = "An agent runs in this terminal.".to_owned();
        assert_eq!(ask(Help::Output), Some(Err(refused)));
        stream.ask_shell(Help::Output).unwrap();
        let Question::Waiting { deadline, .. } = &mut stream.live.as_mut().unwrap().question else {
            panic!("the question was not posted");
        };
        *deadline = Instant::now();
        assert!(stream.follow(Duration::ZERO).unwrap().is_empty());
        assert_eq!(stream.take_shell(), Some(Err(UNCLEAR.to_owned())));
        stream.ask_shell(Help::Output).unwrap();
        assert!(follow(&mut stream).unwrap().is_empty());
        assert_eq!(lines(stream.take_shell()), ["new"]);
    }

    #[test]
    fn a_question_after_the_right_ended_withdraws_the_terminal() {
        let mut stream = open(|computer| {
            let asked = computer.hears();
            assert_eq!(computer.hears()["kind"], "want");
            sends(computer, shows(2, "discard", json!({})));
            answers(
                computer,
                &asked,
                json!({"code": "no-access", "error": "Terminal access is unavailable."}),
            );
        });
        stream.ask_shell(Help::Output).unwrap();
        // Chat uses the connection at that moment.
        let result = stream.with_connection(DeviceReader::tasks);
        assert!(
            result
                .err()
                .is_some_and(|error| error.is::<NoTerminalAccess>())
        );
        assert!(stream.take_shell().is_none());
        assert!(stream.live.as_ref().unwrap().kept.is_empty());
    }

    #[test]
    fn only_a_host_that_says_so_answers_about_a_shell() {
        let mut stream = open(|_| {});
        assert!(!stream.shell_helps(), "an older host or an agent");
        let frame = |more| serde_json::from_value(shows(1, "$ ", more)).unwrap();
        stream
            .install(frame(json!({"shellHelp": true})), (80, 24))
            .unwrap();
        assert!(stream.shell_helps());
        // The next terminal of the same connection is one of an agent.
        stream.install(frame(json!({})), (80, 24)).unwrap();
        assert!(!stream.shell_helps());
    }

    #[test]
    fn key_repeats_stay_in_order_and_leave_room_for_control_messages() {
        let mut live = Live::new(&mut frame(json!({})), (80, 24));
        let start = Instant::now();
        let mut packets = 0;
        let mut typed = String::new();
        let mut sent = String::new();
        for i in 0..1000 {
            let key = char::from(b'a' + (i % 26) as u8);
            typed.push(key);
            assert!(live.terminal.type_keys(&key.to_string()));
            if let Some(next) = live.next(start + Duration::from_millis(i), true).unwrap() {
                packets += 1;
                assert_eq!(next.request["sequence"], packets);
                sent.push_str(next.request["input"].as_str().unwrap());
            }
            if i < 4 {
                assert_eq!(sent, typed);
            }
            assert!(typed.len() - sent.len() <= KEY_SLOT.as_millis() as usize);
        }
        assert!(packets <= 31);
        let last = live
            .next(start + Duration::from_secs(1) + KEY_SLOT, true)
            .unwrap()
            .unwrap();
        sent.push_str(last.request["input"].as_str().unwrap());
        assert_eq!(sent, typed);
    }

    #[test]
    fn a_full_live_queue_can_follow_screens_and_retry_only_the_suffix() {
        const BYTES: usize = 64 * 1024;
        const PIECES: usize = BYTES / togle_session::INPUT_BYTES;
        let mut stream = open(|computer| {
            let piece = "x".repeat(togle_session::INPUT_BYTES);
            for seq in 1..=PIECES {
                let keys = &computer.hears()["request"];
                assert_eq!(keys["sequence"], seq);
                assert_eq!(keys["input"], piece);
            }
            sends(
                computer,
                shows(2, "prefix", json!({"sequence": PIECES, "taken": BYTES})),
            );
            let keys = &computer.hears()["request"];
            assert_eq!(keys["sequence"], PIECES + 1);
            assert_eq!(keys["input"], "end\r");
            sends(
                computer,
                shows(
                    3,
                    "done",
                    json!({"sequence": PIECES + 1, "taken": BYTES + 4}),
                ),
            );
        });
        // Fill the byte queue before its first opportunity to flush.
        let live = &mut stream.live.as_mut().unwrap().terminal;
        assert!(live.type_keys(&"x".repeat(BYTES)));
        assert!(stream.try_type_keys("end\r").unwrap().is_some());
        let prefix = stream
            .follow_blocked(Duration::from_secs(5), "end\r".len())
            .unwrap();
        assert_eq!(prefix.len(), 1);
        assert_eq!(prefix[0].bytes, b"prefix");
        assert_eq!(prefix[0].taken, Some(BYTES as u64));
        assert!(!stream.typing());
        assert!(stream.try_type_keys("end\r").unwrap().is_none());
        assert!(stream.typing());
        assert_eq!(
            follow(&mut stream).unwrap(),
            [("done".to_owned(), Some((BYTES + 4) as u64))]
        );
        assert!(!stream.typing());
    }

    #[test]
    fn a_refusal_while_waiting_for_room_counts_the_held_chunk_once_without_replay() {
        let mut stream = open(|computer| {
            let keys = computer.hears();
            answers(computer, &keys, json!({"error":"In use", "code":"in-use"}));
            let next = computer.hears();
            assert_eq!(next["request"]["input"], "x");
            assert_eq!(next["request"]["sequence"], 1);
            // The same number again, so it says that this is a new attempt.
            assert_eq!(keys["request"]["attempt"], 0);
            assert_eq!(next["request"]["attempt"], 1);
            sends(computer, shows(2, "$ x", json!({"sequence":1, "taken":1})));
        });
        stream.type_keys("abc").unwrap();
        let refused = stream.follow_blocked(Duration::from_secs(5), "tail\r".len());
        assert!(refused.err().is_some_and(|err| err.is::<TerminalInUse>()));
        assert_eq!(stream.pending_bytes(), 0);
        stream.type_keys("x").unwrap();
        assert_eq!(follow(&mut stream).unwrap(), [("$ x".to_owned(), Some(9))]);
    }

    #[test]
    fn a_refusal_of_an_earlier_host_ends_the_view_and_says_why() {
        let mut stream = open_on(json!({}), |computer| {
            let keys = computer.hears();
            assert!(keys["request"].get("attempt").is_none());
            answers(computer, &keys, json!({"error":"In use", "code":"in-use"}));
        });
        stream.type_keys("abc").unwrap();
        let error = follow(&mut stream).unwrap_err();
        assert!(!error.is::<TerminalInUse>());
        assert_eq!(error.to_string(), OLD_HOST);
        // Nothing that is typed now could take a number twice.
        assert!(stream.type_keys("x").is_err());
    }

    #[test]
    fn a_phone_from_the_background_reads_what_waits_before_it_gives_up() {
        let (says, said) = std::sync::mpsc::channel();
        let mut stream = open(move |computer| {
            assert_eq!(computer.hears()["request"]["input"], "l");
            computer.strays();
            let more = json!({"sequence": 1, "taken": 1});
            sends(computer, shows(2, "$ l", more));
            says.send(()).unwrap();
        });
        let sleeps = |stream: &mut TerminalStream| {
            let live = stream.live.as_mut().unwrap();
            live.terminal.sleeps(Duration::from_secs(11));
        };
        stream.type_keys("l").unwrap();
        said.recv_timeout(Duration::from_secs(5)).unwrap();
        sleeps(&mut stream);
        assert_eq!(follow(&mut stream).unwrap(), [("$ l".to_owned(), Some(1))]);
        // Without an answer the view ends as before.
        stream.type_keys("s").unwrap();
        sleeps(&mut stream);
        let error = stream.follow(Duration::ZERO).err().unwrap().to_string();
        assert_eq!(error, "The other computer did not reply");
    }

    #[test]
    fn a_phone_from_the_background_takes_the_answers_that_wait() {
        let (says, said) = std::sync::mpsc::channel();
        let mut stream = open(move |computer| {
            let [page, shell, chat] = [(); 3].map(|()| computer.hears());
            let older = shows(2, "older", json!({"historyRows": 3}));
            answers(computer, &page, json!({"frame": older}));
            answers(computer, &shell, output("one"));
            reports(computer, &chat, "here");
            says.send(()).unwrap();
        });
        stream.request_history(3, None).unwrap();
        stream.ask_shell(Help::Output).unwrap();
        stream.ask_chat("7").unwrap();
        said.recv_timeout(Duration::from_secs(5)).unwrap();
        let live = stream.live.as_mut().unwrap();
        let (
            History::Waiting { deadline: page, .. },
            Question::Waiting {
                deadline: shell, ..
            },
            Conversation::Waiting { deadline: chat, .. },
        ) = (
            &mut live.history,
            &mut live.question,
            &mut live.conversation,
        )
        else {
            panic!("the phone did not ask for all three");
        };
        let slept = Instant::now();
        (*page, *shell, *chat) = (slept, slept, slept);
        assert!(stream.follow(Duration::ZERO).unwrap().is_empty());
        assert_eq!(stream.take_history().unwrap().unwrap().bytes, b"older");
        assert_eq!(lines(stream.take_shell()), ["one"]);
        assert_eq!(progress(stream.take_chat()), "here");
    }

    #[test]
    fn what_comes_beside_an_answer_is_not_lost() {
        let mut stream = open(|computer| {
            let keys = computer.hears();
            assert_eq!(keys["request"]["input"], "x");
            let asked = computer.hears();
            assert_eq!(asked["request"]["op"], "history");
            sends(computer, shows(2, "$ new", json!({})));
            answers(
                computer,
                &keys,
                json!({"error": "Later words", "code": "in-use"}),
            );
            let older = shows(2, "older", json!({"historyRows": 3}));
            answers(computer, &asked, json!({"frame": older}));
            let keys = computer.hears();
            assert_eq!(
                (&keys["request"]["input"], &keys["request"]["sequence"]),
                (&json!("y"), &json!(1))
            );
            sends(
                computer,
                shows(3, "$ y", json!({"sequence": 1, "taken": 1})),
            );
        });
        stream.type_keys("x").unwrap();
        let (older, rows) = stream.history(3).unwrap();
        assert_eq!((older.bytes.as_slice(), rows), (&b"older"[..], 3));
        // Someone types on the computer. The view goes on.
        assert!(follow(&mut stream).unwrap_err().is::<TerminalInUse>());
        assert_eq!(follow(&mut stream).unwrap(), [("$ new".to_owned(), None)]);
        stream.type_keys("y").unwrap();
        // The first key is done with, too.
        assert_eq!(follow(&mut stream).unwrap(), [("$ y".to_owned(), Some(2))]);
    }

    #[test]
    fn a_terminal_that_ends_says_why() {
        let mut stream = open(|computer| {
            computer.says(json!({"kind": "terminal-output", "lease": LEASE,
                "error": "This terminal closed", "code": "pane-closed"}));
        });
        assert!(follow(&mut stream).unwrap_err().is::<ClosedPane>());
    }
}
