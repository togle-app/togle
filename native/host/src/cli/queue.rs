//! Messages that wait for the agent, and the key that ends its turn.
//! Togle keeps a message while the CLI asks something or can't take words.
//! What waits goes in as one message once it can.
use super::{messages::Changed, prompt::Prompt, *};
use crate::chat_history::display;
use std::time::{Duration, Instant};
use togle_session::{ImageAttachment, PairedQueue, QueueState, Taken, TurnControl};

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

#[derive(Default)]
pub(super) struct Hold {
    /// Since when the CLI could take what waits.
    since: Option<Instant>,
    /// When the key that ends a turn was last pressed.
    stopped: Option<Instant>,
    /// How often it was pressed from Chat.
    pub(super) stops: u64,
    /// The turn it was pressed for still runs.
    stopping: bool,
    /// A person decides when it goes in: the turn was stopped, or it failed.
    paused: bool,
    note: Option<String>,
    /// This message goes in first and alone. It interrupted the agent.
    first: Option<u64>,
    /// The agent was stopped for what waits. It goes in at the next prompt.
    urgent: bool,
    /// How often a person had pressed Escape or Ctrl+C in the terminal.
    interrupts: u64,
}

impl Hold {
    /// What a restarted host finds in the queue waits for a person.
    pub(super) fn kept(archive: &Archive) -> Self {
        Self {
            paused: archive
                .queue
                .iter()
                .any(|row| row.state == Delivery::Queued),
            ..Self::default()
        }
    }

    /// New words from a person let the queue go on.
    pub(super) fn resume(&mut self, interrupts: u64) {
        self.paused = false;
        self.note = None;
        self.interrupts = interrupts;
    }

    pub(super) fn go_first(&mut self, message: u64) {
        self.first = Some(message);
        self.urgent = true;
    }

    pub(super) fn fail(&mut self, error: &anyhow::Error) {
        self.paused = true;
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
        for at in [&mut self.since, &mut self.stopped] {
            *at = at.and_then(|at| at.checked_sub(by));
        }
    }
}

impl State {
    pub(super) fn waiting(&self) -> impl Iterator<Item = &QueuedMessage> {
        self.archive
            .queue
            .iter()
            .filter(|row| row.state == Delivery::Queued)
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
            paused: self.hold.paused,
            note: self.hold.note.clone(),
            taken: taken
                .map(|row| Taken {
                    text: display::taken(&row.text),
                    at: row.at,
                })
                .collect(),
        };
    }

    /// The messages that go in together, oldest first.
    fn batch(&self) -> Vec<&QueuedMessage> {
        if let Some(first) = self.hold.first
            && let Some(row) = self.waiting().find(|row| row.id == first)
        {
            return vec![row];
        }
        let (mut words, mut pictures) = (0, 0);
        self.waiting()
            .enumerate()
            .take_while(|(index, row)| {
                words += row.text.len() + 2;
                pictures += row.images.len();
                *index == 0 || words <= WORDS && pictures <= PICTURES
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
    fn takes_batch(&self) -> bool {
        self.listens()
            && (self.status == Prompt::Ready || !self.hold.urgent)
            && match self.batch()[..] {
                [] => false,
                [only] => self.takes(&only.text, &only.images),
                ref rows => {
                    self.status == Prompt::Ready || rows.iter().all(|row| row.images.is_empty())
                }
            }
    }
}

impl Journal {
    /// The host looks once a second. What waits goes in when the CLI has
    /// taken words for a moment.
    pub(crate) fn advance(&self) {
        let Ok(mut state) = self.state.try_lock() else {
            return;
        };
        self.settle_queue(&mut state);
        // Someone may have answered it in the terminal.
        let asks = state.requests.asks() || state.requests.yolo().enabled;
        if asks && !self.port.ended() {
            state.status(&self.port);
        }
        if self.port.ended() || state.hold.paused || state.waiting().next().is_none() {
            state.hold.since = None;
            return;
        }
        // Someone who stops the agent in the terminal also stops the queue.
        // It would start the agent again.
        if self.port.interrupts() != state.hold.interrupts {
            state.hold.paused = true;
            return;
        }
        state.status(&self.port);
        if !state.takes_batch() {
            state.hold.since = None;
            if state.hold.urgent && !state.hold.pressed(STOPS) {
                state.hold.fail(&anyhow::anyhow!(
                    "The agent has not stopped yet. Press Stop, then send it."
                ));
            }
            return;
        }
        let since = *state.hold.since.get_or_insert_with(Instant::now);
        if state.hold.urgent || since.elapsed() >= SETTLE {
            // A failure stays with the queue, where the person sees it.
            let _ = self.release(&mut state);
        }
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

    fn release(&self, state: &mut State) -> Result<()> {
        let rows: Vec<_> = state.batch().iter().map(|row| row.id).collect();
        let from = state.archive.clone();
        let join = !state.hold.urgent;
        let result = self.deliver(state, &from, &rows, join, None);
        match &result {
            Ok(()) => {
                state.hold = Hold {
                    stopped: state.hold.stopped,
                    stops: state.hold.stops,
                    interrupts: self.port.interrupts(),
                    ..Hold::default()
                }
            }
            Err(error) => {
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

    fn apply(&self, state: &mut State, control: TurnControl) -> Result<Option<Draft>> {
        state.status(&self.port);
        match control {
            TurnControl::Stop => {
                self.stop(state)?;
                // Otherwise the queue would start the agent again.
                let waits = state.waiting().next().is_some();
                state.hold.paused = waits;
                state.hold.urgent = false;
                state.hold.note = None;
            }
            TurnControl::StopAndSend | TurnControl::Send => {
                ensure!(
                    state.waiting().next().is_some(),
                    "Nothing is waiting to be sent."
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
                next.queue.retain(|row| row.state != Delivery::Queued);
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
            Provider::Claude | Provider::Codex => b"\x1b",
            Provider::Hermes => b"\x03",
        };
        // A working CLI redraws all the time. Look and press until the press
        // follows the very screen that was read.
        let start = Instant::now();
        loop {
            ensure!(!self.port.ended(), "This session ended.");
            let revision = state.status(&self.port).0;
            if state.observed == Some(revision) {
                ensure!(state.busy(), "Nothing is running in this session.");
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
            note: state.hold.note.clone(),
            messages,
        })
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
