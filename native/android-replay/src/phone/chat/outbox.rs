//! What someone pressed in a conversation, until its computer answered. One
//! request runs at a time, so a press can wait for a read that is on its way.
use super::super::{ChatDraft, OutgoingReply};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use togle_native_reach::{DeviceAction, DeviceChat, DeviceTask};

/// Nobody expects a press to work after this time. A message can wait.
const LASTS: Duration = Duration::from_secs(10);
/// A turn needs a moment to end. Stop stays pressed that long.
const STOPS: Duration = Duration::from_millis(1500);
/// An agent goes on this soon after an answer, or it did not take it.
const SETTLES: Duration = Duration::from_secs(5);

const NOT_SENT: &str = "Not sent. Try again.";
const LATE: &str = "This was not sent in time. Try again.";
const CHANGED: &str = "This conversation changed. Check it and try again.";
pub(super) const UNCONFIRMED: &str = "The computer did not confirm the message.";
const STILL_ASKS: &str = "The computer did not confirm the answer. Open the agent to check.";

pub(in crate::phone) enum Job {
    Act(DeviceAction),
    /// A reply with a picture, as both were at the press.
    Picture {
        draft: ChatDraft,
        instance: Arc<()>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Waiting,
    Running,
    /// The computer took it. A report shows later what changed.
    Taken(Instant),
}

pub(in crate::phone) struct Press {
    pub host: String,
    pub task: String,
    pub conversation: Option<String>,
    /// Someone answered on a page that lists what the agent asks. The request
    /// itself then says where the answer belongs.
    listed: bool,
    pub job: Job,
    /// A press does not outlive the time that the app stays open.
    generation: u32,
    at: Instant,
    state: State,
}

/// What may happen with a press right now.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::phone) enum Go {
    Now,
    Later,
    Never(&'static str),
}

/// Whether a message can go out again by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::phone) enum Again {
    /// It never left this phone.
    Unsent,
    /// Its computer may have it, so it only goes with the same ID and time.
    Unconfirmed,
    /// Something changed there, so a person has to look at it first.
    Never,
}

/// A message that its computer does not have, and why.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::phone) struct Unsent {
    pub id: String,
    pub problem: String,
    pub again: Again,
}

impl Press {
    pub fn new(host: String, chat: &DeviceChat, job: Job, generation: u32) -> Self {
        Self {
            host,
            task: chat.task.clone(),
            conversation: chat.conversation.clone(),
            listed: false,
            job,
            generation,
            at: Instant::now(),
            state: State::Waiting,
        }
    }

    /// An answer from a page that lists what the agents ask.
    pub fn listed(host: String, task: String, action: DeviceAction, generation: u32) -> Self {
        Self {
            host,
            task,
            conversation: None,
            listed: true,
            job: Job::Act(action),
            generation,
            at: Instant::now(),
            state: State::Waiting,
        }
    }

    /// A reply that this phone kept. Its page may be closed.
    pub fn kept(reply: &OutgoingReply, generation: u32) -> Option<Self> {
        let (task, at) = reply.session.clone().zip(reply.at)?;
        let conversation = reply.task.strip_prefix("thread/");
        Some(Self {
            host: reply.host.clone(),
            task,
            conversation: conversation.map(str::to_owned),
            listed: false,
            job: Job::Act(DeviceAction::Send {
                id: reply.id.clone(),
                at,
                text: reply.draft.text.clone(),
                quote: reply.draft.quote.clone(),
            }),
            generation,
            at: Instant::now(),
            state: State::Waiting,
        })
    }

    fn belongs_to(&self, host: &str, task: &str) -> bool {
        self.host == host && self.task == task
    }

    fn message(&self) -> Option<&str> {
        match &self.job {
            Job::Act(DeviceAction::Send { id, .. }) => Some(id),
            _ => None,
        }
    }

    /// What the agent asked, when this is an answer to it.
    fn request(&self) -> Option<&str> {
        match &self.job {
            Job::Act(DeviceAction::Choice { request, .. })
            | Job::Act(DeviceAction::Decide { request, .. }) => Some(request),
            Job::Act(DeviceAction::Answer(answer)) => Some(&answer.request),
            _ => None,
        }
    }

