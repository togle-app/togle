//! Changes that wait for a person. A review shows what will happen and on
//! which computer. It can be used once, by the one who asked, for a short
//! time, and only while everything in it is still as shown.
use super::{
    Host, Question, Row, Told, Work,
    agents::Delegation,
    log::Note,
    meetings::Preparation,
    question::{Need, Viewer},
    tasks::NewTask,
    told,
};
#[cfg(feature = "reach-setup")]
use crate::geni::goals::remote::Ordered;
use crate::geni::goals::{Sessions, act::Act, planning::clean_text};
use anyhow::Result;
use std::time::{Duration, Instant};
use togle_session::{
    Action, FromDevice, PairedReply, Reply,
    geni_work::{CHANGED, Decision, Place, Response, Review, Setting, Show},
    goals::GoalTarget,
    memory,
    skills::SkillCommand,
};

const LIFETIME: Duration = Duration::from_secs(15 * 60);
const MOST: usize = 64;
/// Another computer that has not answered after this did not confirm.
const WAIT: Duration = Duration::from_secs(20);
/// The longest time that Geni leaves YOLO on.
const YOLO: Duration = Duration::from_secs(10 * 60);
pub(super) const YOLO_TIME: &str = "Automatic approval ends with this turn or after 10 minutes.";

/// One act in one session, bound to the state that the review showed.
#[derive(Clone)]
pub(super) struct Order {
    pub target: GoalTarget,
    pub turn: Option<String>,
    pub title: String,
    pub host: String,
    pub act: Act,
}

impl Order {
    pub fn new(row: &Row, act: Act) -> Self {
        Self {
            target: row.target().clone(),
            turn: row.marks.turn.clone(),
            title: row.session.title.clone(),
            host: row.host.clone(),
            act,
        }
    }
}

pub(super) enum Change {
    Sessions(Vec<Order>),
    /// The requests of the usual controls, with the versions of the review.
    Actions(Vec<Action>),
    Task(NewTask),
    /// A private brief for a meeting.
    Prepare(Box<Preparation>),
    Delegate(Box<Delegation>),
    Memory(memory::Command),
    Skill(SkillCommand),
    /// The window that asked changes it.
    Setting(Setting),
}

/// A proposed change with its review. The host gives it a number when the
/// answer is ready.
pub(super) struct Draft {
    pub review: Review,
    pub change: Change,
    /// What a person reads after the change, and what Activity keeps.
    pub done: String,
    pub note: Option<Note>,
    /// Needed again when the review is applied.
    pub need: Need,
}

pub(super) struct Held {
    pub viewer: Viewer,
    context: String,
    since: Instant,
    draft: Draft,
}

/// YOLO that Geni turned on.
pub(super) struct Allowed {
    session: u64,
    pid: u32,
    until: Instant,
    /// The phone that asked for it. It ends with the right of the phone.
    devices: Vec<FromDevice>,
}

/// Something that another computer has not answered yet.
pub(super) struct Waiting {
    pub viewer: Viewer,
    context: String,
    since: Instant,
    what: Pending,
}

pub(super) enum Pending {
    #[cfg(feature = "reach-setup")]
    Acts {
        draft: Box<Draft>,
        sent: Vec<(Order, Ordered)>,
        done: Vec<Order>,
        failed: Vec<(Order, String)>,
    },
    #[cfg(feature = "reach-setup")]
    Session(crate::geni::goals::remote::Reading),
    /// The computers say first how their sessions are now.
    #[cfg(feature = "reach-setup")]
    Wish(togle_session::geni_work::Wish),
    #[cfg(feature = "reach-setup")]
    Start { draft: Box<Draft>, sent: Ordered },
}

pub(super) fn expire(work: &mut Work) {
    work.reviews
        .retain(|_, held| held.since.elapsed() < LIFETIME);
    work.waits
        .retain(|_, wait| wait.since.elapsed() < WAIT + WAIT);
}

