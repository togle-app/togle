//! Messages that wait for the agent, and the key that ends its turn.
//! Togle keeps a message while the CLI asks something or can't take words.
//! What waits goes in as one message once it can.
use super::{messages::Changed, prompt::Prompt, turns::OVER, *};
use crate::chat_history::display;
use std::time::{Duration, Instant};
use togle_session::{FromDevice, ImageAttachment, PairedQueue, QueueState, Taken, TurnControl};

/// The most messages that wait for one agent.
pub(super) const MOST: usize = PairedQueue::MOST;
/// An agent can show an empty prompt for a moment between two steps.
const SETTLE: Duration = Duration::from_millis(1500);
/// Two Escapes close together open another menu in the CLI.
const APART: Duration = Duration::from_secs(2);
/// How long a turn may take to end after the key was pressed.
const STOPS: Duration = Duration::from_secs(8);
/// What goes into the CLI at once. The paste itself allows a little more, for
/// the paths of the pictures.
const WORDS: usize = 12_000;
const PICTURES: usize = 4;

/// Names the messages that can't go in now. An error says that nobody can tell.
pub(crate) type Senders = Box<dyn Fn(&[&QueuedMessage]) -> Result<Refused> + Send + Sync>;

/// The messages that stay here, by their numbers.
#[derive(Default)]
pub(crate) struct Refused {
    /// Their device has no access any more.
    pub ended: Vec<u64>,
    /// Their device is in the group of another Togle service.
    pub apart: Vec<u64>,
}

impl Refused {
    fn is_empty(&self) -> bool {
        self.ended.is_empty() && self.apart.is_empty()
    }
}

const RESTS: &str = "Nothing is running in this session.";
const UNCHECKED: &str = "Togle can’t check now whether the device that wrote this still has access. The message goes in after that check.";
const DRAFT: &str = "Waiting for the draft to be sent or cleared.";
const EDITOR: &str = "Waiting for a confirmed empty terminal prompt. Open Terminal or call check_messages in the receiving session.";
const OTHER_TURN: &str = "Waiting for the current turn to finish.";
const QUESTION: &str = "Waiting for a question or approval to be resolved.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pause {
    Stopped,
    Restored,
    #[cfg(feature = "geni-api")]
    PendingMail,
    Failed,
}

impl Pause {
    fn reason(self) -> &'static str {
        match self {
            Self::Stopped => "The turn was stopped. Resume the queue in the receiving session.",
            Self::Restored => {
                "Earlier input was restored. Review the queue in the receiving session."
            }
            #[cfg(feature = "geni-api")]
            Self::PendingMail => {
                "Verifying a restored reminder. Call check_messages in the receiving session."
            }
            Self::Failed => "Delivery failed. Check the queue in the receiving session.",
        }
    }
}

/// A saved reminder carries no task. Never rearm a person's words, a legacy
/// message, an unconfirmed write or an attachment after a restart.
#[cfg(feature = "geni-api")]
pub(super) fn reminder(row: &QueuedMessage) -> bool {
    row.waits() && row.agent_reminder() && row.sender.is_some() && row.images.is_empty()
}

#[derive(Default)]
pub(super) struct Hold {
    /// Since when the CLI could take what waits.
    since: Option<Instant>,
    /// Limit fresh renderer reads when a quiet terminal has stopped drawing.
    last_probe: Option<Instant>,
    /// When the key that ends a turn was last pressed.
    stopped: Option<Instant>,
    /// How often it was pressed from Chat.
    pub(super) stops: u64,
    /// The turn it was pressed for still runs.
    stopping: bool,
    /// Why the keyboard queue needs a person.
    pause: Option<Pause>,
    /// A Chat stop can precede the first incoming message.
    stopped_at_entry: Option<u64>,
    note: Option<String>,
    /// This message goes in first and alone. It interrupted the agent.
    first: Option<u64>,
    /// The agent was stopped for what waits. It goes in at the next prompt.
    urgent: bool,
    /// How often a person had pressed Escape or Ctrl+C in the terminal.
    interrupts: u64,
}

