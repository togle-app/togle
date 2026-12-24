use crate::{
    DeviceReader, LiveTerminal,
    reader::{now, random_id, reported_status},
};
use anyhow::{Context, Result, bail, ensure};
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

const MAX_OUTPUT: usize = 384 * 1024;
/// Keys leave the relay this room for other messages.
const SPARE: usize = 3;
/// So many screens wait while something else is on its way.
const KEPT: usize = 4;
/// Where keys and screens still take turns, a program gets this long to show
/// a key.
const ECHO: Duration = Duration::from_millis(80);
const REOPEN: &str = "Reopen the terminal";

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
        formatter.write_str("This terminal is in use on the host. Your keys were not sent.")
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
}

#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "agentStatus")]
    agent_status: Option<String>,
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
    #[serde(rename = "historyRows", default)]
    history_rows: u32,
    scrolled: Option<u64>,
    kept: Option<u64>,
    wheel: Option<togle_session::Wheel>,
    #[serde(rename = "nativeYolo")]
    yolo: Option<TerminalYolo>,
    /// The host sends each new screen by itself.
    #[serde(default)]
    live: bool,
    sequence: Option<u64>,
    taken: Option<u64>,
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
        })
    }

    fn above(&self) -> Option<u64> {
        self.scrolled.filter(|_| self.place().is_none())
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
}

pub struct TerminalStream {
    agent_status: Option<togle_session::AgentStatus>,
    input_notice: Option<String>,
    panes: Option<togle_session::PaneOffer>,
    reader: DeviceReader,
    lease: String,
    next: u64,
    sequence: u64,
    yolo: Option<TerminalYolo>,
    visible: bool,
    live: Option<Live>,
}

/// What belongs to a terminal whose host sends the screens by itself.
struct Live {
    terminal: LiveTerminal,
    /// Screens that came while something else was awaited.
    kept: Vec<Frame>,
    /// Updates that were there before the host turned keys away.
    ready: Vec<TerminalUpdate>,
    /// It turned keys away, and nobody said so yet.
    refused: bool,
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
    fn new(open: &Frame) -> Self {
        Self {
            terminal: LiveTerminal::new(open.lease.clone(), open.next, Instant::now()),
            kept: Vec::new(),
            ready: Vec::new(),
            refused: false,
        }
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
            Some("terminal-response") => {
                let id = note["id"].as_str().unwrap_or_default();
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
            return Err(error);
        }
        let frame: Frame =
            serde_json::from_value(note["frame"].clone()).context("Invalid terminal output")?;
        Ok(Some(frame).filter(|frame| frame.lease == self.terminal.lease()))
    }

