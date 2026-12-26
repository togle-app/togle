//! The private conversations that this window follows: the one about the letter
//! on the page, the one in Geni's panel and those of letters that someone just
//! marked. The computer whose agent found a letter keeps its conversation.
use super::{
    LetterKey,
    group::{Answer, Group},
};
use crate::launcher::refresh::{Errand, Pending};
use eframe::egui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{
    Action, DeviceInboxRequest, DeviceInboxResult, InboxAccess, InboxAsked, InboxCommand,
    InboxDiscussion, InboxRole, InboxTarget, Reply,
};

/// How long something that someone did waits for another computer.
pub(super) const PATIENCE: Duration = Duration::from_secs(12);

/// So many conversations stay here for someone who goes back to a letter.
const KEPT: usize = 40;

const CHANGED: &str = "The conversation changed. Review it before trying again.";
const DENIED: &str = "Inbox access or this message changed. Open the latest report.";
const UNSURE: &str =
    "Could not confirm this Inbox request. Review the conversation before trying again.";
const SILENT: &str = "The other computer did not answer. Try again in a moment.";
const UNREAD: &str = "Could not load this conversation.";
const NO_ANSWER: &str = "No answer arrived. Ask again.";

/// Where a conversation is kept, and which state of its letter is on the
/// screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Here(InboxTarget),
    Paired(String, InboxAccess),
}

impl Target {
    /// Whether this is the same conversation after another report.
    fn continues(&self, before: &Self) -> bool {
        match (before, self) {
            (Self::Here(one), Self::Here(other)) => one.job == other.job,
            (Self::Paired(device, one), Self::Paired(at, other)) => {
                device == at && one.grant == other.grant && one.target.job == other.target.job
            }
            _ => false,
        }
    }
}

/// Something that a computer did not do.
#[derive(Debug)]
pub(super) struct Refused {
    pub key: LetterKey,
    pub command: InboxCommand,
    pub words: String,
}

/// A question that has no answer here yet.
struct Question {
    asked: InboxAsked,
    /// The one before it in the conversation.
    before: Option<(i64, String)>,
}

/// A conversation as its computer sent it last.
pub(super) struct Talk {
    target: Target,
    view: Option<InboxDiscussion>,
    /// The view belongs to the target, and not to the one before.
    current: bool,
    /// Its letter has another version now, and only the next report names it.
    marked: bool,
    /// When its computer said something last, or failed to.
    read: Option<Instant>,
    used: Instant,
    misses: u8,
    problem: Option<String>,
    question: Option<Question>,
    /// What its computer gets next.
    waits: Vec<(InboxCommand, Instant)>,
    /// What another computer has now.
    out: Option<(InboxAccess, InboxCommand)>,
    /// What this computer has now.
    here: Option<(InboxTarget, InboxCommand, Errand)>,
    /// The read of a letter that is here.
    reading: Pending,
}

fn asks(command: &InboxCommand) -> bool {
    matches!(command, InboxCommand::Ask { .. })
}

/// Marks give a letter another version.
fn marks(command: &InboxCommand) -> bool {
    matches!(
        command,
        InboxCommand::SetHandled { .. } | InboxCommand::Snooze { .. }
    )
}

/// Whether a request is about what its computer has now.
fn fits(command: &InboxCommand, view: &InboxDiscussion) -> bool {
    match command {
        InboxCommand::Read
        | InboxCommand::Earlier { .. }
        | InboxCommand::Seen
        | InboxCommand::Stop => true,
        InboxCommand::Ask { revision, .. } => {
            *revision == view.revision && view.can_ask && !view.waiting
        }
        InboxCommand::Clear { revision } => *revision == view.revision && !view.waiting,
        InboxCommand::CreateTask { revision, .. }
        | InboxCommand::SetHandled { revision, .. }
        | InboxCommand::Snooze { revision, .. } => *revision == view.revision,
        InboxCommand::Write { version, .. } => {
            let note = view.note.as_ref();
            note.is_some_and(|note| note.version == *version && !note.locked)
        }
    }
}

impl Talk {
    fn new(target: Target, now: Instant) -> Self {
        Self {
            target,
            view: None,
            current: false,
            marked: false,
            read: None,
            used: now,
            misses: 0,
            problem: None,
            question: None,
            waits: Vec::new(),
            out: None,
            here: None,
            reading: Pending::default(),
        }
    }