impl Hold {
    #[cfg(feature = "geni-api")]
    pub(super) fn collected(&mut self, empty: bool) {
        self.since = None;
        // Collection retires only the reminder. Never release a restored
        // batch, but don't leave a failed reminder's hold on an empty queue.
        if empty && self.pause != Some(Pause::Stopped) {
            self.pause = None;
            self.note = None;
        }
    }

    /// Wait for the mailbox to verify a single unsent reminder by its ID.
    /// Earlier work and mixed queues still require the person's decision.
    pub(super) fn kept(archive: &Archive) -> Self {
        let mut waiting = archive.queue.iter().filter(|row| row.waits());
        let pause = match waiting.next() {
            None => None,
            #[cfg(feature = "geni-api")]
            Some(row) if reminder(row) && waiting.next().is_none() => Some(Pause::PendingMail),
            _ => Some(Pause::Restored),
        };
        Self {
            pause,
            ..Self::default()
        }
    }

    /// New words from a person let the queue go on.
    pub(super) fn resume(&mut self, interrupts: u64) {
        self.pause = None;
        self.stopped_at_entry = None;
        self.note = None;
        self.interrupts = interrupts;
    }

    /// A person ended the last turn, so only a person starts the next one.
    #[cfg_attr(
        not(any(feature = "geni-api", feature = "reach-setup")),
        allow(dead_code)
    )]
    pub(super) fn wait_for_person(&mut self, entry: u64) {
        // Stop cannot turn a failed or unverified restored batch into
        // something that can continue after a terminal message.
        self.pause.get_or_insert(Pause::Stopped);
        self.stopped_at_entry.get_or_insert(entry);
    }

    pub(super) fn stopped_here(&self, port: &AgentPort) -> bool {
        self.pause == Some(Pause::Stopped)
            || self
                .stopped_at_entry
                .is_some_and(|at| port.continued_after(at).is_none())
            || port.stopped_since(self.interrupts)
    }

    pub(super) fn paused(&self) -> bool {
        self.pause.is_some()
    }

    pub(super) fn go_first(&mut self, message: u64) {
        self.first = Some(message);
        self.urgent = true;
    }

    pub(super) fn fail(&mut self, error: &anyhow::Error) {
        self.pause = Some(Pause::Failed);
        self.urgent = false;
        self.note = Some(error.to_string());
    }

    pub(super) fn turn_ended(&mut self) {
        self.stopping = false;
    }

    fn pressed(&self, within: Duration) -> bool {
        self.stopped.is_some_and(|at| at.elapsed() < within)
    }

    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        for at in [&mut self.since, &mut self.stopped, &mut self.last_probe] {
            *at = at.and_then(|at| at.checked_sub(by));
        }
    }
}

impl State {
    /// A person's own new terminal message, like a new Chat message, ends
    /// a Stop for the mailbox. No other pause or saved user input is released.
    /// The original prompt, turn, access and settling checks still apply.
    pub(super) fn terminal_message(&mut self, port: &AgentPort) {
        if matches!(self.hold.pause, None | Some(Pause::Stopped))
            && let Some(ack) = port.continued_after(self.hold.stopped_at_entry.unwrap_or(0))
            && (self.hold.stopped_at_entry.is_some() || ack != self.hold.interrupts)
            && self.waiting().all(QueuedMessage::by_session)
        {
            self.hold.resume(ack);
            self.hold.since = None;
        }
    }

    pub(super) fn waiting(&self) -> impl Iterator<Item = &QueuedMessage> {
        self.archive.queue.iter().filter(|row| row.waits())
    }

    /// What can still go in, also after the group of its device is back.
    fn unsent(&self) -> impl Iterator<Item = &QueuedMessage> {
        let rows = self.archive.queue.iter();
        rows.filter(|row| row.waits() || row.apart)
    }

