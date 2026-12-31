//! Sessions of two paired computers that work together. The computer that runs
//! the other session checks its own right on every request and keeps its own
//! record, whatever the asking computer says.
//!
//! The connection also carries terminals and lists. So one computer gets one
//! request at a time and a second between two of them. Reconcile an uncertain
//! send by its durable ID before authorizing another attempt.
mod edge;
#[cfg(test)]
use super::wire;
use super::{
    super::{Host, now_millis, shown},
    Answer, GONE, Kept, Key, Letter, Party, Reach, Receipt, Right, STOPPED, UNKNOWN, line, new_id,
    within,
};
use crate::{
    cli::partner::state_words,
    geni::goals::peer,
    reach_setup::{GoalComputer, GoalRead, in_scope},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_session::collab::{Far as Ask, FarSays, FarSeen, Mailbox, PARTNERS};

/// How long an answer waits for the tool that asked.
const KEPT: Duration = Duration::from_secs(60);
/// Questions of one session that wait at once.
const OPEN: usize = 8;
/// How long the last list of a computer still counts.
const FRESH: Duration = Duration::from_secs(10);
/// Messages that one request asks about.
const FOLLOWED: usize = 32;
/// The bytes of the answers in one reply. A relay takes 256 KiB, and the
/// encryption adds to it.
const BYTES: usize = 48 * 1024;
const SILENT: &str = "That computer did not answer. Try again later.";
const REFUSED: &str = "The other computer did not accept this request. Check that both computers use the current Togle.";
const NO_INPUT: &str =
    "That computer does not allow terminal control. Ordinary agent messages still work.";

const CANNOT_TELL: &str = "Togle cannot check the paired computers now. Send the message again with the same id in a moment.";

/// What another computer said.
#[allow(clippy::large_enum_variant)]
pub(super) enum Heard {
    Says(FarSays),
    /// It takes no such request from this computer, or its Togle is older.
    Denied,
    Silent,
}

enum Reading {
    Real(GoalRead),
    #[cfg(test)]
    Made(wire::Read),
}

impl Reading {
    fn answer(&self) -> Option<Heard> {
        let report = match self {
            Self::Real(read) => read.answer()?,
            #[cfg(test)]
            Self::Made(read) => return read.answer(),
        };
        Some(match report {
            Some(peer::Report::Partners { says }) if says.valid() => Heard::Says(*says),
            Some(_) => Heard::Denied,
            None => Heard::Silent,
        })
    }
}

pub(super) enum Line {
    Real(GoalComputer),
    #[cfg(test)]
    Made(wire::Wire),
}

/// A computer that this one can ask.
pub(super) struct Computer {
    pub id: String,
    /// When it joined.
    pub joined: u64,
    pub name: String,
    pub line: Line,
}

/// What a background request was about.
enum Work {
    Allow {
        from: u64,
        to: Key,
        right: Option<Right>,
    },
    Deliver {
        letter: String,
        answers: bool,
    },
    Follow {
        messages: Vec<String>,
        answers: Vec<(String, Receipt)>,
    },
}

fn follow_page<T>(mut ids: Vec<T>, offset: usize) -> impl Iterator<Item = T> {
    if !ids.is_empty() {
        let start = offset % ids.len();
        ids.rotate_left(start);
    }
    ids.into_iter().take(FOLLOWED)
}

/// The one request that a computer has open, and when the next one may go.
#[derive(Default)]
struct Queue {
    open: Option<(Work, Reading)>,
    next: Option<Instant>,
    /// Requests without an answer, one after the other.
    silent: u32,
    followed: Option<Instant>,
    /// A full mailbox delays that target, never the whole computer.
    full_until: BTreeMap<u64, Instant>,
    deliveries: usize,
    follow_offset: usize,
}

/// A tool that waits for other computers.
struct Wait {
    me: u64,
    made: Instant,
    what: What,
}

enum What {
    Task {
        device: String,
        probe: togle_session::paired_task::Probe,
        read: Reading,
    },
    List {
        /// Each with the id and the name of its computer.
        reads: Vec<(String, String, Reading)>,
        /// The names of the computers that did not answer.
        missing: Vec<String>,
    },
    Progress {
        to: Key,
        read: Reading,
    },
}

#[derive(Default)]
pub(super) struct Far {
    edges: BTreeMap<String, edge::Live>,
    attempts: BTreeMap<(String, u64), edge::Attempt>,
    directory: BTreeMap<u64, String>,
    queues: BTreeMap<String, Queue>,
    waits: BTreeMap<String, Wait>,
    /// What a session may use on a computer, as that one said last.
    seen: BTreeMap<(u64, String), (Instant, Vec<FarSeen>)>,
    /// A right that its computer refused, so it is not asked every second.
    refused: BTreeMap<(u64, Key), (Option<Right>, Instant)>,
    /// What the other computer knows about answers that came from it.
    receipts: BTreeMap<String, Receipt>,
    #[cfg(test)]
    pub(super) wire: Option<wire::Wire>,
}

/// A paired computer that asks, with what its owner allowed.
pub(in crate::server) struct Visitor {
    pub device: String,
    /// When it joined.
    pub joined: u64,
    pub name: String,
    pub folder: Option<crate::reach_setup::SharedFolder>,
    /// It may type into the sessions here.
    pub terminal: bool,
}

fn key(host: &str, session: u64) -> Key {
    Key {
        host: Some(host.to_owned()),
        session,
    }
}

fn refused(text: &str) -> FarSays {
    FarSays::Refused { text: line(text) }
}

/// A session here, the one on another computer and what it may do with it.
type Wanted = Vec<(Party, Key, Right)>;

impl Host {
    fn computers(&self) -> Vec<Computer> {
        #[cfg(test)]
        if let Some(wire) = &self.leading.partners.far.wire {
            return wire.computers();
        }
        let found = self.reach_setup.agent_computers().unwrap_or_default();
        let computer = |line: GoalComputer| Computer {
            id: line.id().to_owned(),
            joined: line.joined(),
            name: shown(&line.name, 120).unwrap_or_else(|| "Computer".into()),
            line: Line::Real(line),
        };
        found.into_iter().map(computer).collect()
    }

    fn ask_far(&self, computer: &Computer, ask: Ask) -> Result<Reading> {
        match &computer.line {
            Line::Real(line) => {
                let query = peer::Query::Partners { ask: Box::new(ask) };
                Ok(Reading::Real(line.start(&self.reach_setup, query)?))
            }
            #[cfg(test)]
            Line::Made(wire) => Ok(Reading::Made(wire.ask(&computer.id, ask))),
        }
    }

    /// A paired computer was removed. Every right between its sessions and
    /// the ones here ends, in both directions, and what still waits goes no
    /// further. Geni work with its agents pauses. When it is paired again, a
    /// person allows everything anew.
    pub(in crate::server) fn partner_computer_left(&mut self, device: &str) -> Result<()> {
        let there = |key: &Key| key.host.as_deref() == Some(device);
        let leads: Vec<(u64, u64)> = self
            .leading
            .book
            .leads()?
            .filter(|(_, team)| !team.paused && team.links.iter().any(|link| there(&link.key)))
            .map(|(lead, team)| (lead, team.revision))
            .collect();
        for (lead, revision) in leads {
            self.leading.book.pause(lead, revision, true)?;
        }
        let book = &mut self.leading.partners.book;
        book.leave(device)?;
        for kept in book.open()? {
            if there(&kept.letter.to.key) {
                let receipt = match kept.letter.receipt {
                    // It may still go in there, and nobody will say so.
                    Receipt::Waiting => Receipt::Unknown,
                    Receipt::Sending if !kept.ready => Receipt::Unknown,
                    _ => Receipt::Withdrawn,
                };
                book.settle(&kept.letter.id, receipt)?;
            }
        }
        let theirs: Vec<String> = book
            .letters()?
            .iter()
            .filter(|kept| there(&kept.letter.from.key))
            .map(|kept| kept.letter.id.clone())
            .collect();
        let far = &mut self.leading.partners.far;
        far.queues.remove(device);
        far.attempts.retain(|(id, _), _| id != device);
        far.edges.retain(|_, live| live.device != device);
        far.waits.retain(|_, wait| match &mut wait.what {
            What::Task { device: to, .. } => to != device,
            What::Progress { to, .. } => !there(to),
            What::List { reads, .. } => {
                reads.retain(|(id, ..)| id != device);
                true
            }
        });
        far.seen.retain(|(_, host), _| host != device);
        far.refused.retain(|(_, key), _| !there(key));
        far.receipts.retain(|id, _| !theirs.contains(id));
        self.settle_letters()
    }

    /// A computer with the same id can be another one: it was removed and
    /// paired again. `keeps` says that something here will depend on it.
    fn meets(&mut self, device: &str, joined: u64, keeps: bool) -> Result<()> {
        let origin = self.reach_setup.mail_origin()?;
        let known = self.leading.partners.book.joined(device)?;
        if known.is_some()
            && (known != Some(joined)
                || self.leading.partners.book.origin(device)?.as_ref() != Some(&origin))
        {
            self.partner_computer_left(device)?;
        }
        let book = &mut self.leading.partners.book;
        if keeps || book.knows(device)? {
            book.join_from(device, joined, &origin)?;
        }
        Ok(())
    }

    /// Another computer can remove one from the group, or it left and joined
    /// again. That ends its rights here. A pass that only ran out ends none of
    /// them. In both cases what still waits goes back.
    pub(in crate::server) fn check_partner_computers(&mut self) {
        let known = self.leading.partners.book.computers().unwrap_or_default();
        if !known.is_empty()
            && let Ok(standing) = self.reach_setup.standing()
        {
            for (device, joined) in known {
                if standing.left(&device, joined) {
                    // The next look tries it again.
                    let _ = self.partner_computer_left(&device);
                }
            }
        }
        let _ = self.settle_letters();
        let _ = self.check_answers();
    }

    /// Recheck the original enrollment before tool pickup or notification.
    pub(super) fn member_now(&mut self, from: &Key) -> Result<bool> {
        let Some(device) = &from.host else {
            return Ok(true);
        };
        let joined = self.leading.partners.book.joined(device)?;
        let standing = self.reach_setup.standing().context(CANNOT_TELL)?;
        Ok(joined.is_some()
            && standing.agent_computer(device, joined)
            && self.leading.partners.book.origin(device)?.as_ref()
                == Some(&self.reach_setup.mail_origin()?))
    }

    pub(super) fn no_answer_from(&mut self, party: &Party) -> Result<Option<String>> {
        if self.member_now(&party.key)? {
            return Ok(None);
        }
        Ok(Some(format!(
            "{} is not paired with this computer now.",
            party.computer
        )))
    }

    /// Tells the sessions here when no answer to their messages can come in
    /// any more, and when one can again.
    pub(super) fn check_answers(&mut self) -> Result<()> {
        let letters = self.leading.partners.book.letters()?.clone();
        let mut computers = BTreeMap::new();
        for kept in &letters {
            let letter = &kept.letter;
            let (Some(device), None) = (&letter.to.key.host, &letter.from.key.host) else {
                continue;
            };
            let waits = !letter.only_receipt
                && (letter.receipt.open() || letter.receipt == Receipt::Received);
            let answered = |other: &Kept| {
                let came = other.letter.receipt.open() || other.letter.receipt == Receipt::Received;
                came && other.letter.answers.as_ref() == Some(&letter.id)
            };
            if !waits || letters.iter().any(answered) {
                continue;
            }
            let why = computers
                .entry(device.clone())
                .or_insert_with(|| self.no_answer_from(&letter.to));
            // While nobody can tell, nothing changes.
            if let Ok(why) = why
                && *why != kept.no_answer
            {
                let why = why.clone();
                let book = &mut self.leading.partners.book;
                book.edit(&letter.id, |kept| kept.no_answer = why)?;
            }
        }
        Ok(())
    }

    /// Whether what this session writes may go to an agent here now. `None`
    /// while nobody can read the group.
    pub(super) fn writes_here(&mut self, from: &Key) -> Result<Option<bool>> {
        let Some(device) = &from.host else {
            return Ok(Some(true));
        };
        let joined = self.leading.partners.book.joined(device)?;
        Ok(self.reach_setup.writes(device, joined).ok())
    }

    /// The rights that sessions here shall have on other computers.
    fn wanted(&mut self) -> Result<Wanted> {
        let read_only = self.workers_read_only();
        let mut wanted = Vec::new();
        let leads = self.leading.book.leads()?;
        let teams: Vec<_> = leads
            .filter(|(_, team)| team.links.iter().any(|link| link.key.host.is_some()))
            .map(|(id, team)| (id, team.clone()))
            .collect();
        for (id, team) in teams {
            if !self.leads_now(id, &team) {
                continue;
            }
            let Ok(own) = self.own_party(id) else {
                continue;
            };
            for link in team.links.iter().filter(|link| link.key.host.is_some()) {
                let right = within(super::of_link(link.read_only), read_only);
                wanted.push((own.clone(), link.key.clone(), right));
            }
        }
        let grants = self.leading.partners.book.grants()?.iter();
        let grants: Vec<_> = grants
            .filter(|grant| grant.from.key.host.is_none() && grant.to.key.host.is_some())
            .cloned()
            .collect();
        for grant in grants {
            if self.leading.book.lead(grant.from.key.session)?.is_none() {
                wanted.push((grant.from, grant.to.key, within(grant.right, read_only)));
            }
        }
        Ok(wanted)
    }

    /// The directory is address data, independent of any old progress grant.
    /// Recheck progress on the receiving host even when a listing is cached.
    pub(super) fn reaches_far(&mut self, me: u64, found: &mut Vec<Reach>) -> Result<()> {
        let partners = &mut self.leading.partners;
        let told = partners.book.told()?;
        for ((_, host), (_, rows)) in partners.far.seen.iter().filter(|((id, _), _)| *id == me) {
            for row in rows {
                let there = key(host, row.party.key.session);
                let existing = found.iter_mut().find(|r| r.party.key == there);
                let ending =
                    existing.is_none() && told.iter().any(|t| t.from == me && t.to == there);
                let reach = Reach {
                    party: Party {
                        key: there,
                        ..row.party.clone()
                    },
                    project: row.project.clone(),
                    right: row.may,
                    can_read_progress: row.can_read_progress && !ending,
                };
                if let Some(old) = existing {
                    *old = reach;
                } else {
                    found.push(reach);
                }
            }
        }
        Ok(())
    }

    pub(super) fn far_state(&self, me: u64, key: &Key) -> (String, Mailbox) {
        let host = key.host.clone().unwrap_or_default();
        let seen = self.leading.partners.far.seen.get(&(me, host));
        let row = seen.and_then(|(at, rows)| {
            rows.iter()
                .find(|row| row.party.key.session == key.session)
                .map(|row| (at, row))
        });
        match row {
            Some((at, row)) if at.elapsed() < FRESH => {
                let valid = row.may == Right::Send && row.can_reply && row.mailbox_only;
                let mailbox = if valid || !row.mailbox.accepts() {
                    row.mailbox
                } else {
                    Mailbox::Unavailable
                };
                (row.state.clone(), mailbox)
            }
            _ => ("offline".into(), Mailbox::Unavailable),
        }
    }

    /// Whether its computer has not confirmed what the window shows.
    pub(super) fn unconfirmed(&mut self, me: u64, to: &Key, may: Option<Right>) -> Result<bool> {
        if to.host.is_none() {
            return Ok(false);
        }
        let may = may.map(|right| within(right, self.workers_read_only()));
        let mut told = self.leading.partners.book.told()?.iter();
        let told = told.find(|told| told.from == me && told.to == *to);
        Ok(told.map(|told| told.right) != may)
    }

    fn keep_waiting(&mut self, me: u64, what: What) -> Result<Answer> {
        let waits = &mut self.leading.partners.far.waits;
        waits.retain(|_, wait| wait.made.elapsed() < KEPT);
        let open = waits.values().filter(|wait| wait.me == me).count();
        ensure!(
            open < OPEN,
            "Wait for the answers to the earlier calls first."
        );
        let ticket = new_id()?;
        let made = Instant::now();
        waits.insert(ticket.clone(), Wait { me, made, what });
        Ok(Answer::Wait { ticket })
    }

    pub(super) fn list_partners(&mut self, me: u64) -> Result<Answer> {
        self.directory_for(me, FRESH)
    }
    fn directory_for(&mut self, me: u64, fresh: Duration) -> Result<Answer> {
        let mut reads = Vec::new();
        let mut missing = Vec::new();
        for computer in self.computers() {
            self.meets(&computer.id, computer.joined, true)?;
            let seen = &self.leading.partners.far.seen;
            let seen = seen.get(&(me, computer.id.clone()));
            if seen.is_some_and(|(at, _)| at.elapsed() < fresh) {
                continue;
            }
            // A line that is busy now reads like a computer that is away.
            match self.ask_far(&computer, Ask::Sessions { session: me }) {
                Ok(read) => reads.push((computer.id, computer.name, read)),
                Err(_) => missing.push(computer.name),
            }
        }
        if reads.is_empty() {
            return Ok(Answer::Sessions {
                sessions: self.partners_seen(me)?,
                leading: self.teams_led(me)?,
                missing,
            });
        }
        self.keep_waiting(me, What::List { reads, missing })
    }

    pub(super) fn progress_far(
        &mut self,
        me: u64,
        host: &str,
        of: u64,
        cursor: Option<String>,
    ) -> Result<Answer> {
        let computers = self.computers();
        let computer = computers.iter().find(|computer| computer.id == host);
        let computer = computer.context(SILENT)?;
        let session = me;
        let ask = Ask::Progress {
            session,
            of,
            cursor,
        };
        let read = self.ask_far(computer, ask)?;
        self.keep_waiting(
            me,
            What::Progress {
                to: key(host, of),
                read,
            },
        )
    }

    pub(super) fn far_answer(&mut self, me: u64, ticket: &str) -> Result<Answer> {
        const LOST: &str = "Call the tool again.";
        let far = &mut self.leading.partners.far;
        far.waits.retain(|_, wait| wait.made.elapsed() < KEPT);
        let wait = far.waits.get_mut(ticket).filter(|wait| wait.me == me);
        let wait = wait.context(LOST)?;
        let mut heard = Vec::new();
        match &mut wait.what {
            What::Task { probe, read, .. } => {
                ensure!(
                    wait.made.elapsed() < Duration::from_secs(10),
                    edge::UNVERIFIED
                );
                let Some(answer) = read.answer() else {
                    return Ok(Answer::Wait {
                        ticket: ticket.into(),
                    });
                };
                let probe = probe.clone();
                far.waits.remove(ticket);
                return self.probe_answer(me, probe, answer);
            }
            What::Progress { to, read } => {
                let Some(answer) = read.answer() else {
                    return Ok(Answer::Wait {
                        ticket: ticket.to_owned(),
                    });
                };
                let to = to.clone();
                far.waits.remove(ticket);
                // The person may have revoked this link during the request.
                ensure!(
                    self.reaches(me)?
                        .iter()
                        .any(|r| r.party.key == to && r.can_read_progress),
                    UNKNOWN
                );
                return Ok(match answer {
                    Heard::Says(FarSays::Progress(progress)) => Answer::Progress(progress),
                    Heard::Says(FarSays::Refused { text }) => Answer::Refused { text },
                    Heard::Says(_) | Heard::Denied => Answer::Refused {
                        text: REFUSED.into(),
                    },
                    Heard::Silent => Answer::Refused {
                        text: SILENT.into(),
                    },
                });
            }
            What::List { reads, missing } => {
                let mut open = Vec::new();
                for (id, name, read) in reads.drain(..) {
                    match read.answer() {
                        Some(Heard::Says(FarSays::Sessions { mut sessions })) => {
                            // A directory refresh must preserve this computer's
                            // trusted pairing label, including in later replies.
                            for row in &mut sessions {
                                row.party.computer.clone_from(&name);
                            }
                            heard.push((id, sessions));
                        }
                        // It has nothing for this computer.
                        Some(Heard::Says(_) | Heard::Denied) => {}
                        Some(Heard::Silent) => missing.push(name),
                        None => open.push((id, name, read)),
                    }
                }
                *reads = open;
            }
        }
        let over = match &wait.what {
            What::List { reads, missing } if reads.is_empty() => Some(missing.clone()),
            _ => None,
        };
        for (id, sessions) in heard {
            self.saw(me, &id, sessions)?;
        }
        let Some(missing) = over else {
            return Ok(Answer::Wait {
                ticket: ticket.to_owned(),
            });
        };
        self.leading.partners.far.waits.remove(ticket);
        Ok(Answer::Sessions {
            sessions: self.partners_seen(me)?,
            leading: self.teams_led(me)?,
            missing,
        })
    }

    /// A computer said what a session here may use there. What it no longer
    /// names has ended, also when a person allowed it here.
    fn saw(&mut self, me: u64, host: &str, sessions: Vec<FarSeen>) -> Result<()> {
        let book = &mut self.leading.partners.book;
        let has = |to: &Key| {
            let mut rows = sessions.iter();
            rows.any(|row| row.party.key.session == to.session && row.can_read_progress)
        };
        let told = book.told()?.iter().filter(|told| {
            told.from == me && told.to.host.as_deref() == Some(host) && !has(&told.to)
        });
        let gone: Vec<Key> = told.map(|told| told.to.clone()).collect();
        for to in gone {
            // The link of a Geni session stays as it was told, so nobody
            // allows it again over the head of that person.
            if book.right(&Key::here(me), &to)?.is_some() {
                book.end(&Key::here(me), &to)?;
                book.tell(me, &to, None)?;
            }
        }
        let far = &mut self.leading.partners.far;
        let place = (me, host.to_owned());
        far.seen.insert(place, (Instant::now(), sessions));
        Ok(())
    }

    /// The message waits in the book until its computer gets it.
    pub(super) fn send_far(&mut self, _letter: &Letter) -> Receipt {
        Receipt::Sending
    }

    /// Once a second: one step for every computer that has something to do.
    pub(super) fn tick_far(&mut self) -> Result<()> {
        let wanted = self.wanted()?;
        let book = &mut self.leading.partners.book;
        let far_letters = book.letters()?.iter().any(|kept| {
            kept.letter.to.key.host.is_some() && kept.letter.receipt != Receipt::Withdrawn
        });
        let awaiting_reply = book
            .old_routes()?
            .iter()
            .any(|route| route.to.key.host.is_some());
        if wanted.is_empty() && !far_letters && !awaiting_reply && book.told()?.is_empty() {
            return Ok(());
        }
        let computers = self.computers();
        // A person at the other computer can allow it alone. Its answer comes
        // in only from the computer that joined before the question went out.
        let book = &mut self.leading.partners.book;
        let sending: Vec<Key> = book
            .letters()?
            .iter()
            .filter(|kept| kept.letter.receipt == Receipt::Sending)
            .map(|kept| kept.letter.to.key.clone())
            .collect();
        for computer in &computers {
            let there = |to: &Key| to.host.as_deref() == Some(computer.id.as_str());
            let keeps = wanted.iter().any(|(_, to, _)| there(to)) || sending.iter().any(there);
            self.meets(&computer.id, computer.joined, keeps)?;
        }
        // Without what ended with a former computer.
        let wanted = self.wanted()?;
        for computer in computers {
            let mut queue = {
                let queues = &mut self.leading.partners.far.queues;
                queues.remove(&computer.id).unwrap_or_default()
            };
            let result = self.step(&computer, &mut queue, &wanted);
            let queues = &mut self.leading.partners.far.queues;
            queues.insert(computer.id.clone(), queue);
            result?;
        }
        Ok(())
    }

    fn step(&mut self, computer: &Computer, queue: &mut Queue, wanted: &Wanted) -> Result<()> {
        if let Some((_, read)) = &queue.open {
            let Some(heard) = read.answer() else {
                return Ok(());
            };
            let Some((work, _)) = queue.open.take() else {
                return Ok(());
            };
            let silent = matches!(heard, Heard::Silent);
            queue.silent = if silent { queue.silent + 1 } else { 0 };
            let pause = match queue.silent {
                0 => 1,
                1 => 5,
                2 => 15,
                3 => 30,
                _ => 60,
            };
            queue.next = Some(Instant::now() + Duration::from_secs(pause));
            if let (
                Work::Deliver { letter, .. },
                Heard::Says(FarSays::Receipt {
                    receipt: Receipt::Sending,
                }),
            ) = (&work, &heard)
                && let Some(item) = self.leading.partners.book.letter(letter)?
            {
                queue.full_until.insert(
                    item.letter.to.key.session,
                    Instant::now() + Duration::from_secs(5),
                );
            }
            self.worked(&computer.id, work, heard)?;
            return Ok(());
        }
        if queue.next.is_some_and(|next| next > Instant::now()) {
            return Ok(());
        }
        queue.full_until.retain(|_, until| *until > Instant::now());
        let Some((work, ask)) = self.next_work(computer, queue, wanted)? else {
            return Ok(());
        };
        match &work {
            Work::Follow { messages, .. } => {
                queue.followed = Some(Instant::now());
                queue.deliveries = 0;
                queue.follow_offset = queue.follow_offset.wrapping_add(messages.len());
            }
            Work::Deliver { letter, .. } => {
                // Record the attempt before transport. A crash or a silent
                // peer can only lead to an ID inquiry, never a blind resend.
                ensure!(
                    self.leading
                        .partners
                        .book
                        .edit(letter, |kept| kept.ready = false)?,
                    "Message is no longer ready."
                );
                queue.deliveries = queue.deliveries.saturating_add(1);
            }
            Work::Allow { .. } => {}
        }
        match self.ask_far(computer, ask) {
            Ok(read) => queue.open = Some((work, read)),
            // The line is busy. The work is still there a moment later.
            Err(_) => queue.next = Some(Instant::now() + Duration::from_secs(5)),
        }
        Ok(())
    }

    fn next_work(
        &mut self,
        computer: &Computer,
        queue: &Queue,
        wanted: &Wanted,
    ) -> Result<Option<(Work, Ask)>> {
        let there = |to: &Key| to.host.as_deref() == Some(computer.id.as_str());
        let origin = self.reach_setup.mail_origin()?;
        let partners = &mut self.leading.partners;
        let told = partners.book.told()?;
        // An end goes first.
        let ended = told.iter().find(|told| {
            there(&told.to)
                && !wanted
                    .iter()
                    .any(|(from, to, _)| from.key.session == told.from && *to == told.to)
        });
        if let Some(told) = ended {
            let (from, to) = (told.from, told.to.clone());
            let party = Party {
                key: Key::here(from),
                title: "Session".into(),
                provider: togle_session::Provider::Codex,
                computer: "Computer".into(),
            };
            let session = to.session;
            return Ok(Some((
                Work::Allow {
                    from,
                    to,
                    right: None,
                },
                Ask::Allow {
                    from: party,
                    to: session,
                    right: None,
                },
            )));
        }
        for (from, to, right) in wanted.iter().filter(|(_, to, _)| there(to)) {
            let session = from.key.session;
            let known = told.iter().find(|t| t.from == session && t.to == *to);
            if known.map(|told| told.right) == Some(*right) {
                continue;
            }
            let refused = partners.far.refused.get(&(session, to.clone()));
            let again = Duration::from_secs(5 * 60);
            if refused.is_some_and(|(asked, at)| *asked == Some(*right) && at.elapsed() < again) {
                continue;
            }
            return Ok(Some((
                Work::Allow {
                    from: session,
                    to: to.clone(),
                    right: Some(*right),
                },
                Ask::Allow {
                    from: from.clone(),
                    to: to.session,
                    right: Some(*right),
                },
            )));
        }
        let letters = partners.book.letters()?.clone();
        let mut deliver = None;
        for kept in &letters {
            let letter = &kept.letter;
            if letter.receipt != Receipt::Sending
                || !kept.ready
                || !there(&letter.to.key)
                || queue.full_until.contains_key(&letter.to.key.session)
            {
                continue;
            }
            if !self.still_allowed(letter)? {
                let book = &mut self.leading.partners.book;
                book.settle(&letter.id, Receipt::Withdrawn)?;
                continue;
            }
            let mut going = letter.clone();
            going.from.key.host = None;
            going.to.key.host = None;
            deliver = Some((
                Work::Deliver {
                    letter: letter.id.clone(),
                    answers: letter.answers.is_some(),
                },
                Ask::Deliver {
                    letter: Box::new(going),
                },
            ));
            break;
        }
        // Alternate a sustained stream of sends with receipt checks.
        if queue.deliveries < 4 && deliver.is_some() {
            return Ok(deliver);
        }
        // What waits there, and what may still be answered.
        let now = now_millis();
        let mut newest = 0;
        // Rotate a single ring of unresolved sends, waiting receipts and
        // retained reply routes. A full pending page cannot starve replies.
        let mut inquiries: Vec<_> = letters
            .iter()
            .rev()
            .filter(|kept| {
                let letter = &kept.letter;
                there(&letter.to.key)
                    && kept.origin.as_ref() == Some(&origin)
                    && kept.membership == Some(computer.joined)
                    && (letter.receipt == Receipt::Waiting
                        || letter.receipt == Receipt::Sending && !kept.ready
                        || matches!(letter.receipt, Receipt::Received | Receipt::Unknown)
                            && !letter.only_receipt)
            })
            .map(|kept| (&kept.letter.id, kept.letter.at))
            .collect();
        inquiries.extend(
            self.leading
                .partners
                .book
                .old_routes()?
                .iter()
                .filter(|route| {
                    there(&route.to.key)
                        && route.origin.as_ref() == Some(&origin)
                        && route.membership == Some(computer.joined)
                })
                .map(|route| (&route.id, route.at)),
        );
        let messages: Vec<_> = follow_page(inquiries, queue.follow_offset)
            .map(|(id, at)| {
                newest = newest.max(at);
                id.clone()
            })
            .collect();
        let known = &self.leading.partners.far.receipts;
        let answers: Vec<(String, Receipt)> = letters
            .iter()
            .filter(|kept| there(&kept.letter.from.key) && kept.letter.answers.is_some())
            .filter(|kept| known.get(&kept.letter.id) != Some(&kept.letter.receipt))
            // Pending replies may be acknowledged well after the recent
            // conversation window, especially after a reconnect.
            .filter(|kept| {
                kept.origin.as_ref() == Some(&origin) && kept.membership == Some(computer.joined)
            })
            .map(|kept| (kept.letter.id.clone(), kept.letter.receipt.clone()))
            .take(FOLLOWED)
            .collect();
        if messages.is_empty() && answers.is_empty() {
            return Ok(deliver);
        }
        let pause = match now.saturating_sub(newest) {
            0..120_000 => 4,
            120_000..3_600_000 => 20,
            _ => 120,
        };
        let followed = queue.followed.map(|at| at.elapsed());
        if followed.is_some_and(|passed| passed < Duration::from_secs(pause)) {
            return Ok(deliver);
        }
        Ok(Some((
            Work::Follow {
                messages: messages.clone(),
                answers: answers.clone(),
            },
            Ask::Follow { messages, answers },
        )))
    }

    /// A lost response leaves the durable send pending for reconciliation.
    fn worked(&mut self, host: &str, work: Work, heard: Heard) -> Result<()> {
        let partners = &mut self.leading.partners;
        match (work, heard) {
            (_, Heard::Silent) => {}
            (Work::Allow { from, to, right }, Heard::Says(FarSays::Done)) => {
                partners.far.refused.remove(&(from, to.clone()));
                partners.far.seen.remove(&(from, host.to_owned()));
                partners.book.tell(from, &to, right)?;
            }
            (Work::Allow { from, to, right }, _) => {
                if right.is_none() {
                    // It has no such right, or none that this one could use.
                    partners.book.tell(from, &to, None)?;
                } else {
                    let refused = &mut partners.far.refused;
                    refused.insert((from, to), (right, Instant::now()));
                }
            }
            (Work::Deliver { letter, .. }, Heard::Says(FarSays::Receipt { receipt })) => {
                if receipt == Receipt::Sending {
                    // The receiver explicitly declined admission for now.
                    partners.book.edit(&letter, |kept| {
                        if kept.letter.receipt == Receipt::Sending {
                            kept.ready = true;
                        }
                    })?;
                } else {
                    partners.book.settle(&letter, receipt)?;
                }
            }
            // The other computer comes for an answer itself.
            (Work::Deliver { answers: true, .. }, _) => {}
            (Work::Deliver { letter, .. }, Heard::Says(FarSays::Refused { text })) => {
                partners.book.settle(&letter, Receipt::Refused { text })?;
            }
            (Work::Deliver { letter, .. }, _) => {
                let text = REFUSED.into();
                partners.book.settle(&letter, Receipt::Refused { text })?;
            }
            (
                Work::Follow { messages, answers },
                Heard::Says(FarSays::Followed {
                    receipts,
                    absent,
                    answers: came,
                }),
            ) => {
                partners.far.receipts.extend(answers);
                for id in &messages {
                    let known = receipts.iter().find(|(other, _)| other == id);
                    let receipt = match known {
                        Some((_, Receipt::Sending | Receipt::Held { .. })) => continue,
                        Some((_, receipt)) => receipt.clone(),
                        None => {
                            // Silence, omitted rows and an expired dedup window
                            // prove nothing. Only an intact ledger can rearm.
                            if absent.contains(id) {
                                partners.book.edit(id, |kept| {
                                    if kept.letter.receipt == Receipt::Sending
                                        && kept.letter.to.key.host.as_deref() == Some(host)
                                    {
                                        kept.ready = true;
                                    }
                                })?;
                            }
                            continue;
                        }
                    };
                    if receipt == Receipt::Received {
                        partners.book.confirm_arrival(id)?;
                    } else {
                        partners.book.settle(id, receipt)?;
                    }
                }
                for letter in came {
                    if letter
                        .answers
                        .as_ref()
                        .is_some_and(|id| messages.contains(id))
                    {
                        self.take_answer(host, letter, None)?;
                    }
                }
            }
            (Work::Follow { .. }, _) => {}
        }
        Ok(())
    }

    /// A retry must be the same immutable envelope in the same enrollment.
    /// Locally resolved titles, clocks and current receipt may differ.
    fn prior_delivery(&mut self, letter: &Letter) -> Result<Option<Receipt>> {
        let book = &mut self.leading.partners.book;
        let Some(previous) = book.letter(&letter.id)?.cloned() else {
            return Ok(None);
        };
        let prior = &previous.letter;
        ensure!(
            prior.from.key == letter.from.key
                && prior.to.key == letter.to.key
                && prior.answers == letter.answers
                && prior.only_receipt == letter.only_receipt
                && prior.text == letter.text
                && previous.membership
                    == book.joined(letter.from.key.host.as_deref().context(UNKNOWN)?)?
                && previous.membership.is_some()
                && previous.origin.as_ref() == Some(&self.reach_setup.mail_origin()?),
            UNKNOWN
        );
        Ok(Some(prior.receipt.clone()))
    }

    /// An answer that another computer kept for a session here.
    fn take_answer(
        &mut self,
        host: &str,
        mut letter: Letter,
        terminal: Option<bool>,
    ) -> Result<Receipt> {
        letter.from.key.host = Some(host.to_owned());
        letter.to.key.host = None;
        if let Some(receipt) = self.prior_delivery(&letter)? {
            return Ok(receipt);
        }
        let book = &mut self.leading.partners.book;
        let id = letter.answers.as_deref().unwrap_or_default();
        let first = if let Some(kept) = book.letter(id)? {
            let eligible = !kept.letter.only_receipt
                && matches!(
                    kept.letter.receipt,
                    Receipt::Sending | Receipt::Waiting | Receipt::Received | Receipt::Unknown
                );
            eligible.then(|| super::ReplyRoute::from(kept))
        } else {
            book.old_route(id)?.cloned()
        };
        let answers = first
            .filter(|first| first.from.key == letter.to.key && first.to.key == letter.from.key);
        let unknown = || Receipt::Refused {
            text: super::UNKNOWN_MESSAGE.into(),
        };
        let Some(first) = answers else {
            return Ok(unknown());
        };
        // A new answer has no durable row yet. Its immutable parent supplies
        // both endpoints and their original enrollment below.
        if !self.member_now(&letter.from.key)? {
            return Ok(unknown());
        }
        if !self.endpoints_allowed(
            &first.from.key,
            &first.to.key,
            first.membership,
            first.origin.as_deref(),
        )? {
            return Ok(unknown());
        }
        self.leading.partners.book.confirm_arrival(&first.id)?;
        // The original conversation supplies the parties. A peer cannot
        // rename either end of an answer.
        letter.from = first.to;
        letter.to = first.from;
        // A reply can also arrive when an earlier sender polls the other
        // computer. Reconstruct local terminal access for that path.
        let can_type = match terminal {
            Some(allowed) => allowed,
            None => self.reply_terminal(&letter)?,
        };
        self.keep_and_queue(letter, can_type)
    }

    fn reply_terminal(&mut self, letter: &Letter) -> Result<bool> {
        let Some((row, _)) = self.record(letter.to.key.session) else {
            return Ok(false);
        };
        let Some(device) = &letter.from.key.host else {
            return Ok(false);
        };
        let joined = self.leading.partners.book.joined(device)?;
        let standing = self.reach_setup.standing()?;
        Ok(standing
            .agent_folder(device, joined)
            .is_some_and(|folder| in_scope(&row, &folder))
            && self.writes_here(&letter.from.key)? == Some(true))
    }

    fn keep_and_queue(&mut self, mut letter: Letter, can_type: bool) -> Result<Receipt> {
        if self.leading.partners.book.received_before(&letter.id)? {
            return Ok(Receipt::Unknown);
        }
        let to = letter.to.key.session;
        if !self.record(to).is_some_and(|(_, running)| running) {
            return Ok(Receipt::Refused {
                text: STOPPED.into(),
            });
        }
        if !self.cli.get(&to).is_some_and(|j| j.accepts_agent_mail()) {
            return Ok(Receipt::Refused {
                text: super::NO_INBOX.into(),
            });
        }
        letter.at = now_millis();
        letter.receipt = Receipt::Waiting;
        let book = &mut self.leading.partners.book;
        let stored = if !can_type || letter.only_receipt {
            book.add_to_inbox(letter, "")
        } else {
            if book.full(&letter.to.key)? {
                return Ok(Receipt::Sending);
            }
            book.add_for_tool(letter, "", super::Wake::Quiet)
        };
        // Until the receiver commits, the sender still owns the durable
        // copy. Back off and retry the same ID, just as for a full mailbox.
        Ok(if stored.is_ok() {
            Receipt::Waiting
        } else {
            Receipt::Sending
        })
    }

    /// Whether a paired computer may know about a session here.
    fn shows(&mut self, visitor: &Visitor, id: u64) -> bool {
        let groups = self.groups.read().cloned();
        groups.is_ok_and(|groups| self.stands(&groups, id))
            && self.record(id).is_some_and(|(row, _)| {
                visitor
                    .folder
                    .as_ref()
                    .is_some_and(|folder| in_scope(&row, folder))
            })
    }

    /// One request of a paired computer. Its own words never say who asks.
    pub(in crate::server) fn serve_partner(&mut self, visitor: &Visitor, ask: Ask) -> FarSays {
        // The relay authenticates the device. Check its current enrollment
        // again before even listing names or returning a receipt.
        let valid = self
            .reach_setup
            .standing()
            .is_ok_and(|s| s.agent_computer(&visitor.device, Some(visitor.joined)));
        if !valid {
            return refused(UNKNOWN);
        }
        let keeps = matches!(
            &ask,
            Ask::TaskV1 { .. } | Ask::Allow { right: Some(_), .. } | Ask::Deliver { .. }
        );
        let says = self
            .meets(&visitor.device, visitor.joined, keeps)
            .and_then(|()| self.partner_of(visitor, ask))
            .unwrap_or_else(|error| refused(&error.to_string()));
        if says.valid() {
            says
        } else {
            refused("Could not show this session.")
        }
    }

    fn partner_of(&mut self, visitor: &Visitor, ask: Ask) -> Result<FarSays> {
        let asker = |session| key(&visitor.device, session);
        match ask {
            Ask::TaskV1 { probe } => self.probe_edge(visitor, probe),
            Ask::Sessions { session } => {
                let mut ids = std::collections::BTreeSet::new();
                let jobs = crate::server::active_sessions(&self.jobs);
                ids.extend(self.cli.keys().copied().filter(|id| !jobs.contains(id)));
                ids.extend(
                    self.leading
                        .partners
                        .book
                        .grants()?
                        .iter()
                        .filter(|g| g.from.key == asker(session))
                        .map(|g| g.to.key.session),
                );
                let mut sessions = Vec::new();
                for id in ids.into_iter().take(PARTNERS) {
                    if let Some(row) = self.shown_to(visitor, &asker(session), id)? {
                        sessions.push(row);
                    }
                }
                Ok(FarSays::Sessions { sessions })
            }
            Ask::Progress {
                session,
                of,
                cursor,
            } => {
                let right = self.right_between(&asker(session), &Key::here(of))?;
                ensure!(right.is_some() && self.shows(visitor, of), UNKNOWN);
                let journal = self.cli.get(&of).context(STOPPED)?;
                Ok(FarSays::Progress(journal.progress(cursor.as_deref())?))
            }
            Ask::Deliver { letter } => self.take_letter(visitor, *letter),
            Ask::Follow { messages, answers } => self.follow(visitor, &messages, answers),
            Ask::Allow { from, to, right } => {
                let from = Party {
                    key: asker(from.key.session),
                    computer: shown(&visitor.name, 120).unwrap_or_else(|| "Computer".into()),
                    title: shown(&from.title, 180).unwrap_or_else(|| "Agent".into()),
                    provider: from.provider,
                };
                let Some(right) = right else {
                    let book = &mut self.leading.partners.book;
                    book.end(&from.key, &Key::here(to))?;
                    self.settle_letters()?;
                    return Ok(FarSays::Done);
                };
                ensure!(self.shows(visitor, to), GONE);
                ensure!(right == Right::Read || visitor.terminal, NO_INPUT);
                let own = self.own_party(to)?;
                self.leading.partners.book.allow(from, own, right)?;
                self.settle_letters()?;
                Ok(FarSays::Done)
            }
        }
    }

    fn shown_to(&mut self, visitor: &Visitor, from: &Key, id: u64) -> Result<Option<FarSeen>> {
        let grant = self.right_between(from, &Key::here(id))?;
        let can_read_progress = grant.is_some() && self.shows(visitor, id);
        let groups = self.groups.read()?.clone();
        if !self.stands(&groups, id) {
            return Ok(None);
        }
        let Some((party, project)) = self.party(&groups, id) else {
            return Ok(None);
        };
        let Some((row, runs)) = self.record(id) else {
            return Ok(None);
        };
        if !runs && !can_read_progress {
            return Ok(None);
        }
        let mailbox = self
            .cli
            .get(&id)
            .filter(|_| runs)
            .map(|j| j.mailbox())
            .unwrap_or_default();
        let can_reply = mailbox.accepts();
        let attempt = if can_reply && self.shows(visitor, id) {
            self.worker_attempt(visitor, id).ok()
        } else {
            None
        };
        Ok(Some(FarSeen {
            attempt,
            party,
            project,
            state: state_words(!runs, row.agent_status).into(),
            mailbox,
            may: if can_reply { Right::Send } else { Right::Read },
            can_read_progress,
            mailbox_only: can_reply,
            can_reply,
        }))
    }

    /// A message for a session here. It is checked and kept here, and it goes
    /// in once, however often it comes.
    fn take_letter(&mut self, visitor: &Visitor, mut letter: Letter) -> Result<FarSays> {
        ensure!(letter.valid(), "This message cannot be read.");
        letter.from.key.host = Some(visitor.device.clone());
        letter.from.computer = shown(&visitor.name, 120).unwrap_or_else(|| "Computer".into());
        letter.to.key.host = None;
        self.settle_letters()?;
        let says = |receipt| Ok(FarSays::Receipt { receipt });
        let can_type = visitor.terminal
            && self.shows(visitor, letter.to.key.session)
            && self.writes_here(&letter.from.key)? == Some(true);
        if letter.answers.is_some() {
            return says(self.take_answer(&visitor.device, letter, Some(can_type))?);
        }
        let to = letter.to.key.session;
        if let Some(receipt) = self.prior_delivery(&letter)? {
            return says(receipt);
        }
        let groups = self.groups.read()?.clone();
        ensure!(
            self.stands(&groups, to) && !crate::server::active_sessions(&self.jobs).contains(&to),
            UNKNOWN
        );
        letter.to = self.own_party(to)?;
        says(self.keep_and_queue(letter, can_type)?)
    }

    /// What became of the messages of a computer, and the answers to them.
    fn follow(
        &mut self,
        visitor: &Visitor,
        messages: &[String],
        known: Vec<(String, Receipt)>,
    ) -> Result<FarSays> {
        ensure!(
            messages.len() <= FOLLOWED && known.len() <= FOLLOWED,
            "Too many messages at once."
        );
        self.settle_letters()?;
        let device = Some(visitor.device.as_str());
        let origin = self.reach_setup.mail_origin()?;
        for (id, receipt) in known {
            let book = &mut self.leading.partners.book;
            let kept = book.letter(&id)?;
            let theirs = kept.is_some_and(|kept| {
                let letter = &kept.letter;
                letter.to.key.host.as_deref() == device
                    && kept.origin.as_ref() == Some(&origin)
                    && kept.membership == Some(visitor.joined)
                    && letter.answers.is_some()
                    && matches!(letter.receipt, Receipt::Sending | Receipt::Waiting)
            });
            if theirs && !matches!(receipt, Receipt::Sending | Receipt::Held { .. }) {
                book.settle(&id, receipt)?;
            }
        }
        let letters = self.leading.partners.book.letters()?.clone();
        let mut receipts = Vec::new();
        let mut absent = Vec::new();
        let mut answers = Vec::new();
        let mut size = 0;
        for id in messages {
            let mut own = letters.iter().map(|kept| &kept.letter);
            let letter =
                own.find(|letter| letter.id == *id && letter.from.key.host.as_deref() == device);
            if let Some(letter) = letter
                && self.still_allowed(letter)?
            {
                receipts.push((id.clone(), letter.receipt.clone()));
            } else if let Some(route) = self.leading.partners.book.old_route(id)?.cloned()
                && route.from.key.host.as_deref() == device
                && route.membership == Some(visitor.joined)
                && self.endpoints_allowed(
                    &route.from.key,
                    &route.to.key,
                    route.membership,
                    route.origin.as_deref(),
                )?
            {
                receipts.push((
                    id.clone(),
                    if route.received {
                        Receipt::Received
                    } else {
                        Receipt::Unknown
                    },
                ));
            } else if self.leading.partners.book.definitely_absent(id)? {
                absent.push(id.clone());
            }
        }
        for kept in &letters {
            let letter = &kept.letter;
            let wanted = letter
                .answers
                .as_ref()
                .is_some_and(|id| messages.contains(id))
                && letter.to.key.host.as_deref() == device
                && letter.receipt == Receipt::Sending;
            if !wanted || !self.still_allowed(letter)? {
                continue;
            }
            size += letter.text.len() + 1_024;
            if size > BYTES {
                break;
            }
            let mut going = letter.clone();
            going.from.key.host = None;
            going.to.key.host = None;
            answers.push(going);
        }
        Ok(FarSays::Followed {
            receipts,
            absent,
            answers,
        })
    }
}

#[cfg(test)]
mod tests;