    /// `open` is its conversation, while that is on the screen. `settled` says
    /// that a report came after the last thing that this phone did there.
    pub fn may_go(&self, open: Option<&DeviceChat>, settled: bool, generation: u32) -> Go {
        if self.generation != generation {
            return Go::Never(NOT_SENT);
        }
        if self.message().is_none() && self.at.elapsed() >= LASTS {
            return Go::Never(LATE);
        }
        let moved = |chat: &DeviceChat| chat.conversation != self.conversation;
        if !self.listed && open.is_some_and(moved) {
            return Go::Never(CHANGED);
        }
        match (&self.job, open) {
            // Never retarget an answer when a different question appeared
            // during a refresh or carry it into another conversation.
            (Job::Act(DeviceAction::Answer(answer)), Some(chat)) => {
                if !settled {
                    return Go::Later;
                }
                let current = chat.pending.iter().flatten().any(|request| {
                    request.id == answer.request
                        && request
                            .answer_token()
                            .is_some_and(|token| token.0 == answer.token.0)
                });
                if chat.can_send == Some(true) && answer.valid() && current {
                    Go::Now
                } else {
                    Go::Never(CHANGED)
                }
            }
            // Only the offer that someone read opens a session.
            (Job::Act(DeviceAction::Continue(read)), Some(chat)) => {
                let same = |now: &togle_session::CliContinuation| {
                    now.token.0 == read.token.0 && now.conversation == read.conversation
                };
                match chat.continue_offer() {
                    _ if !settled => Go::Later,
                    Some(now) if same(now) => Go::Now,
                    _ => Go::Never(CHANGED),
                }
            }
            (
                Job::Act(DeviceAction::Continue(_) | DeviceAction::Answer(_)) | Job::Picture { .. },
                None,
            ) => Go::Never(NOT_SENT),
            _ => Go::Now,
        }
    }

    /// What to say when nobody answered it.
    fn silence(&self) -> &'static str {
        match &self.job {
            Job::Act(DeviceAction::Send { .. }) if self.state == State::Waiting => NOT_SENT,
            Job::Act(DeviceAction::Send { .. }) => UNCONFIRMED,
            Job::Act(DeviceAction::Continue(_)) => "The computer could not continue this session.",
            Job::Act(
                DeviceAction::Choice { .. } | DeviceAction::Decide { .. } | DeviceAction::Answer(_),
            ) => "The computer did not confirm the decision.",
            Job::Act(DeviceAction::Yolo { .. }) => "Check the session before trying again.",
            Job::Act(_) => "The computer did not confirm the action.",
            Job::Picture { .. } => NOT_SENT,
        }
    }
}

/// Why the last press that was not a message did nothing.
struct Trouble {
    host: String,
    task: String,
    request: Option<String>,
    /// It was about YOLO, which has a sheet of its own.
    yolo: bool,
    text: String,
}

#[derive(Default)]
pub(in crate::phone) struct Outbox {
    presses: Vec<Press>,
    trouble: Option<Trouble>,
}

impl Outbox {
    pub fn add(&mut self, press: Press) {
        self.trouble = None;
        self.presses.push(press);
    }

    /// A kept reply goes out by itself, so what someone reads about their own
    /// last press stays.
    pub fn follow_up(&mut self, press: Press) {
        self.presses.push(press);
    }

    /// The next press that waits. They go in their order.
    pub fn next(&self) -> Option<&Press> {
        self.presses
            .iter()
            .find(|press| press.state == State::Waiting)
    }

    /// The next press is on its way from now on.
    pub fn start(&mut self) -> Option<&Press> {
        let mut presses = self.presses.iter_mut();
        let press = presses.find(|press| press.state == State::Waiting)?;
        press.state = State::Running;
        Some(press)
    }

    /// Takes the running press out. Its upload goes on by itself.
    pub fn uploads(&mut self) -> Option<Press> {
        self.running().map(|index| self.presses.remove(index))
    }

    /// The next press cannot go any more.
    pub fn refuse_next(&mut self, problem: &str) -> Option<Unsent> {
        let mut presses = self.presses.iter();
        let index = presses.position(|press| press.state == State::Waiting)?;
        let again = match problem {
            NOT_SENT => Again::Unsent,
            _ => Again::Never,
        };
        self.undone(index, problem.to_owned(), again)
    }

    fn running(&self) -> Option<usize> {
        let mut presses = self.presses.iter();
        presses.position(|press| press.state == State::Running)
    }

    /// The computer answered, with a `problem` when it said no. Returns the
    /// message that it took or refused.
    pub fn answered(&mut self, problem: Option<String>) -> Option<(String, Option<String>)> {
        let index = self.running()?;
        if let Some(problem) = problem {
            let unsent = self.undone(index, problem, Again::Never)?;
            return Some((unsent.id, Some(unsent.problem)));
        }
        if self.presses[index].message().is_some() {
            let press = self.presses.remove(index);
            return press.message().map(|id| (id.to_owned(), None));
        }
        self.presses[index].state = State::Taken(Instant::now());
        None
    }

    /// Nothing that waits for this computer goes out later by itself. The
    /// person decides what to press again.
    pub fn lost(&mut self, host: &str) -> Vec<Unsent> {
        self.cancel(|press| press.host == host && !matches!(press.state, State::Taken(_)))
    }