    fn asked_by_devices(&self) -> bool {
        self.unsent().any(|row| row.asked_by().next().is_some())
    }

    /// Whether a turn runs that a person can stop. A sign-in or a trust
    /// question before the first turn is not one.
    pub(super) fn busy(&self) -> bool {
        self.turns.active()
            && (matches!(self.status, Prompt::Working | Prompt::Waiting) || self.requests.asks())
    }

    /// Whether the CLI takes words now, at its prompt or while it works.
    fn listens(&self) -> bool {
        self.status == Prompt::Ready || self.status == Prompt::Working && self.open
    }

    /// An agent may read mail with its tools during a turn. The host only
    /// types on its behalf at an empty prompt, never as a steering message.
    /// The status badge alone is not evidence of an empty editor.
    pub(super) fn partner_block(&self) -> Option<&'static str> {
        #[cfg(feature = "geni-api")]
        if self
            .waiting()
            .any(|row| Some(row.id) == self.unverified_reminder)
        {
            return Some(Pause::PendingMail.reason());
        }
        if self
            .waiting()
            .next()
            .is_some_and(QueuedMessage::agent_reminder)
        {
            return Some("Waiting for check_messages. Nothing will be typed.");
        }
        let draft = &self.archive.draft;
        if self.requests.asks() || self.screen == Prompt::Waiting || self.status == Prompt::Waiting
        {
            Some(QUESTION)
        } else if !draft.text.is_empty()
            || draft.quote.is_some()
            || !draft.images.is_empty()
            || self.screen == Prompt::Typed
        {
            Some(DRAFT)
        } else if self.status == Prompt::Working
            || self.screen == Prompt::Working
            || self.last_sent.is_some() && self.last_sent == self.observed
        {
            Some(OTHER_TURN)
        } else if self.screen != Prompt::Ready
            || self.status != Prompt::Ready
            || self.unread.is_some()
            || !(self.open || self.plain)
        {
            Some(EDITOR)
        } else {
            None
        }
    }

    fn queue_note(&self) -> Option<String> {
        self.hold.note.clone().or_else(|| {
            self.waiting().next().filter(|row| row.by_session())?;
            if let Some(pause) = self.hold.pause {
                Some(pause.reason().into())
            } else {
                self.partner_block().map(str::to_owned)
            }
        })
    }

    /// Whether the CLI would take this message now.
    pub(super) fn takes(&self, text: &str, images: &[ImageAttachment]) -> bool {
        self.listens()
            && (self.status == Prompt::Ready
                // Pictures need the prompt. A letter or two could answer a
                // question that comes up at the same moment.
                || images.is_empty() && text.trim().chars().count() > 2)
    }

    pub(super) fn show_queue(&self, chat: &mut Chat) {
        let open = !chat.disconnected;
        chat.can_interrupt = open && self.busy();
        let runs = chat.working || chat.asks.is_some();
        let taken = self.archive.progress.queued().iter().filter(|_| runs);
        chat.queue = QueueState {
            accepts: open && self.waiting().count() < MOST,
            holds: open && !self.listens(),
            stopping: chat.can_interrupt && self.hold.stopping && self.hold.pressed(STOPS),
            paused: self.hold.paused(),
            note: self.queue_note(),
            taken: taken
                .map(|row| Taken {
                    text: display::taken(&row.text),
                    at: row.at,
                })
                .collect(),
            turn: self.turns.name(),
        };
    }

    /// The messages that go in together. People go first, then one agent
    /// at a time. Preserve order within each group.
    fn batch(&self) -> Vec<&QueuedMessage> {
        if let Some(first) = self.hold.first
            && let Some(row) = self.waiting().find(|row| row.id == first)
        {
            return vec![row];
        }
        let (mut words, mut pictures) = (0, 0);
        let alone = self.waiting().next().is_some_and(QueuedMessage::by_session);
        self.waiting()
            .enumerate()
            .take_while(|(index, row)| {
                words += row.text.len() + 2;
                pictures += row.images.len();
                let joins = !alone && !row.by_session();
                *index == 0 || joins && words <= WORDS && pictures <= PICTURES
            })
            .map(|(_, row)| row)
            .collect()
    }

    #[cfg(feature = "reach-setup")]
    fn revision(&self) -> String {
        use base64::Engine;
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        for row in self.waiting() {
            hash.update(row.id.to_be_bytes());
            hash.update((row.text.len() as u64).to_be_bytes());
            hash.update(&row.text);
        }
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hash.finalize())
    }

    /// Whether what waits can go in now. After a stop it waits for the prompt.
    pub(super) fn takes_batch(&self) -> bool {
        self.listens()
            && (self.status == Prompt::Ready || !self.hold.urgent)
            && match self.batch()[..] {
                [] => false,
                [only] if only.by_session() => self.partner_block().is_none(),
                [only] => self.takes(&only.text, &only.images),
                ref rows => {
                    self.status == Prompt::Ready || rows.iter().all(|row| row.images.is_empty())
                }
            }
    }
}