    /// What people and the agent said, as it was read last.
    pub(super) fn view(&self) -> Option<&InboxDiscussion> {
        self.view.as_ref()
    }

    /// The view belongs to the state of the letter that is open now.
    pub(super) fn current(&self) -> Option<&InboxDiscussion> {
        self.view.as_ref().filter(|_| self.current)
    }

    /// Someone waits for an answer.
    pub(super) fn busy(&self) -> bool {
        self.asks() || self.view.as_ref().is_some_and(|view| view.waiting)
    }

    /// Why the last question or the last read failed.
    pub(super) fn problem(&self) -> Option<&str> {
        let notice = self.view.as_ref().and_then(|view| view.notice.as_deref());
        self.problem.as_deref().or(notice)
    }

    /// The question that has no answer yet, or never got one.
    pub(super) fn question(&self) -> Option<&InboxAsked> {
        self.question.as_ref().map(|question| &question.asked)
    }

    /// What someone did that its computer did not answer yet.
    fn open(&self) -> impl Iterator<Item = &InboxCommand> {
        let out = self.out.iter().map(|(_, command)| command);
        let here = self.here.iter().map(|(_, command, _)| command);
        let waits = self.waits.iter().map(|(command, _)| command);
        out.chain(here).chain(waits)
    }

    /// Whether the next mark has to wait. Its computer still works on
    /// something that gives the letter another state, or only the next report
    /// names the version after it.
    pub(super) fn changes(&self) -> bool {
        let changes = |command: &InboxCommand| {
            marks(command) || matches!(command, InboxCommand::CreateTask { .. })
        };
        self.marked || self.open().any(changes)
    }

    /// The conversation is about this state of its letter.
    pub(super) fn is_about(&self, target: &Target) -> bool {
        self.target == *target
    }

    /// A question did not reach its agent yet.
    fn asks(&self) -> bool {
        self.open().any(asks)
    }

    /// The next one goes out after the answer to those before it. Of the
    /// texts that someone writes, only the last one has to arrive.
    fn queue(&mut self, command: InboxCommand, now: Instant) {
        if matches!(command, InboxCommand::Write { .. }) {
            self.waits
                .retain(|(one, _)| !matches!(one, InboxCommand::Write { .. }));
        }
        self.waits.push((command, now));
    }

    /// This computer gets a request, once.
    fn send(&mut self, client: &mut Client, target: InboxTarget, command: InboxCommand) {
        let action = Action::Inbox {
            target,
            command: command.clone(),
        };
        self.here = Some((target, command, Errand::start(client, action)));
    }

    /// What this computer said to the request that it has.
    fn arrived(
        &mut self,
        client: &Client,
        now: Instant,
    ) -> Option<(InboxCommand, Result<(), String>)> {
        let (.., errand) = self.here.as_ref()?;
        let reply = errand.take(client)?;
        let (target, command, _) = self.here.take()?;
        let same = self.target == Target::Here(target);
        let end = match reply {
            Ok(Reply::InboxDiscussion(view)) => {
                self.take(view, now);
                self.marked = same && marks(&command);
                if !same {
                    // A report came meanwhile, and the letter has another state.
                    self.current = false;
                    self.read = None;
                }
                Ok(())
            }
            reply => {
                self.read = None;
                Err(match reply {
                    Ok(Reply::Error(words)) => words,
                    _ => UNSURE.into(),
                })
            }
        };
        Some((command, end))
    }

    fn last_question(&self) -> Option<(i64, String)> {
        let mut turns = self.view.iter().flat_map(|view| &view.turns);
        let last = turns.rfind(|turn| turn.role == InboxRole::Question);
        last.map(|turn| (turn.at, turn.text.clone()))
    }

    fn every(&self) -> Duration {
        let waiting = self.view.as_ref().is_some_and(|view| view.waiting);
        Duration::from_millis(match (&self.target, waiting) {
            (Target::Here(_), true) => 450,
            (Target::Here(_), false) => 2000,
            (Target::Paired(..), true) => 800,
            (Target::Paired(..), false) => 4000,
        })
    }

    /// How long until the next read.
    fn left(&self, now: Instant) -> Duration {
        let Some(read) = self.read else {
            return Duration::ZERO;
        };
        let every = if self.marked { PATIENCE } else { self.every() };
        every.saturating_sub(now.saturating_duration_since(read))
    }