    /// The app was away. One press may still wait for its answer.
    pub fn away(&mut self) -> Vec<Unsent> {
        self.cancel(|press| press.state != State::Running)
    }

    fn cancel(&mut self, gone: impl Fn(&Press) -> bool) -> Vec<Unsent> {
        let mut unsent = Vec::new();
        while let Some(index) = self.presses.iter().position(&gone) {
            let problem = self.presses[index].silence().to_owned();
            let again = match self.presses[index].state {
                State::Taken(_) => {
                    self.presses.remove(index);
                    continue;
                }
                State::Waiting => Again::Unsent,
                State::Running => Again::Unconfirmed,
            };
            unsent.extend(self.undone(index, problem, again));
        }
        unsent
    }

    fn undone(&mut self, index: usize, problem: String, again: Again) -> Option<Unsent> {
        let press = self.presses.remove(index);
        if let Some(id) = press.message() {
            let id = id.to_owned();
            return Some(Unsent { id, problem, again });
        }
        self.trouble = Some(Trouble {
            yolo: matches!(press.job, Job::Act(DeviceAction::Yolo { .. })),
            request: press.request().map(str::to_owned),
            host: press.host,
            task: press.task,
            text: problem,
        });
        None
    }

    /// Someone leaves this conversation. What they pressed right before still
    /// goes, except for what only means something on its page.
    pub fn leave(&mut self, host: &str, task: &str) {
        self.trouble = None;
        self.presses.retain(|press| {
            let stays = !matches!(
                press.job,
                Job::Picture { .. } | Job::Act(DeviceAction::Continue(_) | DeviceAction::Answer(_))
            );
            let runs = press.state == State::Running;
            let waits = press.state == State::Waiting;
            !press.belongs_to(host, task) || runs || waits && stays
        });
    }

    /// A new report shows what became of the presses that were taken.
    pub fn follow(&mut self, host: &str, chat: &DeviceChat) {
        self.presses.retain(|press| {
            let State::Taken(at) = press.state else {
                return true;
            };
            if !press.belongs_to(host, &chat.task) {
                return true;
            }
            match (&press.job, press.request()) {
                (Job::Act(DeviceAction::Stop { .. }), _) => {
                    at.elapsed() < STOPS && chat.state.as_deref() != Some("idle")
                }
                // Only the list of sessions says how YOLO stands.
                (Job::Act(DeviceAction::Yolo { .. }), _) => at.elapsed() < LASTS,
                (Job::Act(DeviceAction::Answer(answer)), _) => {
                    chat.pending.iter().flatten().any(|request| {
                        request.id == answer.request
                            && request
                                .answer_token()
                                .is_some_and(|token| token.0 == answer.token.0)
                    })
                }
                (_, Some(request)) => chat.waits_with(request),
                _ => false,
            }
        });
    }

    /// A new list of sessions came from this computer. It shows how YOLO
    /// stands and what the agents ask. The conversation that is `open` says
    /// itself what became of an answer.
    pub fn listed(&mut self, host: &str, rows: &[DeviceTask], open: Option<&str>) {
        let trouble = &mut self.trouble;
        self.presses.retain(|press| {
            let State::Taken(at) = press.state else {
                return true;
            };
            if press.host != host {
                return true;
            }
            if matches!(press.job, Job::Act(DeviceAction::Yolo { .. })) {
                return false;
            }
            let Some(request) = press.request() else {
                return true;
            };
            if open == Some(press.task.as_str()) {
                return true;
            }
            let mut rows = rows.iter().filter(|row| row.key == press.task);
            if !rows.any(|row| row.waits_with(request)) {
                return false;
            }
            if at.elapsed() >= SETTLES {
                *trouble = Some(Trouble {
                    host: press.host.clone(),
                    task: press.task.clone(),
                    request: Some(request.to_owned()),
                    yolo: false,
                    text: STILL_ASKS.to_owned(),
                });
                return false;
            }
            true
        });
    }

    /// Someone answered this request, and its computer has not said more yet.
    pub fn answers(&self, host: &str, task: &str, request: &str) -> bool {
        let mut presses = self.presses.iter();
        presses.any(|press| press.belongs_to(host, task) && press.request() == Some(request))
    }

    /// What went wrong in a session, with this request or with anything else.
    pub fn trouble_in(&self, host: &str, task: &str, asked: Option<&str>) -> Option<&str> {
        let trouble = self.trouble.as_ref().filter(|trouble| {
            trouble.host == host
                && trouble.task == task
                && trouble.request.as_deref() == asked
                && !trouble.yolo
        });
        trouble.map(|trouble| trouble.text.as_str())
    }

    /// Something that went wrong without a press that waits.
    pub fn complain(&mut self, host: &str, task: &str, text: String) {
        self.trouble = Some(Trouble {
            host: host.to_owned(),
            task: task.to_owned(),
            request: None,
            yolo: false,
            text,
        });
    }