impl Journal {
    /// The host looks once a second. What waits goes in when the CLI has
    /// taken words for a moment. Its editor needs time for that, so the
    /// caller sends it without the session table.
    #[must_use = "someone has to release it"]
    pub(crate) fn advance(&self) -> Option<super::Outgoing> {
        if self.port.ended()
            && let Some(tools) = self.tools.get()
        {
            tools.clear();
        }
        let queued = {
            let mut state = self.state.try_lock().ok()?;
            if !self.due(&mut state) && !self.probe_partner(&mut state) {
                return None;
            }
            state.batch().first()?.id
        };
        let mut outgoing = self.outgoing().ok()?;
        outgoing.queued = Some(queued);
        Some(outgoing)
    }

    /// The last picture before an idle terminal went quiet can be a partial
    /// draw. Refresh it on the release worker, even with no attached viewer.
    /// A successful read still has to pass the full settling interval.
    fn probe_partner(&self, state: &mut State) -> bool {
        if self.port.ended()
            || state.hold.paused()
            || !state
                .waiting()
                .next()
                .is_some_and(QueuedMessage::by_session)
            || state.partner_block() != Some(EDITOR)
            || state.hold.last_probe.is_some_and(|at| at.elapsed() < APART)
        {
            return false;
        }
        state.hold.last_probe = Some(Instant::now());
        true
    }

    /// Reservations leave the session table before they type. Check the
    /// same message is due on the current screen, including any intervening
    /// Stop, draft, cancellation, pickup through the tool, or new user input.
    pub(super) fn release_due(&self, state: &mut State, queued: Option<u64>) {
        if queued.is_none() || queued != state.batch().first().map(|row| row.id) {
            state.hold.since = None;
            return;
        }
        if state
            .waiting()
            .next()
            .is_some_and(QueuedMessage::by_session)
        {
            // A snapshot read for display can be stale even if no more
            // terminal bytes followed it. Inspect this revision ourselves.
            state.observed = None;
        }
        if self.due(state) {
            // A failure stays with the queue, where the person sees it.
            let _ = self.release(state);
        }
    }

    pub(super) fn interrupted(&self, state: &State) -> bool {
        self.port.interrupts() != state.hold.interrupts
    }

