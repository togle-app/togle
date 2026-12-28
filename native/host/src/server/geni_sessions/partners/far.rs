//! Sessions of two paired computers that work together. The computer that runs
//! the other session checks its own right on every request and keeps its own
//! record, whatever the asking computer says.
//!
//! The connection also carries terminals and lists. So one computer gets one
//! request at a time and a second between two of them. A message that got no
//! answer goes out again with the same id, and its computer takes it once.
#[cfg(test)]
use super::wire;
use super::{
    super::{Host, now_millis, shown},
    ANSWERS, Answer, GONE, Kept, Key, Letter, Party, READ_ONLY, Reach, Receipt, Right, STOPPED,
    UNKNOWN, line, new_id, within,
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
use togle_session::{
    FromDevice,
    collab::{Far as Ask, FarSays, FarSeen, PARTNERS, RATE},
};

/// How long an answer waits for the tool that asked.
const KEPT: Duration = Duration::from_secs(60);
/// Questions of one session that wait at once.
const OPEN: usize = 8;
/// How long the last list of a computer still counts.
const FRESH: Duration = Duration::from_secs(10);
/// A message that nobody confirmed in this time has an unknown end.
const GIVES_UP: u64 = 24 * 60 * 60 * 1_000;
/// How long the answers to a message are looked for.
const ANSWERS_COME: u64 = 6 * 60 * 60 * 1_000;
/// Messages that one request asks about.
const FOLLOWED: usize = 32;
/// The bytes of the answers in one reply. A relay takes 256 KiB, and the
/// encryption adds to it.
const BYTES: usize = 48 * 1024;
const SILENT: &str = "That computer did not answer. Try again later.";
const REFUSED: &str =
    "That computer refused. It has to share chats with this one and needs the newest Togle.";
const NO_INPUT: &str = "That computer allows no terminal input from this one, so it takes no messages. The person can allow it under Devices there.";

/// Both computers show this one, so it names neither of them "this".
const NO_WAY_IN: &str = "The receiving computer allows no terminal input from the sending one. The person can turn on “Allow terminal input” there under Settings → Devices & access.";
const CANNOT_TELL: &str = "Togle cannot check the paired computers now. Send the message again with the same id in a moment.";

/// What another computer said.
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

/// The one request that a computer has open, and when the next one may go.
#[derive(Default)]
struct Queue {
    open: Option<(Work, Reading)>,
    next: Option<Instant>,
    /// Requests without an answer, one after the other.
    silent: u32,
    followed: Option<Instant>,
}

/// A tool that waits for other computers.
struct Wait {
    me: u64,
    made: Instant,
    what: What,
}

enum What {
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
    pub folder: crate::reach_setup::SharedFolder,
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
        let found = self.reach_setup.goal_computers(None).unwrap_or_default();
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
        far.waits.retain(|_, wait| match &mut wait.what {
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
        let known = self.leading.partners.book.joined(device)?;
        if known.is_some_and(|known| known != joined) {
            self.partner_computer_left(device)?;
        }
        let book = &mut self.leading.partners.book;
        if keeps || book.knows(device)? {
            book.join(device, joined)?;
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

    /// Why an answer from this session cannot come in now. It types into an
    /// agent here, so its computer needs that right. An error says that nobody
    /// can tell.
    pub(super) fn no_answer_from(&mut self, party: &Party) -> Result<Option<String>> {
        let Some(device) = &party.key.host else {
            return Ok(None);
        };
        if self.writes_here(&party.key)?.context(CANNOT_TELL)? {
            return Ok(None);
        }
        let computer = &party.computer;
        let paired = self.reach_setup.standing().context(CANNOT_TELL)?;
        Ok(Some(if paired.has(device) {
            format!(
                "{computer} may not type on this computer, so no answer can arrive. The person can turn on “Allow terminal input” for it here under Settings → Devices & access."
            )
        } else {
            format!(
                "{computer} is not paired with this computer now, so no answer can arrive. The person can pair it again under Settings → Devices & access."
            )
        }))
    }

    /// Tells the sessions here when no answer to their messages can come in
    /// any more, and when one can again.
    pub(super) fn check_answers(&mut self) -> Result<()> {
        let now = now_millis();
        let letters = self.leading.partners.book.letters()?.clone();
        let mut computers = BTreeMap::new();
        for kept in &letters {
            let letter = &kept.letter;
            let (Some(device), None) = (&letter.to.key.host, &letter.from.key.host) else {
                continue;
            };
            let waits = !letter.only_receipt
                && (letter.receipt.open() || letter.receipt == Receipt::Received)
                && now.saturating_sub(letter.at) < ANSWERS_COME;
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

    /// The paired computer of a session, as it was when it got its right. It
    /// needs its access until the agent has what it wrote. No phone stands
    /// behind a message, because a phone has no sessions.
    pub(super) fn computer_of(&mut self, from: &Key) -> Result<Option<FromDevice>> {
        let Some(device) = &from.host else {
            return Ok(None);
        };
        // An answer comes in on the right of the question. It types into an
        // agent like every other message, so it needs this right too.
        ensure!(self.writes_here(from)? != Some(false), NO_WAY_IN);
        let joined = self.leading.partners.book.joined(device)?;
        Ok(Some(FromDevice {
            device: device.clone(),
            membership: joined.context(UNKNOWN)?,
        }))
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

    /// Adds what other computers allowed, and lowers what they lowered.
    pub(super) fn reaches_far(&mut self, me: u64, found: &mut Vec<Reach>) -> Result<()> {
        let leads = self.leading.book.lead(me)?.is_some();
        let partners = &mut self.leading.partners;
        let told = partners.book.told()?;
        let rows = partners.far.seen.iter().filter(|((id, _), _)| *id == me);
        for ((_, host), (at, rows)) in rows {
            if at.elapsed() >= FRESH {
                continue;
            }
            for row in rows {
                let there = key(host, row.party.key.session);
                if let Some(reach) = found.iter_mut().find(|reach| reach.party.key == there) {
                    reach.right = reach.right.min(row.may);
                    continue;
                }
                // Someone took it back here, and its computer does not know
                // that yet. A Geni session has its links and no more.
                let ended = told.iter().any(|told| told.from == me && told.to == there);
                if leads || ended {
                    continue;
                }
                found.push(Reach {
                    party: Party {
                        key: there,
                        ..row.party.clone()
                    },
                    project: row.project.clone(),
                    right: row.may,
                    by_lead: false,
                });
            }
        }
        Ok(())
    }

    pub(super) fn far_state(&self, me: u64, key: &Key) -> (String, bool) {
        let host = key.host.clone().unwrap_or_default();
        let seen = self.leading.partners.far.seen.get(&(me, host));
        let row = seen
            .filter(|(at, _)| at.elapsed() < FRESH)
            .and_then(|(_, rows)| {
                let mut rows = rows.iter();
                rows.find(|row| row.party.key.session == key.session)
            });
        row.map_or(("offline".into(), false), |row| {
            (row.state.clone(), row.can_reply)
        })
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
        let mut reads = Vec::new();
        let mut missing = Vec::new();
        for computer in self.computers() {
            let seen = &self.leading.partners.far.seen;
            let seen = seen.get(&(me, computer.id.clone()));
            if seen.is_some_and(|(at, _)| at.elapsed() < FRESH) {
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
            What::Progress { to, read } => {
                let Some(answer) = read.answer() else {
                    return Ok(Answer::Wait {
                        ticket: ticket.to_owned(),
                    });
                };
                let to = to.clone();
                far.waits.remove(ticket);
                // The person may have revoked this link during the request.
                ensure!(self.right_between(&Key::here(me), &to)?.is_some(), UNKNOWN);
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
                        Some(Heard::Says(FarSays::Sessions { sessions })) => {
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
            missing,
        })
    }

    /// A computer said what a session here may use there. What it no longer
    /// names has ended, also when a person allowed it here.
    fn saw(&mut self, me: u64, host: &str, sessions: Vec<FarSeen>) -> Result<()> {
        let book = &mut self.leading.partners.book;
        let has = |to: &Key| {
            let mut rows = sessions.iter();
            rows.any(|row| row.party.key.session == to.session)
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
        if wanted.is_empty() && !far_letters && book.told()?.is_empty() {
            return Ok(());
        }
        self.end_old()?;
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
            self.worked(&computer.id, work, heard)?;
            return Ok(());
        }
        if queue.next.is_some_and(|next| next > Instant::now()) {
            return Ok(());
        }
        let Some((work, ask)) = self.next_work(computer, queue, wanted)? else {
            return Ok(());
        };
        if matches!(work, Work::Follow { .. }) {
            queue.followed = Some(Instant::now());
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
        for kept in &letters {
            let letter = &kept.letter;
            if letter.receipt != Receipt::Sending || !there(&letter.to.key) {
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
            return Ok(Some((
                Work::Deliver {
                    letter: letter.id.clone(),
                    answers: letter.answers.is_some(),
                },
                Ask::Deliver {
                    letter: Box::new(going),
                },
            )));
        }
        // What waits there, and what may still be answered.
        let now = now_millis();
        let mut newest = 0;
        let mut messages = Vec::new();
        for kept in letters
            .iter()
            .rev()
            .filter(|kept| there(&kept.letter.to.key))
        {
            let letter = &kept.letter;
            let young = now.saturating_sub(letter.at) < ANSWERS_COME && !letter.only_receipt;
            let follows =
                letter.receipt == Receipt::Waiting || letter.receipt == Receipt::Received && young;
            if follows && messages.len() < FOLLOWED {
                newest = newest.max(letter.at);
                messages.push(letter.id.clone());
            }
        }
        let known = &self.leading.partners.far.receipts;
        let answers: Vec<(String, Receipt)> = letters
            .iter()
            .filter(|kept| there(&kept.letter.from.key) && kept.letter.answers.is_some())
            .filter(|kept| known.get(&kept.letter.id) != Some(&kept.letter.receipt))
            .filter(|kept| now.saturating_sub(kept.letter.at) < ANSWERS_COME)
            .map(|kept| (kept.letter.id.clone(), kept.letter.receipt.clone()))
            .take(FOLLOWED)
            .collect();
        if messages.is_empty() && answers.is_empty() {
            return Ok(None);
        }
        let pause = match now.saturating_sub(newest) {
            0..120_000 => 4,
            120_000..3_600_000 => 20,
            _ => 120,
        };
        let followed = queue.followed.map(|at| at.elapsed());
        if followed.is_some_and(|passed| passed < Duration::from_secs(pause)) {
            return Ok(None);
        }
        Ok(Some((
            Work::Follow {
                messages: messages.clone(),
                answers: answers.clone(),
            },
            Ask::Follow { messages, answers },
        )))
    }

    /// Takes the answer to a background request. No answer never counts as
    /// one: the same request goes out again.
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
                if receipt != Receipt::Sending {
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
                    answers: came,
                }),
            ) => {
                partners.far.receipts.extend(answers);
                for id in &messages {
                    let known = receipts.iter().find(|(other, _)| other == id);
                    let receipt = match known {
                        Some((_, Receipt::Sending | Receipt::Held { .. })) => continue,
                        Some((_, receipt)) => receipt.clone(),
                        None => Receipt::Unknown,
                    };
                    partners.book.settle(id, receipt)?;
                }
                for letter in came {
                    if letter
                        .answers
                        .as_ref()
                        .is_some_and(|id| messages.contains(id))
                    {
                        self.take_answer(host, letter)?;
                    }
                }
            }
            (Work::Follow { .. }, _) => {}
        }
        Ok(())
    }

    /// An answer that another computer kept for a session here.
    fn take_answer(&mut self, host: &str, mut letter: Letter) -> Result<Receipt> {
        let book = &mut self.leading.partners.book;
        letter.from.key.host = Some(host.to_owned());
        letter.to.key.host = None;
        if let Some(kept) = book.letter(&letter.id)? {
            // The sender of the known one is the same computer, or nobody
            // learns anything.
            let same = kept.letter.from.key == letter.from.key;
            return Ok(if same {
                kept.letter.receipt.clone()
            } else {
                Receipt::Unknown
            });
        }
        let first = letter.answers.clone().unwrap_or_default();
        let first = book.letter(&first)?.cloned();
        let answers = first.filter(|first| {
            first.letter.from.key == letter.to.key
                && first.letter.to.key == letter.from.key
                && !first.letter.only_receipt
                && matches!(
                    first.letter.receipt,
                    Receipt::Sending | Receipt::Waiting | Receipt::Received
                )
        });
        let unknown = || Receipt::Refused {
            text: super::UNKNOWN_MESSAGE.into(),
        };
        let Some(first) = answers else {
            return Ok(unknown());
        };
        if book.answers(&letter.from.key, &first.letter.id)? >= ANSWERS
            || !self.still_allowed(&letter)?
        {
            return Ok(unknown());
        }
        // The original conversation supplies the parties. A peer cannot
        // rename either end of an answer.
        letter.from = first.letter.to;
        letter.to = first.letter.from;
        self.keep_and_queue(letter)
    }

    fn keep_and_queue(&mut self, mut letter: Letter) -> Result<Receipt> {
        if self.leading.partners.book.received_before(&letter.id)? {
            return Ok(Receipt::Unknown);
        }
        letter.at = now_millis();
        letter.receipt = Receipt::Sending;
        let id = letter.id.clone();
        self.leading.partners.book.add(letter.clone(), "")?;
        let receipt = self.put_in_queue(&letter);
        self.leading.partners.book.settle(&id, receipt.clone())?;
        Ok(receipt)
    }

    /// Nobody confirmed these for a day.
    fn end_old(&mut self) -> Result<()> {
        let now = now_millis();
        let letters = self.leading.partners.book.letters()?.iter();
        let old: Vec<String> = letters
            .filter(|kept| {
                kept.letter.to.key.host.is_some()
                    && matches!(kept.letter.receipt, Receipt::Sending | Receipt::Waiting)
                    && now.saturating_sub(kept.letter.at) > GIVES_UP
            })
            .map(|kept| kept.letter.id.clone())
            .collect();
        for id in old {
            self.leading.partners.book.settle(&id, Receipt::Unknown)?;
        }
        Ok(())
    }

    /// Whether a paired computer may know about a session here.
    fn shows(&mut self, visitor: &Visitor, id: u64) -> bool {
        let groups = self.groups.read().cloned();
        groups.is_ok_and(|groups| self.stands(&groups, id))
            && self
                .record(id)
                .is_some_and(|(row, _)| in_scope(&row, &visitor.folder))
    }

    /// One request of a paired computer. Its own words never say who asks.
    pub(in crate::server) fn serve_partner(&mut self, visitor: &Visitor, ask: Ask) -> FarSays {
        let keeps = matches!(&ask, Ask::Allow { right: Some(_), .. });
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
            Ask::Sessions { session } => {
                let grants = self.leading.partners.book.grants()?.iter();
                let ids: Vec<u64> = grants
                    .filter(|grant| grant.from.key == asker(session))
                    .map(|grant| grant.to.key.session)
                    .collect();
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
        let may = self.right_between(from, &Key::here(id))?;
        let Some(may) = may.filter(|_| self.shows(visitor, id)) else {
            return Ok(None);
        };
        let groups = self.groups.read()?.clone();
        let Some((party, project)) = self.party(&groups, id) else {
            return Ok(None);
        };
        let Some((row, runs)) = self.record(id) else {
            return Ok(None);
        };
        let can_reply = self.cli.get(&id).is_some_and(|journal| journal.has_tools());
        Ok(Some(FarSeen {
            party,
            project,
            state: state_words(!runs, row.agent_status).into(),
            may: within(may, !visitor.terminal),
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
        if letter.answers.is_some() {
            ensure!(self.shows(visitor, letter.to.key.session), UNKNOWN);
            ensure!(visitor.terminal, NO_INPUT);
            return says(self.take_answer(&visitor.device, letter)?);
        }
        let to = letter.to.key.session;
        if let Some(kept) = self.leading.partners.book.letter(&letter.id)? {
            ensure!(kept.letter.from.key == letter.from.key, UNKNOWN);
            return says(kept.letter.receipt.clone());
        }
        let right = self.right_between(&letter.from.key, &letter.to.key)?;
        let right = right.filter(|_| self.shows(visitor, to)).context(UNKNOWN)?;
        ensure!(right == Right::Send, READ_ONLY);
        ensure!(visitor.terminal, NO_INPUT);
        let runs = self.record(to).is_some_and(|(_, runs)| runs);
        ensure!(runs || letter.only_receipt, STOPPED);
        let now = now_millis();
        let book = &mut self.leading.partners.book;
        // The computer of the sender has the real limit. This one only keeps
        // a broken host from filling the queue here.
        let full = book.full(&letter.from.key, &letter.to.key)?;
        if full || book.sent_lately(&letter.from.key, now)? >= 3 * RATE {
            return says(Receipt::Sending);
        }
        letter.to = self.own_party(to)?;
        says(self.keep_and_queue(letter)?)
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
        for (id, receipt) in known {
            let book = &mut self.leading.partners.book;
            let kept = book.letter(&id)?;
            let theirs = kept.is_some_and(|kept| {
                let letter = &kept.letter;
                letter.to.key.host.as_deref() == device
                    && letter.answers.is_some()
                    && matches!(letter.receipt, Receipt::Sending | Receipt::Waiting)
            });
            if theirs && !matches!(receipt, Receipt::Sending | Receipt::Held { .. }) {
                book.settle(&id, receipt)?;
            }
        }
        let letters = self.leading.partners.book.letters()?.clone();
        let mut receipts = Vec::new();
        let mut answers = Vec::new();
        let mut size = 0;
        for id in messages {
            let mut own = letters.iter().map(|kept| &kept.letter);
            let letter =
                own.find(|letter| letter.id == *id && letter.from.key.host.as_deref() == device);
            if let Some(letter) = letter
                && self.shows(visitor, letter.to.key.session)
            {
                receipts.push((id.clone(), letter.receipt.clone()));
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
            // A right that ended also ends the answer.
            if !wanted
                || !visitor.terminal
                || !self.shows(visitor, letter.from.key.session)
                || !self.still_allowed(letter)?
            {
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
        Ok(FarSays::Followed { receipts, answers })
    }
}

#[cfg(test)]
mod tests;