    /// Typing goes on from the last problem.
    pub fn calm(&mut self) {
        self.trouble = None;
    }

    /// Whether this message waits or is on its way.
    pub fn sends(&self, id: &str) -> bool {
        self.presses.iter().any(|press| press.message() == Some(id))
    }

    /// Something still needs an answer from a computer.
    #[cfg(any(target_os = "android", test))]
    pub fn is_busy(&self) -> bool {
        let mut presses = self.presses.iter();
        presses.any(|press| !matches!(press.state, State::Taken(_)))
    }

    pub fn of<'a>(&'a self, host: &'a str, task: &'a str) -> Presses<'a> {
        Presses {
            outbox: self,
            host,
            task,
        }
    }
}

/// The presses of one conversation.
#[derive(Clone, Copy)]
pub(in crate::phone) struct Presses<'a> {
    outbox: &'a Outbox,
    host: &'a str,
    task: &'a str,
}

impl<'a> Presses<'a> {
    fn find<T>(self, name: impl Fn(&'a DeviceAction, State) -> Option<T>) -> Option<T> {
        let presses = self.outbox.presses.iter();
        let mut presses = presses.filter(|press| press.belongs_to(self.host, self.task));
        presses.find_map(|press| match &press.job {
            Job::Act(action) => name(action, press.state),
            Job::Picture { .. } => None,
        })
    }

    pub fn stopping(self) -> bool {
        let stops = self.find(|action, state| match (action, state) {
            (DeviceAction::Stop { .. }, State::Taken(at)) => (at.elapsed() < STOPS).then_some(()),
            (DeviceAction::Stop { .. }, _) => Some(()),
            _ => None,
        });
        stops.is_some()
    }

    pub fn opening(self) -> bool {
        let opens =
            self.find(|action, _| matches!(action, DeviceAction::Continue(_)).then_some(()));
        opens.is_some()
    }

    /// Whether this message waits or is on its way.
    pub fn sends(self, id: &str) -> bool {
        self.outbox.sends(id)
    }

    /// Someone turned YOLO on or off, and no list of sessions shows it yet.
    /// Says whether the computer took it.
    pub fn yolo(self) -> Option<bool> {
        self.find(|action, state| {
            let changes = matches!(action, DeviceAction::Yolo { .. });
            changes.then_some(matches!(state, State::Taken(_)))
        })
    }

    /// Why YOLO stayed as it was.
    pub fn yolo_trouble(self) -> Option<&'a str> {
        let trouble = self.outbox.trouble.as_ref();
        let trouble = trouble.filter(|trouble| {
            trouble.yolo && trouble.host == self.host && trouble.task == self.task
        });
        trouble.map(|trouble| trouble.text.as_str())
    }

    /// The queue that changes, and the message that leaves it.
    pub fn queue(self) -> Option<(&'a str, Option<usize>)> {
        self.find(|action, _| match action {
            DeviceAction::SendQueued { revision } => Some((revision.as_str(), None)),
            DeviceAction::RemoveQueued { revision, index } => {
                Some((revision.as_str(), Some(*index)))
            }
            _ => None,
        })
    }

    /// The answer to a question, and whether the computer has it.
    pub fn answer(self, asked: &str) -> Option<(usize, bool)> {
        self.find(|action, state| match action {
            DeviceAction::Choice { request, index } if request == asked => {
                Some((*index, matches!(state, State::Taken(_))))
            }
            _ => None,
        })
    }

    pub fn typed_answer(
        self,
        asked: &togle_native_reach::DeviceRequest,
    ) -> Option<(&'a str, bool)> {
        let token = asked.answer_token()?;
        self.find(|action, state| match action {
            DeviceAction::Answer(answer)
                if answer.request == asked.id && answer.token.0 == token.0 =>
            {
                Some((answer.text.as_str(), matches!(state, State::Taken(_))))
            }
            _ => None,
        })
    }

    /// The decision about a request, and whether the computer has it.
    pub fn decision(self, asked: &str) -> Option<(bool, bool)> {
        self.find(|action, state| match action {
            DeviceAction::Decide { request, allow, .. } if request == asked => {
                Some((*allow, matches!(state, State::Taken(_))))
            }
            _ => None,
        })
    }

    /// A reply with a picture waits for its turn.
    pub fn attaches(self) -> bool {
        let mut presses = self.outbox.presses.iter();
        presses.any(|press| {
            press.belongs_to(self.host, self.task) && matches!(press.job, Job::Picture { .. })
        })
    }

    /// What went wrong, with this request or with anything else.
    pub fn trouble(self, asked: Option<&str>) -> Option<&'a str> {
        self.outbox.trouble_in(self.host, self.task, asked)
    }
}

#[cfg(test)]
#[path = "outbox/tests.rs"]
mod tests;