    /// The mailbox just confirmed this exact wake still belongs to this
    /// session and has not been delivered or revoked. The normal prompt,
    /// access and interruption checks still apply before any input.
    #[cfg(feature = "geni-api")]
    pub(crate) fn confirm_reminder(&self, origin: &PairedReply, sender: &togle_session::team::Key) {
        let Ok(mut state) = self.state.try_lock() else {
            return;
        };
        if self.port.ended()
            || !(state.hold.pause == Some(Pause::PendingMail)
                || state.hold.pause.is_none() && state.unverified_reminder.is_some())
        {
            return;
        }
        if self.interrupted(&state) || state.was_stopped(&self.port) {
            state.hold.wait_for_person(self.port.entered());
            return;
        }
        {
            let mut waiting = state.waiting();
            let Some(row) = waiting.next() else {
                return;
            };
            if waiting.next().is_some()
                || !reminder(row)
                || row.sender.as_ref().is_none_or(|from| &from.key != sender)
                || row.paired_reply.as_ref() != Some(origin)
                || !self.have_access(std::slice::from_ref(row))
            {
                return;
            }
        }
        state.unverified_reminder = None;
        state.hold.pause = None;
        state.hold.since = None;
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn wait_reason(&self, origin: &PairedReply) -> Option<&'static str> {
        let Ok(state) = self.state.try_lock() else {
            return Some("The session is handling another message.");
        };
        let row = state
            .archive
            .queue
            .iter()
            .find(|row| row.paired_reply.as_ref() == Some(origin))?;
        if row.apart {
            return Some("Waiting for the sending device group.");
        }
        if !row.waits() {
            return None;
        }
        if self.port.ended() {
            return Some("The session is stopped.");
        }
        if let Some(pause) = state.hold.pause {
            return Some(pause.reason());
        }
        if self.interrupted(&state) {
            return Some(Pause::Stopped.reason());
        }
        if state.hold.note.is_some() {
            return Some("Waiting for a delivery check.");
        }
        if state.batch().first().is_none_or(|first| first.id != row.id) {
            return Some("Waiting behind an earlier message.");
        }
        Some(
            state
                .partner_block()
                .unwrap_or("Waiting for the prompt to settle."),
        )
    }

    fn due(&self, state: &mut State) -> bool {
        self.settle_queue(state);
        state.terminal_message(&self.port);
        // Someone may have answered it in the terminal.
        let asks = state.requests.asks() || state.requests.yolo().enabled;
        if asks && !self.port.ended() {
            state.status(&self.port);
        }
        if self.port.ended() || state.hold.paused() || state.waiting().next().is_none() {
            state.hold.since = None;
            return false;
        }
        // Someone who stops the agent in the terminal also stops the queue.
        // It would start the agent again.
        if self.interrupted(state) {
            state.hold.wait_for_person(self.port.entered());
            state.hold.since = None;
            return false;
        }
        state.status(&self.port);
        if !state.takes_batch() {
            state.hold.since = None;
            if state.hold.urgent && !state.hold.pressed(STOPS) {
                state.hold.fail(&anyhow::anyhow!(
                    "The agent has not stopped yet. Press Stop, then send it."
                ));
            }
            return false;
        }
        let since = *state.hold.since.get_or_insert_with(Instant::now);
        state.hold.urgent || since.elapsed() >= SETTLE
    }

    /// Why something still waits, for the message of a failed test.
    #[cfg(test)]
    pub(crate) fn why_it_waits(&self) -> String {
        let mut state = self.state.lock().unwrap();
        let (revision, status) = state.status(&self.port);
        let frame = self.port.frame(revision);
        let editing = frame.as_ref().map(|(_, editing)| *editing);
        let lines = frame.map(|(frame, _)| super::prompt::rows(&frame));
        let mut lines: Vec<String> = lines.unwrap_or_default();
        lines.retain(|line| !line.trim().is_empty());
        let last = lines.split_off(lines.len().saturating_sub(4));
        let last: Vec<_> = last.iter().map(|line| line.trim_end()).collect();
        format!(
            "{status:?}, screen {:?}, editing {editing:?}, paused {}, note {:?}, \
             keys {} and {}, observed {:?} of {revision}, sent {:?}, {last:?}",
            state.screen,
            state.hold.paused(),
            state.hold.note,
            state.hold.interrupts,
            self.port.interrupts(),
            state.observed,
            state.last_sent,
        )
    }