    /// The newest report can name another state of the same letter.
    fn aim(&mut self, target: &Target, now: Instant) {
        self.used = now;
        if self.target == *target {
            return;
        }
        if !target.continues(&self.target) {
            *self = Self::new(target.clone(), now);
            return;
        }
        self.target = target.clone();
        self.current = false;
        self.marked = false;
        self.read = None;
    }

    fn take(&mut self, view: InboxDiscussion, now: Instant) {
        self.read = Some(now);
        self.misses = 0;
        self.problem = None;
        self.current = true;
        let asked = view.note.as_ref().and_then(|note| note.asked.clone());
        let notice = view.notice.clone();
        self.view = Some(view);
        let last = self.last_question();
        if let Some(asked) = asked {
            // Someone may have asked it on another device.
            if self.question() != Some(&asked) {
                let before = last;
                self.question = Some(Question { asked, before });
            }
            return;
        }
        let waiting = self.busy();
        let open = self.question.take_if(|_| !waiting);
        if let Some(question) = open.filter(|question| question.before == last) {
            self.problem = Some(notice.unwrap_or_else(|| NO_ANSWER.into()));
            self.question = Some(question);
        }
    }

    /// The last conversation stays until a read works again. The first miss
    /// is nothing to talk about, because a new report can cause it.
    fn missed(&mut self, words: String, now: Instant) {
        self.read = Some(now);
        self.misses = self.misses.saturating_add(1);
        if self.misses > 1 {
            self.problem = Some(words);
        }
    }

    fn read_here(&mut self, ctx: &egui::Context, client: &mut Client, target: InboxTarget) {
        let ask = || {
            let command = InboxCommand::Read;
            vec![Action::Inbox { target, command }]
        };
        let (mut last, reading) = (self.read, &mut self.reading);
        let read = reading.renew_all(ctx, client, &mut last, Duration::ZERO, ask);
        let Some(reply) = read.map(|mut replies| replies.pop()) else {
            return;
        };
        let now = Instant::now();
        match reply {
            Some(Ok(Reply::InboxDiscussion(view))) => {
                self.take(view, now);
                // The letter still has this version. A mark that changes
                // nothing makes no other one.
                self.marked = false;
            }
            Some(Ok(Reply::Error(words))) => self.missed(words, now),
            _ => self.missed(UNREAD.into(), now),
        }
    }
}

#[derive(Default)]
pub(super) struct Talks {
    rows: BTreeMap<LetterKey, Talk>,
    /// The letters that this computer made a task of since the last look.
    tasks: Vec<LetterKey>,
    /// This computer marked a letter since the last look.
    marked: bool,
}

#[cfg(test)]
impl Talks {
    /// The conversation of a letter as its computer sent it.
    pub(super) fn put(&mut self, key: LetterKey, target: Target, view: InboxDiscussion) {
        let now = Instant::now();
        let talk = self.rows.entry(key);
        let talk = talk.or_insert_with(|| Talk::new(target.clone(), now));
        talk.aim(&target, now);
        talk.take(view, now);
    }

    /// Two reads of it failed.
    pub(super) fn fail(&mut self, key: &LetterKey, words: &str) {
        if let Some(talk) = self.rows.get_mut(key) {
            talk.missed(words.into(), Instant::now());
            talk.missed(words.into(), Instant::now());
        }
    }
}

impl Talks {
    pub(super) fn get(&self, key: &LetterKey) -> Option<&Talk> {
        self.rows.get(key)
    }

    pub(super) fn view(&self, key: &LetterKey) -> Option<&InboxDiscussion> {
        self.get(key)?.view()
    }

    /// Something that someone did is not at its computer yet.
    pub(super) fn has_input(&self) -> bool {
        let counts =
            |command: &InboxCommand| !matches!(command, InboxCommand::Read | InboxCommand::Seen);
        self.rows.values().any(|talk| talk.open().any(counts))
    }

    /// This computer keeps the conversation.
    pub(super) fn is_here(&self, key: &LetterKey) -> bool {
        let talk = self.rows.get(key);
        talk.is_some_and(|talk| matches!(talk.target, Target::Here(_)))
    }

    /// The letters that have a new task on this computer. It says so once.
    pub(super) fn made_tasks(&mut self) -> Vec<LetterKey> {
        std::mem::take(&mut self.tasks)
    }