fn put_words(change: &mut Change, words: &str) -> Result<()> {
    let short = |most: usize| {
        let text = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || text.chars().count() > most {
            return Err(told(format!("Enter up to {most} characters.")));
        }
        if crate::credentials::contains_secret(&text) {
            return Err(told("Leave credentials out."));
        }
        Ok(text)
    };
    match change {
        Change::Sessions(orders) => {
            check_message(words)?;
            for order in orders {
                match &mut order.act {
                    Act::Send { text } | Act::Interrupt { text } | Act::Answer { text, .. } => {
                        *text = words.trim().to_owned();
                    }
                    _ => {}
                }
            }
        }
        Change::Delegate(work) => {
            check_message(words)?;
            work.text = words.trim().to_owned();
        }
        Change::Task(task) => task.title = short(160)?,
        Change::Memory(memory::Command::Preference { text, .. }) => {
            *text = short(memory::NOTE_LIMIT)?;
        }
        Change::Actions(_)
        | Change::Prepare(_)
        | Change::Memory(_)
        | Change::Skill(_)
        | Change::Setting(_) => {}
    }
    Ok(())
}

/// A message is plain words. A command belongs into the agent's own box,
/// where a person sees what it does.
pub(super) fn check_message(text: &str) -> Result<()> {
    if text.trim_start().starts_with('/') {
        return Err(told("Run agent commands directly in the session."));
    }
    clean_text(text).map_err(|error| told(error.to_string()))
}

impl Draft {
    /// Adds what the person changed in the review.
    fn decide(&mut self, decision: &Decision) -> Result<()> {
        if self.review.words.is_some()
            && let Some(words) = &decision.words
        {
            put_words(&mut self.change, words)?;
        }
        match &mut self.change {
            Change::Delegate(work) => work.pick(&decision.picks)?,
            Change::Prepare(work) => work.pick(&decision.picks)?,
            _ => {}
        }
        if self.review.choose
            && let Change::Sessions(orders) = &mut self.change
        {
            let mut index = 0;
            orders.retain(|_| {
                index += 1;
                !decision.skip.contains(&(index - 1))
            });
            if orders.is_empty() {
                return Err(told("Choose at least one session."));
            }
        }
        Ok(())
    }

    /// The part of a review that could not be carried out.
    fn left(mut self, failed: Vec<Order>) -> Self {
        self.review
            .sessions
            .retain(|row| failed.iter().any(|order| order.target.same(&row.target)));
        if let Some(words) = &mut self.review.words
            && let Some(text) = failed.first().and_then(|order| order.act.text())
        {
            words.value = text.to_owned();
        }
        self.change = Change::Sessions(failed);
        self
    }
}

impl Change {
    /// The part of Togle that shows the review.
    fn place(&self) -> Option<Place> {
        match self {
            Self::Sessions(_) => None,
            Self::Delegate(work) => work.scheduled().then_some(Place::Todo),
            Self::Task(_) => Some(Place::Todo),
            Self::Prepare(_) => Some(Place::Meetings),
            Self::Memory(_) | Self::Skill(_) | Self::Setting(_) => Some(Place::Settings),
            Self::Actions(actions) => match actions.first()? {
                Action::SaveMeeting { .. }
                | Action::SetMeetingSources { .. }
                | Action::PrepareMeeting { .. } => Some(Place::Meetings),
                Action::ChangeAgentGroups { .. }
                | Action::Inbox { .. }
                | Action::SetInboxHandled { .. } => None,
                _ => Some(Place::Todo),
            },
        }
    }
}

impl Host {
    /// Someone who compares two agents or stops one reads what they said
    /// last. A turn that still runs has no final reply in its row.
    fn quote_agents(&mut self, question: &Question, draft: &mut Draft) {
        let Change::Sessions(orders) = &draft.change else {
            return;
        };
        let mut said = |target: &GoalTarget| {
            let position = question.position(target)?;
            let words = question.rows[position].detail.clone();
            let sessions = Sessions {
                journals: &self.cli,
                groups: self.groups.read().ok()?,
                active_jobs: Default::default(),
            };
            let terminal = question.rights.allow(Need::Terminal);
            let local = target.host.is_none() && self.cli.contains_key(&target.session);
            let detail = local.then(|| sessions.detail(target.session, terminal, None));
            let last = detail.and_then(|detail| super::log::last_words(&detail.ok()?));
            last.or(words)
        };
        if let [order] = orders.as_slice()
            && matches!(order.act, Act::Stop)
        {
            draft.review.said = said(&order.target);
        }
        if let Some(keep) = &mut draft.review.keep {
            keep.said = said(&keep.session.target);
        }
    }