    /// An agent that waits at its prompt has nothing left in its own queue,
    /// even if its record never said what became of it.
    fn settle_queue(&self, state: &mut State) {
        if state.archive.progress.queued().is_empty() || self.port.ended() {
            return;
        }
        state.status(&self.port);
        if state.idle.is_some_and(|since| since.elapsed() >= SETTLE) {
            let mut next = state.archive.clone();
            next.progress.forget_queue();
            let _ = state.replace(next);
        }
    }

    /// What a paired device wrote asks this before it goes in.
    pub(crate) fn asks_first(&self, senders: Senders) {
        let _ = self.senders.set(senders);
    }

    /// Keeps back what a device wrote that has no access any more. An agent
    /// that takes something in is asked again later.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn check_senders(&self) {
        if let Ok(mut state) = self.state.try_lock() {
            // The check before the message goes in is the one that counts.
            let _ = self.withhold(&mut state);
        }
    }

    fn withhold(&self, state: &mut State) -> Result<()> {
        if !state.asked_by_devices() {
            return Ok(());
        }
        let senders = self.senders.get().context(UNCHECKED)?;
        let refused = {
            let rows: Vec<_> = state.unsent().collect();
            senders(&rows).context(UNCHECKED)?
        };
        let ends = |row: &QueuedMessage| refused.ended.contains(&row.id);
        let apart = |row: &QueuedMessage| refused.apart.contains(&row.id);
        if state
            .unsent()
            .any(|row| ends(row) || apart(row) != row.apart)
        {
            let mut next = state.archive.clone();
            let mut back = false;
            for row in &mut next.queue {
                back |= row.apart && !ends(row) && !apart(row);
                row.withheld |= ends(row);
                row.apart = apart(row);
            }
            state.replace(next)?;
            // The host started again since then, so a person sends it.
            if back {
                state.hold.pause.get_or_insert(Pause::Restored);
            }
            if state.waiting().next().is_none() {
                state.hold = Hold {
                    stopped: state.hold.stopped,
                    stopped_at_entry: state.hold.stopped_at_entry,
                    interrupts: state.hold.interrupts,
                    stops: state.hold.stops,
                    stopping: state.hold.stopping,
                    ..Hold::default()
                };
            }
        }
        Ok(())
    }

    /// Whether the devices and sessions behind these messages have their
    /// access now. While nobody can tell, the messages wait.
    pub(super) fn have_access(&self, rows: &[QueuedMessage]) -> bool {
        #[cfg(feature = "geni-api")]
        {
            let mut origins = rows.iter().filter_map(|row| row.paired_reply.as_ref());
            if origins.any(|origin| self.keeps_back(origin)) {
                return false;
            }
        }
        rows.iter().all(|row| row.asked_by().next().is_none())
            || self.senders.get().is_some_and(|senders| {
                let rows: Vec<_> = rows.iter().collect();
                senders(&rows).is_ok_and(|refused: Refused| refused.is_empty())
            })
    }

    /// A person or a device with access goes on with these words of a device
    /// that lost it.
    pub(crate) fn hand_on(&self, text: &str, devices: &[FromDevice]) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let mut next = state.archive.clone();
        let mut changed = false;
        for row in &mut next.queue {
            let own = row.state == Delivery::Queued && row.paired_reply.is_none();
            if own && row.text.trim() == text && row.devices != devices {
                row.devices = devices.to_vec();
                row.withheld = false;
                row.apart = false;
                changed = true;
            }
        }
        if changed {
            state.replace(next)?;
        }
        Ok(())
    }

    pub(super) fn release(&self, state: &mut State) -> Result<()> {
        if let Err(error) = self.withhold(state) {
            state.hold.note = Some(error.to_string());
            return Err(error);
        }
        if state.waiting().next().is_none() {
            return Ok(());
        }
        let batch = state.batch();
        let partner = batch.first().is_some_and(|row| row.by_session());
        let rows: Vec<_> = batch.iter().map(|row| row.id).collect();
        let from = state.archive.clone();
        let join = !partner && !state.hold.urgent;
        let result = self.deliver(state, &from, &rows, join, None);
        match &result {
            Ok(()) => {
                state.hold = Hold {
                    stopped: state.hold.stopped,
                    stops: state.hold.stops,
                    // An Escape after delivery belongs to the new turn.
                    interrupts: state.hold.interrupts,
                    ..Hold::default()
                }
            }
            Err(error) => {
                // An ambiguous partner write remains Unconfirmed on disk.
                // It cannot be automatically replayed or collected a second
                // time with check_messages.
                state.hold.since = None;
                if partner && error.is::<messages::Typed>() {
                    // A failed reminder must not prevent the recipient
                    // from explicitly collecting mail through its tool.
                    state.hold.urgent = false;
                    return result;
                }
                state.replace(from)?;
                // The screen changed first and nothing was typed. Look again.
                if !error.is::<Changed>() {
                    state.hold.fail(error);
                }
            }
        }
        result
    }

    /// Stops the turn, or changes what waits. Returns the draft if a message
    /// went back into it.
    pub fn control(&self, control: TurnControl) -> Result<Option<Draft>> {
        self.apply(&mut self.state.lock().unwrap(), control)
    }

    pub(super) fn apply(&self, state: &mut State, control: TurnControl) -> Result<Option<Draft>> {
        state.status(&self.port);
        self.carry_out(state, control)
    }

    fn carry_out(&self, state: &mut State, control: TurnControl) -> Result<Option<Draft>> {
        match control {
            TurnControl::Stop => {
                self.stop(state)?;
                // Otherwise the queue would start the agent again.
                let waits = state.waiting().next().is_some();
                if waits {
                    state.hold.pause.get_or_insert(Pause::Stopped);
                }
                state.hold.stopped_at_entry = Some(self.port.entered());
                state.hold.urgent = false;
                state.hold.note = None;
            }
            TurnControl::StopAndSend | TurnControl::Send => {
                ensure!(
                    state.waiting().next().is_some(),
                    "Nothing is waiting to be sent."
                );
                ensure!(
                    !state.batch().iter().any(|row| row.agent_reminder()),
                    "Agent mail waits for check_messages."
                );
                if control == TurnControl::StopAndSend && state.status != Prompt::Ready {
                    self.stop(state)?;
                    state.hold.resume(self.port.interrupts());
                    state.hold.urgent = true;
                } else {
                    ensure!(
                        state.takes_batch() && !self.port.ended(),
                        "The agent can’t take it yet. It goes in when the agent finishes."
                    );
                    state.hold.resume(self.port.interrupts());
                    self.release(state)?;
                }
            }
            TurnControl::Remove { message } => {
                let mut next = state.archive.clone();
                next.queue
                    .retain(|row| row.id != message || row.state != Delivery::Queued);
                ensure!(
                    next.queue.len() < state.archive.queue.len(),
                    "That message is no longer waiting."
                );
                state.replace(next)?;
            }
            TurnControl::RemoveAll => {
                let mut next = state.archive.clone();
                next.queue.retain(|row| !row.waits());
                state.replace(next)?;
            }
            TurnControl::Edit { message } => {
                let next = edited(&state.archive, message)?;
                state.replace(next)?;
            }
        }
        if state.waiting().next().is_none() {
            state.hold = Hold {
                stopped: state.hold.stopped,
                stopped_at_entry: state.hold.stopped_at_entry,
                interrupts: state.hold.interrupts,
                stopping: state.hold.stopping,
                ..Hold::default()
            };
        }
        Ok(matches!(control, TurnControl::Edit { .. }).then(|| state.archive.draft.clone()))
    }

    /// Presses the CLI's own key for ending a turn, once, and only on a screen
    /// that shows the turn. The same key would quit or clear an idle CLI.
    pub(super) fn stop(&self, state: &mut State) -> Result<()> {
        state.requests.end_yolo();
        if state.hold.pressed(APART) {
            return Ok(());
        }
        let provider = self
            .session
            .cli
            .as_ref()
            .context("No agent is attached")?
            .provider;
        let key: &[u8] = match provider {
            Provider::Claude | Provider::Codex | Provider::Antigravity => b"\x1b",
            Provider::Hermes | Provider::Grok => b"\x03",
        };
        // A working CLI redraws all the time. Look and press until the press
        // follows the very screen that was read.
        let start = Instant::now();
        let turn = state.turns.name().filter(|_| state.turns.active());
        loop {
            ensure!(!self.port.ended(), "This session ended.");
            let revision = state.status(&self.port).0;
            if state.observed == Some(revision) {
                ensure!(state.busy(), RESTS);
                // Another turn can begin while this looks.
                ensure!(turn.is_none() || state.turns.name() == turn, OVER);
                if self.port.paste_if_current(revision, key.to_vec())? {
                    state.hold.stopped = Some(Instant::now());
                    state.hold.stops += 1;
                    state.hold.stopping = true;
                    return Ok(());
                }
            }
            ensure!(
                start.elapsed() < Duration::from_secs(1),
                "The terminal is busy. Open Terminal to stop the agent."
            );
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

/// The queue as a paired device sees and changes it.
#[cfg(feature = "reach-setup")]
impl Journal {
    pub(crate) fn paired_queue(&self) -> Option<PairedQueue> {
        let mut state = self.state.lock().unwrap();
        state.status(&self.port);
        let messages: Vec<_> = state.waiting().map(|row| row.text.clone()).collect();
        (!messages.is_empty() && !self.port.ended()).then(|| PairedQueue {
            revision: state.revision(),
            can_send: state.takes_batch(),
            note: state.queue_note(),
            messages,
        })
    }

    /// Ends the turn that a person saw on another device, and no later one.
    /// `asked` is when that device sent the request.
    pub(crate) fn stop_turn(&self, turn: Option<&str>, asked: u64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        state.status(&self.port);
        if state.turns.active() {
            state.turns.meant(turn, asked)?;
            self.carry_out(&mut state, TurnControl::Stop)?;
        } else {
            state.requests.end_yolo();
            // A second press can come after the first one ended the turn.
            ensure!(state.hold.pressed(APART), RESTS);
        }
        Ok(())
    }

    /// Sends what waits, or removes the message at `index`. The device names
    /// the list it saw.
    pub(crate) fn change_paired_queue(&self, revision: &str, index: Option<usize>) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        ensure!(
            state.waiting().next().is_some() && state.revision() == revision,
            "The queue changed. Check it and try again."
        );
        let control = match index {
            None => TurnControl::Send,
            Some(index) => TurnControl::Remove {
                message: state
                    .waiting()
                    .nth(index)
                    .context("That message is no longer queued.")?
                    .id,
            },
        };
        self.apply(&mut state, control).map(|_| ())
    }
}

/// Puts a message that waits back into the empty draft, to change it.
fn edited(archive: &Archive, message: u64) -> Result<Archive> {
    let mut next = archive.clone();
    ensure!(
        next.draft.text.trim().is_empty()
            && next.draft.quote.is_none()
            && next.draft.images.is_empty(),
        "Send or clear your draft first."
    );
    let index = next
        .queue
        .iter()
        .position(|row| row.id == message && row.state == Delivery::Queued)
        .context("That message is no longer waiting.")?;
    let row = next.queue.remove(index);
    ensure!(
        !row.by_session(),
        "Agent messages can’t be moved into your draft."
    );
    let (quote, text) = match togle_session::quote::split_quote(&row.text) {
        Some((quote, text)) => (
            togle_session::Quote::from_visible_text(quote),
            text.to_owned(),
        ),
        None => (None, row.text),
    };
    next.draft = Draft {
        text,
        quote,
        version: next
            .draft
            .version
            .checked_add(1)
            .context("Draft version overflow")?,
        images: row.images,
    };
    Ok(next)
}

#[cfg(test)]
mod live;
#[cfg(test)]
mod tests;