    /// Whether a letter of this computer has another version now, which only a
    /// new report names. It says so once.
    pub(super) fn needs_report(&mut self) -> bool {
        std::mem::take(&mut self.marked)
    }

    /// Takes what this computer said to what someone did, and passes on what
    /// waited for that. Every frame does this, whatever page is open. Returns
    /// what it did not do.
    pub(super) fn settle(&mut self, client: &mut Client) -> Vec<Refused> {
        let now = Instant::now();
        let mut refused = Vec::new();
        for (key, talk) in &mut self.rows {
            match talk.arrived(client, now) {
                Some((InboxCommand::CreateTask { .. }, Ok(()))) => self.tasks.push(key.clone()),
                Some((command, Ok(()))) => self.marked |= marks(&command),
                Some((command, Err(words))) => {
                    // The question stays, so nobody has to write it again.
                    if asks(&command) {
                        talk.problem = Some(words.clone());
                    }
                    refused.push(Refused {
                        key: key.clone(),
                        command,
                        words,
                    });
                }
                None => {}
            }
        }
        refused.extend(self.outdated(now, true));
        for talk in self.rows.values_mut() {
            if let Target::Here(target) = talk.target
                && talk.here.is_none()
                && !talk.waits.is_empty()
            {
                let (command, _) = talk.waits.remove(0);
                talk.send(client, target, command);
            }
        }
        refused
    }

    /// Reads it again right away.
    pub(super) fn again(&mut self, key: &LetterKey) {
        if let Some(talk) = self.rows.get_mut(key) {
            talk.read = None;
            talk.problem = None;
        }
    }

    /// Lets go of agents that are gone, and of what other computers no longer
    /// share.
    pub(super) fn keep(&mut self, allowed: impl Fn(&Target) -> bool) {
        self.rows.retain(|_, talk| allowed(&talk.target));
    }

    /// Reads what is due and passes on what someone did. The first of `wanted`
    /// is read first. Returns what the computers did not do.
    pub(super) fn follow(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        group: &mut Group,
        wanted: &[(LetterKey, Target)],
    ) -> Vec<Refused> {
        let now = Instant::now();
        let mut refused = self.receive(group, now);
        for (key, target) in wanted {
            let talk = self.rows.entry(key.clone());
            let talk = talk.or_insert_with(|| Talk::new(target.clone(), now));
            talk.aim(target, now);
        }
        self.trim();
        refused.extend(self.outdated(now, false));
        for (key, target) in wanted {
            let Some(talk) = self.rows.get_mut(key) else {
                continue;
            };
            if let Target::Here(target) = target
                && client.supports_inbox_discussion()
                && talk.left(now).is_zero()
                && talk.here.is_none()
            {
                talk.read_here(ctx, client, *target);
            }
        }
        if group.ready()
            && let Some((key, command)) = self.next(wanted, now)
            && let Some(talk) = self.rows.get_mut(&key)
            && let Target::Paired(device, access) = &talk.target
        {
            let request = DeviceInboxRequest {
                access: access.clone(),
                command: command.clone(),
            };
            if group.ask(client, device, request) {
                talk.out = Some((access.clone(), command));
                ctx.request_repaint();
            } else {
                talk.missed(UNREAD.into(), now);
                if !matches!(command, InboxCommand::Read) {
                    refused.push(Refused {
                        key,
                        command,
                        words: UNSURE.into(),
                    });
                }
            }
        }
        let next = wanted.iter().filter_map(|(key, _)| self.rows.get(key));
        if let Some(left) = next.map(|talk| talk.left(now)).min() {
            ctx.request_repaint_after(left.max(Duration::from_millis(60)));
        }
        refused
    }

    /// What another computer gets next. What someone did goes before a read.
    fn next(
        &mut self,
        wanted: &[(LetterKey, Target)],
        now: Instant,
    ) -> Option<(LetterKey, InboxCommand)> {
        let there = |talk: &Talk| matches!(talk.target, Target::Paired(..));
        let ready = self.rows.iter();
        let ready = ready.filter(|(_, talk)| talk.current && there(talk));
        let oldest = ready.filter_map(|(key, talk)| Some((key, talk.waits.first()?.1)));
        if let Some((key, _)) = oldest.min_by_key(|(_, since)| *since) {
            let key = key.clone();
            let (command, _) = self.rows.get_mut(&key)?.waits.remove(0);
            return Some((key, command));
        }
        let waits = self.rows.iter().filter(|(_, talk)| !talk.waits.is_empty());
        let waits = waits.map(|(key, _)| key);
        let due = |key: &&LetterKey| {
            self.rows.get(key).is_some_and(|talk| {
                matches!(talk.target, Target::Paired(..)) && talk.left(now).is_zero()
            })
        };
        let mut reads = waits.chain(wanted.iter().map(|(key, _)| key));
        Some((reads.find(due)?.clone(), InboxCommand::Read))
    }