    /// Gives a review its number. The oldest one goes when there are many.
    pub(super) fn hold(&mut self, question: &Question, mut draft: Draft) -> Result<Review> {
        self.quote_agents(question, &mut draft);
        expire(&mut self.geni_work);
        let reviews = &mut self.geni_work.reviews;
        if reviews.len() >= MOST
            && let Some(oldest) = reviews
                .iter()
                .min_by_key(|(_, held)| held.since)
                .map(|(ticket, _)| ticket.clone())
        {
            reviews.remove(&oldest);
        }
        draft.review.ticket = crate::geni::new_context()?;
        draft.review.geni = crate::computer::label();
        draft.review.place = draft.change.place();
        let review = draft.review.clone();
        reviews.insert(
            review.ticket.clone(),
            Held {
                viewer: question.viewer.clone(),
                context: question.context.clone(),
                since: Instant::now(),
                draft,
            },
        );
        Ok(review)
    }

    pub(super) fn discard_review(&mut self, question: &Question, ticket: &str) {
        let own = |viewer: &Viewer| *viewer == question.viewer;
        self.geni_work
            .reviews
            .retain(|id, held| id != ticket || !own(&held.viewer));
        self.geni_work
            .waits
            .retain(|id, wait| id != ticket || !own(&wait.viewer));
    }

    pub(super) fn apply_review(
        &mut self,
        question: &mut Question,
        ticket: &str,
        decision: &Decision,
    ) -> Result<Response> {
        let own = self.geni_work.reviews.get(ticket).is_some_and(|held| {
            held.viewer == question.viewer
                && held.context == question.context
                && held.since.elapsed() < LIFETIME
        });
        let Some(mut held) = self.geni_work.reviews.remove(ticket).filter(|_| own) else {
            return Err(told(CHANGED));
        };
        // It only offers the session, so there is nothing to carry out.
        if held.draft.review.confirm.is_empty() {
            self.geni_work.reviews.insert(ticket.to_owned(), held);
            return Err(told("Open the session to decide."));
        }
        // An empty message is the person's to correct. The review stays.
        if let Err(error) = question
            .require(held.draft.need)
            .and_then(|()| held.draft.decide(decision))
        {
            self.geni_work.reviews.insert(ticket.to_owned(), held);
            return Err(error);
        }
        self.carry_out_draft(question, held.draft)
    }

    fn carry_out_draft(&mut self, question: &mut Question, draft: Draft) -> Result<Response> {
        let mut draft = draft;
        let change = std::mem::replace(&mut draft.change, Change::Actions(Vec::new()));
        // Notes, tasks and settings belong to the person. The rest makes
        // agents work.
        if let Change::Sessions(_) | Change::Delegate(_) | Change::Actions(_) = &change
            && let Some(why) = self.control.read_only()
        {
            return Err(told(why));
        }
        match change {
            Change::Sessions(orders) => self.carry_out_orders(question, draft, orders),
            Change::Delegate(work) => self.start_delegation(question, draft, &work),
            Change::Task(task) => {
                self.save_new_task(question.viewer.client(), task)
                    .map_err(|error| reviewed(&error))?;
                Ok(self.finished(draft))
            }
            Change::Prepare(work) => {
                self.save_preparation(question.viewer.client(), *work)
                    .map_err(|error| reviewed(&error))?;
                Ok(self.finished(draft))
            }
            Change::Actions(actions) => {
                for action in actions {
                    let reply = self
                        .request(question.viewer.client(), action)
                        .map_err(|error| reviewed(&error))?;
                    if let Reply::Error(message) = reply {
                        return Err(told(crate::credentials::redacted(&message, 240)));
                    }
                }
                Ok(self.finished(draft))
            }
            Change::Memory(command) => {
                self.geni
                    .memory_for(&question.context, command, true)
                    .map_err(|error| reviewed(&error))?;
                Ok(self.finished(draft))
            }
            Change::Skill(command) => {
                self.geni
                    .skills(command)
                    .map_err(|error| reviewed(&error))?;
                Ok(self.finished(draft))
            }
            Change::Setting(setting) => {
                let Response::Done { text, show, .. } = self.finished(draft) else {
                    return Err(told(CHANGED));
                };
                Ok(Response::Done {
                    text,
                    show,
                    setting: Some(setting),
                })
            }
        }
    }

    pub(super) fn finished(&mut self, draft: Draft) -> Response {
        let show = draft.note.as_ref().and_then(|note| {
            note.session
                .clone()
                .map(|target| Show::Session { target })
                .or_else(|| note.show.clone())
        });
        if let Some(note) = draft.note {
            self.note_work(note);
        }
        Response::Done {
            text: draft.done,
            show,
            setting: None,
        }
    }