    /// Something came before the answer that is awaited. A host sends whole
    /// screens, so only the last ones count.
    fn overhear(&mut self, note: &Value) -> Result<()> {
        match self.hear(note) {
            Ok(frame) => self.kept.extend(frame),
            Err(error) if error.is::<TerminalInUse>() => self.refused = true,
            Err(error) => return Err(error),
        }
        let surplus = self.kept.len().saturating_sub(KEPT);
        self.kept.drain(..surplus);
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
            panes: None,
            reader,
            lease: String::new(),
            next: 0,
            sequence: 0,
            yolo: None,
            visible: false,
            input_notice: None,
            live: None,
        };
        let updates = stream.install(open)?;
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
        self.install(open)
    }

    fn install(&mut self, open: Frame) -> Result<Vec<TerminalUpdate>> {
        self.agent_status = open.agent_status.as_deref().and_then(reported_status);
        self.panes = open.panes.clone().filter(togle_session::PaneOffer::valid);
        self.lease = open.lease.clone();
        self.next = 0;
        self.sequence = 0;
        self.yolo = open.yolo;
        self.live = open.live.then(|| Live::new(&open));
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

    /// Sends the keys at once and does not wait for the host. `follow` fails
    /// with `TerminalInUse` if the host turned them away.
    pub fn type_keys(&mut self, words: &str) -> Result<()> {
        let live = self.live.as_mut().context(REOPEN)?;
        ensure!(!words.contains('\0'), "Invalid terminal input");
        ensure!(
            live.terminal.type_keys(words),
            "Wait for the terminal to take the previous keys"
        );
        self.say()
    }

    /// Says what is due, as long as the relay takes it.
    fn say(&mut self) -> Result<()> {
        let Some(live) = &mut self.live else {
            return Ok(());
        };
        let keeps = self.visible && self.yolo.is_some_and(|yolo| yolo.controlled);
        live.terminal.keep_yolo(keeps);
        while self.reader.room_in(SPARE + 1).is_zero()
            && let Some(next) = live.terminal.due(Instant::now())?
        {
            self.reader.post(&json!({"kind": "terminal-request",
                "id": next.id, "at": now()?, "request": next.request}))?;
        }
        Ok(())
    }

    /// Waits for new screens, but not longer than `limit`. Comes back early
    /// when someone calls with the `waker`.
    pub fn follow(&mut self, limit: Duration) -> Result<Vec<TerminalUpdate>> {
        let live = self.live.as_mut().context(REOPEN)?;
        let mut updates = std::mem::take(&mut live.ready);
        let heard = self.wait_for(limit, &mut updates);
        if let (Err(error), Some(live)) = (heard, &mut self.live) {
            // The view can go on. It shows these with the next turn.
            live.ready = updates;
            return Err(error);
        }
        Ok(updates)
    }

    fn wait_for(&mut self, limit: Duration, updates: &mut Vec<TerminalUpdate>) -> Result<()> {
        let status = self.agent_status;
        let end = Instant::now() + limit;
        self.say()?;
        self.catch_up(updates)?;
        if let Some(live) = &mut self.live
            && std::mem::take(&mut live.refused)
        {
            return Err(TerminalInUse.into());
        }
        while updates.is_empty() && self.agent_status == status {
            let now = Instant::now();
            let live = self.live.as_ref().context(REOPEN)?;
            live.terminal.check(now)?;
            let due = live.terminal.wait(now).max(self.reader.room_in(SPARE + 1));
            let left = end.saturating_duration_since(now);
            match self.reader.listen(left.min(due))? {
                Some(note) => self.hear(&note, updates)?,
                None if due < left && now + due <= Instant::now() => self.say()?,
                None => break,
            }
        }
        // All that is here already belongs to the same picture.
        while let Some(note) = self.reader.listen(Duration::ZERO)? {
            self.hear(&note, updates)?;
        }
        self.say()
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
                size: None,
                reset: false,
                place: None,
                above: None,
                taken: frame.taken,
            });
        }
        Ok(())
    }

    /// What a frame says beside its screen.
    fn beside(&mut self, frame: &Frame) {
        self.observe_status(frame);
        self.yolo = frame.yolo;
        let notice = frame.input_notice.as_ref();
        let notice = notice.map(|text| text.chars().take(180).collect());
        if notice.is_some() || self.live.is_none() {
            self.input_notice = notice;
        }
        let offer = frame.panes.clone();
        self.panes = offer.filter(togle_session::PaneOffer::valid);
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

    fn observe_status(&mut self, frame: &Frame) {
        if frame.next >= self.next
            && let Some(status) = frame.agent_status.as_deref().and_then(reported_status)
        {
            self.agent_status = Some(status);
        }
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

    pub fn set_yolo(
        &mut self,
        enabled: bool,
        reviewed: TerminalYolo,
    ) -> Result<Vec<TerminalUpdate>> {
        ensure!(
            self.visible && self.yolo == Some(reviewed),
            "Review the current YOLO setting first"
        );
        ensure!(
            reviewed.controlled || !reviewed.enabled(),
            "YOLO is controlled by a different window"
        );
        self.request(json!({"op":"yolo", "lease":self.lease, "from":self.next,
            "enabled":enabled, "version":reviewed.state.version}))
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
        self.observe_status(&frame);
        self.yolo = frame.yolo;
        self.panes = frame.panes.clone().filter(togle_session::PaneOffer::valid);
        let (size, bytes) = reset_frame(&frame)?;
        Ok((
            TerminalUpdate {
                bytes,
                size,
                reset: true,
                place: frame.place(),
                above: frame.above(),
                taken: None,
            },
            actual,
        ))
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
        "screenCompression": true, "live": true});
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
            let frame = serde_json::from_value(note["frame"].clone())
                .context("Invalid terminal response")?;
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
    fn a_screen_says_where_it_stands_and_who_takes_the_wheel() {
        let sent = frame(json!({"scrolled": 900, "kept": 400, "wheel": "mouse"}));
        let place = TerminalPlace {
            scrolled: 900,
            kept: 400,
            back: 30,
            wheel: Wheel::Mouse,
        };
        assert_eq!(sent.place(), Some(place));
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

    use crate::reader::tests::{Computer, paired};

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
        let (reader, mut computer) = paired();
        std::thread::spawn(move || {
            let asked = computer.hears();
            assert_eq!(asked["request"]["op"], "open");
            assert_eq!(asked["request"]["live"], true);
            // The last screen of an earlier terminal is on its way.
            computer.says(json!({"kind": "terminal-output", "lease": "gone", "error": "Gone"}));
            answers(
                &mut computer,
                &asked,
                json!({"frame": shows(1, "$ ", json!({}))}),
            );
            host(&mut computer);
            // The phone lets go first.
            while computer.listens() {}
        });
        let (stream, updates) = TerminalStream::open(reader, "7", None, 80, 24).unwrap();
        assert!(stream.is_live());
        assert_eq!(updates[0].bytes, b"$ ");
        stream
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
    fn a_denial_during_a_chat_read_still_closes_the_terminal() {
        let mut stream = open(|computer| {
            assert_eq!(computer.hears()["kind"], "want");
            computer.says(json!({"kind":"terminal-output","lease":LEASE,
                "code":"no-access","error":"Terminal access is unavailable."}));
        });
        let blocked = stream.with_connection(|reader| reader.tasks().ok());
        assert!(
            blocked
                .err()
                .is_some_and(|err| err.is::<NoTerminalAccess>())
        );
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
        stream.install(status(1, "failed")).unwrap();
        assert_eq!(stream.agent_status(), Some(AgentStatus::Failed));
        stream.install(status(1, "future-state")).unwrap();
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