    /// Takes what can't happen any more out of the way, at this computer or at
    /// the paired ones.
    fn outdated(&mut self, now: Instant, here: bool) -> Vec<Refused> {
        let mut refused = Vec::new();
        for (key, talk) in &mut self.rows {
            if matches!(talk.target, Target::Here(_)) != here || talk.here.is_some() {
                continue;
            }
            let view = talk.view.as_ref().filter(|_| talk.current);
            let waits = std::mem::take(&mut talk.waits);
            for (command, since) in waits {
                let words = if view.is_some_and(|view| !fits(&command, view)) {
                    CHANGED
                } else if !here && now.saturating_duration_since(since) > PATIENCE {
                    SILENT
                } else {
                    talk.waits.push((command, since));
                    continue;
                };
                if asks(&command) {
                    talk.problem = Some(words.into());
                }
                refused.push(Refused {
                    key: key.clone(),
                    command,
                    words: words.into(),
                });
            }
        }
        refused
    }

    fn trim(&mut self) {
        let idle = |talk: &Talk| talk.open().next().is_none();
        while self.rows.len() > KEPT {
            let rows = self.rows.iter().filter(|(_, talk)| idle(talk));
            let Some((key, _)) = rows.min_by_key(|(_, talk)| talk.used) else {
                return;
            };
            let key = key.clone();
            self.rows.remove(&key);
        }
    }

    /// Takes what the other computers answered.
    fn receive(&mut self, group: &mut Group, now: Instant) -> Vec<Refused> {
        let mut refused = Vec::new();
        for answer in std::mem::take(&mut group.answers) {
            let Answer {
                device,
                request: DeviceInboxRequest { access, command },
                result,
            } = answer;
            let done = matches!(result, Some(DeviceInboxResult::Discussion(_)));
            let read = matches!(command, InboxCommand::Read);
            if marks(&command) || !done && !read {
                group.feed.refresh(Some(&device));
            }
            let mut rows = self.rows.iter_mut();
            let Some((key, talk)) = rows.find(|(_, talk)| {
                let there = matches!(&talk.target, Target::Paired(at, _) if *at == device);
                there && talk.out.as_ref().is_some_and(|(asked, _)| *asked == access)
            }) else {
                continue;
            };
            talk.out = None;
            let same = matches!(&talk.target, Target::Paired(_, now) if *now == access);
            let words = match result {
                Some(DeviceInboxResult::Discussion(view)) => {
                    talk.take(view, now);
                    talk.marked = marks(&command) && same;
                    talk.current = same && !talk.marked;
                    if !same {
                        talk.read = None;
                    }
                    continue;
                }
                Some(DeviceInboxResult::Denied) => {
                    talk.view = None;
                    talk.current = false;
                    talk.read = Some(now);
                    talk.problem = Some(DENIED.into());
                    group.feed.refresh(Some(&device));
                    DENIED
                }
                _ if read => {
                    talk.missed(UNREAD.into(), now);
                    continue;
                }
                _ => {
                    // Nobody knows whether it arrived, and a read tells.
                    talk.current = false;
                    talk.read = None;
                    if asks(&command) {
                        talk.problem = Some(UNSURE.into());
                    }
                    UNSURE
                }
            };
            if !read {
                refused.push(Refused {
                    key: key.clone(),
                    command,
                    words: words.into(),
                });
            }
        }
        refused
    }