    fn carry_out_orders(
        &mut self,
        question: &mut Question,
        draft: Draft,
        orders: Vec<Order>,
    ) -> Result<Response> {
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        #[cfg(feature = "reach-setup")]
        let mut sent = Vec::new();
        for order in orders {
            #[cfg(feature = "reach-setup")]
            if order.target.host.is_some() {
                match self.act_there(question, &order) {
                    Ok(wait) => sent.push((order, wait)),
                    Err(error) => failed.push((order, error.to_string())),
                }
                continue;
            }
            match self.act_here(question, &order) {
                Ok(()) => done.push(order),
                Err(error) => failed.push((order, words(&error))),
            }
        }
        #[cfg(feature = "reach-setup")]
        if !sent.is_empty() {
            let draft = Box::new(draft);
            return self.wait_for(
                question,
                Pending::Acts {
                    draft,
                    sent,
                    done,
                    failed,
                },
            );
        }
        self.acted(question, draft, done, failed)
    }

    /// Every act that happened goes to Activity. The rest stays in a review.
    fn acted(
        &mut self,
        question: &Question,
        draft: Draft,
        done: Vec<Order>,
        failed: Vec<(Order, String)>,
    ) -> Result<Response> {
        for order in &done {
            let detail = format!("{} · {}", order.title, order.host);
            self.note_work(Note {
                session: Some(order.target.clone()),
                ..Note::new(order.act.done(), detail)
            });
        }
        let total = done.len() + failed.len();
        let Some((_, why)) = failed.first() else {
            let text = match done.as_slice() {
                [order] => order.act.done().to_owned(),
                _ => draft.done,
            };
            return Ok(Response::Done {
                text,
                show: match done.as_slice() {
                    [order] => Some(Show::Session {
                        target: order.target.clone(),
                    }),
                    _ => None,
                },
                setting: None,
            });
        };
        if total == 1 {
            return Err(told(why.clone()));
        }
        if done.is_empty() {
            return Err(told(
                "The questions no longer match. Review them separately.",
            ));
        }
        let left = failed.into_iter().map(|(order, _)| order).collect();
        let mut draft = draft.left(left);
        draft.review.notes.insert(
            0,
            format!(
                "Answered {} of {total}. Review the remaining sessions.",
                done.len()
            ),
        );
        let review = Box::new(self.hold(question, draft)?);
        Ok(Response::Review { review })
    }

    fn act_here(&mut self, question: &Question, order: &Order) -> Result<()> {
        let row = self.current(question, &order.target)?;
        let turn = !order.act.needs_turn() || row.marks.turn == order.turn;
        if *row.target() != order.target || !turn {
            return Err(told("The session changed since this review opened."));
        }
        let devices = self.asking(&question.viewer)?;
        let session = order.target.session;
        self.carry_out(session, &order.act, &question.name, None, devices.clone())?;
        if matches!(order.act, Act::Yolo { enabled: true, .. }) {
            self.watch_yolo(session, devices);
        }
        Ok(())
    }

    /// `end_yolo` turns it off again, also when a device that asked for it
    /// loses its right.
    pub(in crate::server) fn watch_yolo(&mut self, session: u64, devices: Vec<FromDevice>) {
        if let Some(pid) = self.cli.get(&session).map(|journal| journal.session.pid) {
            self.geni_work.yolo.push(Allowed {
                session,
                pid,
                until: Instant::now() + YOLO,
                devices,
            });
        }
    }

    /// The paired phone that an order comes from. It needs its right until the
    /// agent has the order.
    fn asking(&mut self, viewer: &Viewer) -> Result<Vec<FromDevice>> {
        match viewer {
            Viewer::Window(_) => Ok(Vec::new()),
            #[cfg(feature = "reach-setup")]
            Viewer::Phone { device, .. } => self
                .reach_setup
                .with_phone(device, |_, peer| Ok(vec![peer.sender()])),
        }
    }

    /// One checked act in an agent of this computer, for a person here or on
    /// a paired device.
    pub(super) fn carry_out(
        &mut self,
        session: u64,
        act: &Act,
        name: &str,
        origin: Option<PairedReply>,
        devices: Vec<FromDevice>,
    ) -> Result<()> {
        self.ensure_job_idle(session)?;
        let journal = self.journal(session)?;
        // Read before the check. A command that comes after it stays for a
        // person.
        let seen = matches!(act, Act::Yolo { enabled: true, .. }).then(|| journal.waiting());
        journal.still_asks(act).map_err(told)?;
        let number = |text: &str| text.parse::<u64>().map_err(|_| told(CHANGED));
        let action = match act {
            Act::Answer { request, text, .. } => {
                let (request, question) = request.split_once(':').ok_or_else(|| told(CHANGED))?;
                let answers = [(question.to_owned(), text.clone())];
                self.admit(false)?;
                return self.journal(session)?.answer(number(request)?, &answers);
            }
            Act::Decide { request, allow, .. } => Action::CodexDecide {
                session,
                request: number(request)?,
                allow: *allow,
                always: false,
                // `still_asks` checked it.
                mark: None,
            },
            Act::Yolo { enabled, .. } => Action::SetCodexYolo {
                session,
                enabled: *enabled,
                version: self.journal(session)?.chat().yolo.version,
                seen,
            },
            act => return self.journal(session)?.act(act, name, origin, devices),
        };
        self.request(u64::MAX, action)?;
        // The review has a note of its own.
        if let Act::Decide { .. } = act {
            self.journal(session)?.take_decisions();
        }
        Ok(())
    }

    /// YOLO ends with the turn that it was turned on for.
    pub(super) fn end_yolo(&mut self) {
        let allowed = std::mem::take(&mut self.geni_work.yolo);
        let off = Act::Yolo {
            enabled: false,
            seals: Vec::new(),
        };
        for item in allowed {
            let Some(journal) = self
                .cli
                .get(&item.session)
                .filter(|journal| journal.session.pid == item.pid)
            else {
                continue;
            };
            let chat = journal.chat();
            if !chat.yolo.enabled || chat.disconnected {
                continue;
            }
            let runs = chat.working || chat.asks.is_some() || chat.can_interrupt;
            let lost = !item.devices.is_empty() && self.lost_yolo(&item.devices);
            let over = Instant::now() >= item.until || !runs || lost;
            // A failed attempt stays in the list for the next second.
            if !over
                || self
                    .carry_out(item.session, &off, "", None, Vec::new())
                    .is_err()
            {
                self.geni_work.yolo.push(item);
            }
        }
    }

    #[cfg(feature = "reach-setup")]
    fn lost_yolo(&mut self, devices: &[FromDevice]) -> bool {
        // While nobody can tell, it ends with the turn or its time.
        let Ok(standing) = self.reach_setup.standing() else {
            return false;
        };
        let access = &mut self.reach_setup.access;
        devices
            .iter()
            .any(|from| matches!(standing.approves(access, from), Ok(false)))
    }

    #[cfg(not(feature = "reach-setup"))]
    fn lost_yolo(&mut self, _: &[FromDevice]) -> bool {
        true
    }

    #[cfg(feature = "reach-setup")]
    pub(super) fn wait_for(&mut self, question: &Question, what: Pending) -> Result<Response> {
        expire(&mut self.geni_work);
        if self.geni_work.waits.len() >= MOST {
            return Err(told("Other computers are busy. Try again in a moment."));
        }
        let ticket = crate::geni::new_context()?;
        self.geni_work.waits.insert(
            ticket.clone(),
            Waiting {
                viewer: question.viewer.clone(),
                context: question.context.clone(),
                since: Instant::now(),
                what,
            },
        );
        Ok(Response::Checking { ticket })
    }

    pub(super) fn check_wait(&mut self, question: &mut Question, ticket: &str) -> Result<Response> {
        let own =
            self.geni_work.waits.get(ticket).is_some_and(|wait| {
                wait.viewer == question.viewer && wait.context == question.context
            });
        let Some(wait) = self.geni_work.waits.remove(ticket).filter(|_| own) else {
            return Err(told(CHANGED));
        };
        self.continue_wait(question, ticket, wait)
    }

    #[cfg(not(feature = "reach-setup"))]
    fn continue_wait(&mut self, _: &mut Question, _: &str, wait: Waiting) -> Result<Response> {
        match wait.what {}
    }