    /// Passes on what someone did, once. A quick answer of this computer counts
    /// at once. `settle` tells what it refuses later, and `follow` what another
    /// computer refuses.
    pub(super) fn tell(
        &mut self,
        client: &mut Client,
        key: &LetterKey,
        command: InboxCommand,
    ) -> Result<(), String> {
        let now = Instant::now();
        let talk = self.rows.get_mut(key).ok_or(CHANGED)?;
        if let InboxCommand::Ask { text, draft, .. } = &command {
            talk.problem = None;
            talk.question = Some(Question {
                asked: InboxAsked {
                    text: text.trim().into(),
                    draft: *draft,
                },
                before: talk.last_question(),
            });
        }
        let Target::Here(target) = talk.target else {
            talk.queue(command, now);
            return Ok(());
        };
        if talk.here.is_some() {
            talk.queue(command, now);
            return Ok(());
        }
        talk.send(client, target, command);
        match talk.arrived(client, now) {
            Some((InboxCommand::CreateTask { .. }, Ok(()))) => self.tasks.push(key.clone()),
            Some((command, Err(words))) => {
                // The words are still in the box.
                if asks(&command) {
                    talk.question = None;
                }
                return Err(words);
            }
            Some((_, Ok(()))) | None => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;
    use std::sync::Mutex;

    const HERE: InboxTarget = InboxTarget {
        job: 3,
        version: 1,
        update: None,
    };

    fn chat(turns: usize) -> InboxDiscussion {
        InboxDiscussion {
            revision: "one".into(),
            can_ask: true,
            turns: (0..turns)
                .map(|at| togle_session::InboxTurn {
                    at: at as i64,
                    role: InboxRole::Question,
                    text: "Who is this?".into(),
                    run: None,
                })
                .collect(),
            ..InboxDiscussion::default()
        }
    }

    fn talks() -> (Talks, LetterKey) {
        let key = LetterKey("letter".into());
        let mut talks = Talks::default();
        talks.put(key.clone(), Target::Here(HERE), chat(0));
        (talks, key)
    }

    fn question() -> InboxCommand {
        InboxCommand::Ask {
            revision: "one".into(),
            text: "Who is this?".into(),
            draft: false,
        }
    }

    fn task() -> InboxCommand {
        InboxCommand::CreateTask {
            revision: "one".into(),
            title: None,
        }
    }

    fn idle(talks: &mut Talks, client: &mut Client) -> Vec<Refused> {
        let mut refused = Vec::new();
        Held::until(|| {
            refused.extend(talks.settle(client));
            (!talks.has_input()).then_some(())
        });
        refused
    }

    #[test]
    fn what_someone_does_with_a_letter_goes_out_in_order_and_holds_no_frame() {
        let host = Held::start(|_| Some(Reply::InboxDiscussion(chat(1))));
        let (mut client, _window) = host.client();
        let (mut talks, key) = talks();
        assert!(talks.tell(&mut client, &key, question()).is_ok());
        assert!(talks.tell(&mut client, &key, task()).is_ok());
        Held::until(|| (host.asked().len() == 1).then_some(()));
        for _ in 0..20 {
            assert!(talks.settle(&mut client).is_empty());
            assert!(talks.get(&key).is_some_and(Talk::busy) && talks.has_input());
        }
        // Nobody says that there is a task before there is one.
        assert!(talks.made_tasks().is_empty());
        assert_eq!(host.asked(), ["Inbox"]);
        host.hold(false);
        assert!(idle(&mut talks, &mut client).is_empty());
        assert_eq!(talks.made_tasks(), std::slice::from_ref(&key));
        assert_eq!(talks.view(&key).map(|view| view.turns.len()), Some(1));
        assert_eq!(host.asked(), ["Inbox"; 2]);
    }

    #[test]
    fn a_question_without_an_answer_stays_and_never_goes_out_again() {
        for (answer, words) in [
            (
                Some(Reply::Error("The agent is gone.".into())),
                "The agent is gone.",
            ),
            (None, UNSURE),
        ] {
            let answer = Mutex::new(answer);
            let host = Held::start(move |_| answer.lock().unwrap().take());
            let (mut client, _window) = host.client();
            let (mut talks, key) = talks();
            assert!(talks.tell(&mut client, &key, question()).is_ok());
            host.hold(false);
            let refused = idle(&mut talks, &mut client);
            assert_eq!(refused.len(), 1);
            assert_eq!(refused[0].words, words);
            let talk = talks.get(&key).unwrap();
            assert_eq!(talk.problem(), Some(words));
            let asked = talk.question().map(|asked| asked.text.as_str());
            assert_eq!(asked, Some("Who is this?"));
            assert!(!talk.busy() && talks.settle(&mut client).is_empty());
            assert_eq!(host.asked(), ["Inbox"]);
        }
    }
}