    #[cfg(feature = "reach-setup")]
    fn continue_wait(
        &mut self,
        question: &mut Question,
        ticket: &str,
        mut wait: Waiting,
    ) -> Result<Response> {
        let late = wait.since.elapsed() >= WAIT;
        let checking = || {
            Ok(Response::Checking {
                ticket: ticket.to_owned(),
            })
        };
        match wait.what {
            Pending::Session(reading) => match reading.poll() {
                Some(detail) => self.session_page(question, detail.map_err(shown)?),
                None if late => Err(told("The computer did not answer. Try again.")),
                None => {
                    wait.what = Pending::Session(reading);
                    self.geni_work.waits.insert(ticket.to_owned(), wait);
                    checking()
                }
            },
            Pending::Wish(wish) => {
                question.late = late;
                if self.look_again(question, WAIT) {
                    return self.prepare_wish(question, wish);
                }
                wait.what = Pending::Wish(wish);
                self.geni_work.waits.insert(ticket.to_owned(), wait);
                checking()
            }
            Pending::Start { draft, sent } => match sent.poll() {
                Some(Ok(target)) => {
                    let mut draft = *draft;
                    if let Some(note) = &mut draft.note {
                        note.session = target;
                    }
                    Ok(self.finished(draft))
                }
                Some(Err(why)) => Err(told(why)),
                None => {
                    wait.what = Pending::Start { draft, sent };
                    self.geni_work.waits.insert(ticket.to_owned(), wait);
                    checking()
                }
            },
            Pending::Acts {
                draft,
                sent,
                mut done,
                mut failed,
            } => {
                let mut open = Vec::new();
                for (order, ordered) in sent {
                    match ordered.poll() {
                        None => open.push((order, ordered)),
                        Some(Ok(_)) => done.push(order),
                        Some(Err(why)) => failed.push((order, why)),
                    }
                }
                if open.is_empty() {
                    return self.acted(question, *draft, done, failed);
                }
                wait.what = Pending::Acts {
                    draft,
                    sent: open,
                    done,
                    failed,
                };
                self.geni_work.waits.insert(ticket.to_owned(), wait);
                checking()
            }
        }
    }

    #[cfg(feature = "reach-setup")]
    fn act_there(&mut self, question: &Question, order: &Order) -> Result<Ordered> {
        let host = order.target.host.as_deref().unwrap_or_default();
        let computer = self
            .geni_work
            .fleet
            .computer(question.viewer.phone(), host)
            .ok_or_else(|| told(format!("{} is not connected.", order.host)))?
            .clone();
        Ordered::act(
            &self.reach_setup,
            &computer,
            &order.target,
            order.turn.clone(),
            &question.name,
            order.act.clone(),
        )
        .map_err(shown)
    }
}

/// Errors of the usual controls say what a person can do about them.
fn reviewed(error: &anyhow::Error) -> anyhow::Error {
    told(words(error))
}

#[cfg(feature = "reach-setup")]
fn shown(error: anyhow::Error) -> anyhow::Error {
    told(words(&error))
}

fn words(error: &anyhow::Error) -> String {
    match error.downcast_ref::<Told>() {
        Some(told) => told.0.clone(),
        None => crate::credentials::redacted(&error.to_string(), 240),
    }
}

/// The parts that every review has.
pub(super) fn review(title: &str, button: &str, runs_on: &str) -> Review {
    Review {
        title: title.into(),
        button: button.into(),
        confirm: title.into(),
        runs_on: runs_on.into(),
        geni: crate::computer::label(),
        ..Review::default()
    }
}

/// A change that the usual controls of this computer make too.
pub(super) fn action(
    review: Review,
    need: Need,
    done: &str,
    note: Option<Note>,
    actions: Vec<Action>,
) -> Draft {
    Draft {
        review,
        change: Change::Actions(actions),
        done: done.into(),
        note,
        need,
    }
}

#[cfg(test)]
#[test]
fn an_answer_of_a_review_reaches_the_agent_once() -> Result<()> {
    use crate::cli::scripted::{Cli, Mode};
    let root = tempfile::tempdir()?;
    let cli = Cli::new(Mode::Working);
    let (mut host, _program) = crate::server::interactive::host_with(root.path(), cli)?;
    let ask = serde_json::json!({"questions": [
        {"question": "Which one?", "options": [{"label": "First"}]}]});
    let request = host.cli[&7].asks_for("AskUserQuestion", ask);
    let answer = Act::Answer {
        request: format!("{request}:0"),
        text: "First".into(),
        seal: None,
    };
    host.carry_out(7, &answer, "", None, Vec::new())?;
    assert!(host.cli[&7].chat().pending.is_empty());
    assert!(host.carry_out(7, &answer, "", None, Vec::new()).is_err());
    Ok(())
}
