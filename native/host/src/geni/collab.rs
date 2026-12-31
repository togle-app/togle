//! Which sessions work together, and what they wrote to each other, as this
//! computer keeps it. The rules here need no running agent.
pub(crate) mod edges;
mod history;
mod reminders;
mod teams;
use super::storage::{Kind, Record};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
};
use togle_session::{
    collab::{Letter, Party, Receipt, Right, WAITING},
    team::Key,
};

/// The most rights on one computer.
const GRANTS: usize = 512;
/// The sessions of all paired computers together. The rest stays for the
/// sessions here.
const THEIRS: usize = GRANTS / 2;
/// The sessions of one paired computer. Nobody here can check that such a
/// session exists, so a made-up one takes room from its own computer only.
const COMPUTER: usize = 64;
/// Older messages go, once nothing about them can change.
const LETTERS: usize = 300;
/// Keep enough of older requests to authenticate a delayed answer, without
/// retaining the words. Traffic to one agent must not crowd out every other pair.
const REPLY_ROUTES: usize = 512;
const PER_DIRECTION: usize = 32;
/// Ids of messages that are gone. None of them can go out a second time.
const OLD_WINDOW: usize = 4_000;

/// A person allowed one session to use one other session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grant {
    pub from: Party,
    pub to: Party,
    pub right: Right,
}

/// A right that another computer confirmed for a session of this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Told {
    pub from: u64,
    pub to: Key,
    pub right: Right,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Rights {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    wakeups: BTreeMap<String, reminders::Budget>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    edges: BTreeMap<String, edges::Edge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    teams: Vec<togle_session::teams::Team>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    goals: Vec<togle_session::teams::Goal>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pages: BTreeMap<usize, String>,
    // Preserve explicit opt-ins for older readers. Absence in that set used to
    // mean "never configured". A pause now needs its own durable record.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    automatic: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pickup_paused: BTreeSet<u64>,
    format: u8,
    grants: Vec<Grant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    told: Vec<Told>,
    /// New agents start without the tools.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    off: bool,
    /// When each paired computer with a right joined. One that was removed
    /// and paired again joined at another time.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    joined: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    origins: BTreeMap<String, String>,
}

/// A wake-up only asks the recipient to check its mailbox. It is independent
/// of whether the recipient has taken the actual message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Wake {
    /// The original host could deliver message text in the prompt.
    #[default]
    Legacy,
    Queued,
    Prompted,
    Unconfirmed,
    /// Tool-only mail. Older books recorded this as follows when
    /// another reminder was already pending for this recipient.
    #[serde(alias = "follows")]
    Quiet,
}

/// A message with what only this computer needs to know about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kept {
    #[serde(flatten)]
    pub letter: Letter,
    /// The id that its sender gave it. Empty when it came from another
    /// computer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub own: String,
    /// Grows with every change, over all messages.
    pub change: u64,
    /// It still stands in the queue of a session that is not open. It leaves
    /// that queue before the session goes on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left: bool,
    /// A tool may collect this letter, but it must never reach the terminal.
    /// Persist this with the letter so that a restart cannot change the route.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mailbox_only: bool,
    /// Written before the first provider request. Never cleared by restart.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signalled: bool,
    /// Included in a tool response that might never have reached the caller.
    /// Keep the letter open until explicit confirmation or a matching reply.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offered: bool,
    /// A remote send is armed only before its first attempt or after an
    /// explicit negative receipt. Missing on older, possibly attempted sends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ready: bool,
    #[serde(default)]
    pub wake: Wake,
    /// The paired computer's enrollment when the message was accepted.
    /// Zero and absent values are distinct for older books.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership: Option<u64>,
    /// Local device, its enrollment, account and group when first queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Why no answer to it can come in now, for the agent that asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_answer: Option<String>,
}

impl Kept {
    pub fn can_signal(&self) -> bool {
        !self.offered && !self.signalled && self.needs_pickup()
    }

    pub fn needs_pickup(&self) -> bool {
        (self.mailbox_only || self.wake == Wake::Quiet)
            && !self.left
            && !self.letter.only_receipt
            && self.letter.to.key.host.is_none()
            && self.letter.receipt == Receipt::Waiting
    }

    /// Its sender runs on this computer.
    pub fn sent_by(&self, session: u64) -> bool {
        self.letter.from.key == Key::here(session)
    }

    pub fn sent_to(&self, session: u64) -> bool {
        self.letter.to.key == Key::here(session)
    }
}

/// Neither a message nor a grant. A reply must match both original endpoints
/// and the paired computer's enrollment, even after the request leaves history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReplyRoute {
    pub id: String,
    pub from: Party,
    pub to: Party,
    pub own: String,
    pub membership: Option<u64>,
    /// Local device, its enrollment, account and group when first queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub at: u64,
    pub received: bool,
}

impl From<&Kept> for ReplyRoute {
    fn from(kept: &Kept) -> Self {
        Self {
            id: kept.letter.id.clone(),
            from: kept.letter.from.clone(),
            to: kept.letter.to.clone(),
            own: kept.own.clone(),
            membership: kept.membership,
            origin: kept.origin.clone(),
            at: kept.letter.at,
            received: kept.letter.receipt == Receipt::Received,
        }
    }
}

/// What one session sent to one other session since a person did something in
/// one of the two, whichever tool it used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Count {
    from: Key,
    to: Key,
    sent: u32,
    /// When a person last did something in one of the two on the computer of
    /// the sender.
    since: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Letters {
    format: u8,
    change: u64,
    letters: VecDeque<Kept>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    counts: Vec<Count>,
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    used: VecDeque<String>,
    /// Older hosts discarded tombstones past the rolling window. Absence
    /// from such a ledger cannot authorize another delivery.
    #[serde(default)]
    complete_ids: Option<bool>,
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    routes: VecDeque<ReplyRoute>,
}

/// What an earlier message with the same id says about a new one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Earlier {
    New,
    /// The same message. It never goes out again.
    Same(Box<Kept>),
    /// Another message had this id.
    Other,
}

pub(crate) struct Book {
    root: PathBuf,
    rights: Option<Rights>,
    letters: Option<Letters>,
}

/// Whether one more right for this session has room.
fn has_room(grants: &[Grant], from: &Key) -> Result<()> {
    let count = |counts: &dyn Fn(&Key) -> bool| {
        let from = grants.iter().map(|grant| &grant.from.key);
        from.filter(|key| counts(key)).count()
    };
    if from.host.is_some() {
        ensure!(
            count(&|key| key.host == from.host) < COMPUTER,
            "The sessions of one computer can have up to {COMPUTER} rights on another. End one of these first."
        );
        ensure!(
            count(&|key| key.host.is_some()) < THEIRS,
            "Paired computers can have up to {THEIRS} rights on this one. End one of these first."
        );
    }
    ensure!(
        grants.len() < GRANTS,
        "This computer keeps up to {GRANTS} rights between sessions. End one of these first."
    );
    Ok(())
}

/// One id of one sender, without its words.
fn used(session: u64, own: &str) -> String {
    let digest = Sha256::digest(format!("{session}\n{own}"));
    digest[..12].iter().map(|b| format!("{b:02x}")).collect()
}

impl Letters {
    fn remember_reply(&mut self, old: &Kept) {
        let letter = &old.letter;
        if letter.only_receipt
            || !matches!(letter.receipt, Receipt::Received | Receipt::Unknown)
            || (letter.from.key.host.is_some() || letter.to.key.host.is_some())
                && old.membership.is_none()
        {
            return;
        }
        let same =
            |row: &&ReplyRoute| row.from.key == letter.from.key && row.to.key == letter.to.key;
        let crowded = self.routes.iter().filter(same).count() >= PER_DIRECTION;
        if crowded || self.routes.len() >= REPLY_ROUTES {
            // Keep the correlation id until a pending answer can be collected.
            let pending: BTreeSet<_> = self
                .letters
                .iter()
                .filter(|row| row.left || row.letter.receipt.open())
                .filter_map(|row| row.letter.answers.as_deref())
                .collect();
            let trim = self.routes.iter().position(|route| {
                (!crowded || same(&route)) && !pending.contains(route.id.as_str())
            });
            let Some(at) = trim else { return };
            self.routes.remove(at);
        }
        self.routes.push_back(old.into());
    }

    /// The count of one direction, as the last of them all.
    fn direction(&mut self, from: &Key, to: &Key) -> &mut Count {
        let known = self
            .counts
            .iter()
            .position(|row| row.from == *from && row.to == *to);
        let row = match known {
            Some(at) => self.counts.remove(at),
            None => Count {
                from: from.clone(),
                to: to.clone(),
                sent: 0,
                since: 0,
            },
        };
        let more = (self.counts.len() + 1).saturating_sub(2 * GRANTS);
        self.counts.drain(..more);
        self.counts.push(row);
        self.counts.last_mut().expect("the row from above")
    }

    /// A person did something here, so both directions begin again.
    fn begin_again(&mut self, one: &Key, two: &Key, now: u64) {
        for (from, to) in [(one, two), (two, one)] {
            let row = self.direction(from, to);
            row.sent = 0;
            if from.host.is_none() {
                row.since = now;
            }
        }
    }

    fn count(&mut self, letter: &Letter) {
        let (from, to) = (&letter.from.key, &letter.to.key);
        let row = self.direction(from, to);
        row.sent = letter.step;
        // Another computer counts for its own sessions and says when a person
        // did something there. Each time counts once, so two sessions cannot
        // begin again by themselves.
        if from.host.is_some() && letter.since > row.since {
            row.since = letter.since;
            self.direction(to, from).sent = 0;
        }
    }
}

impl Book {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            rights: None,
            letters: None,
        }
    }

    fn rights(&mut self) -> Result<&Rights> {
        if self.rights.is_none() {
            let check = |rights: &Rights| {
                ensure!(
                    ((rights.format == 1 && rights.pages.is_empty()) || rights.format == 2)
                        && rights.grants.len() <= GRANTS,
                    "Invalid rights"
                );
                Ok(())
            };
            let kept = Record::new(&self.root, Kind::Rights, "").read(check)?;
            let mut rights = kept.unwrap_or(Rights {
                format: 1,
                ..Rights::default()
            });
            rights.read_history(&self.root)?;
            // The host may have stopped between reserving a private
            // handoff and committing the worker. There is no task to run.
            rights.drop_unassigned();
            self.rights = Some(rights);
        }
        self.rights
            .as_ref()
            .context("Could not read the rights between sessions.")
    }

    /// Nothing counts before it is on the disk.
    fn keep_rights(&mut self, mut rights: Rights) -> Result<()> {
        rights.write_index(&self.root)?;
        self.rights = Some(rights);
        Ok(())
    }

    fn all(&mut self) -> Result<&Letters> {
        if self.letters.is_none() {
            let check = |kept: &Letters| {
                ensure!(
                    matches!(kept.format, 1 | 2) && kept.routes.len() <= REPLY_ROUTES,
                    "Invalid messages"
                );
                Ok(())
            };
            let kept = Record::new(&self.root, Kind::Letters, "").read(check)?;
            // A missing book on an already paired computer is not proof
            // that an old send never arrived.
            let missing = kept.is_none() && !self.rights()?.joined.is_empty();
            let mut all = kept.unwrap_or(Letters {
                format: 2,
                ..Letters::default()
            });
            all.complete_ids
                .get_or_insert(!missing && all.used.len() < OLD_WINDOW);
            self.letters = Some(all);
        }
        self.letters
            .as_ref()
            .context("Could not read the messages between sessions.")
    }

    fn keep_letters(&mut self, mut letters: Letters) -> Result<()> {
        // Older hosts would ignore pending offers, rearm ambiguous sends
        // and promote old reminders. They must refuse this book on rollback.
        letters.format = 2;
        Record::new(&self.root, Kind::Letters, "").write(&letters)?;
        self.letters = Some(letters);
        Ok(())
    }

    pub fn off(&mut self) -> Result<bool> {
        Ok(self.rights()?.off)
    }

    pub fn automatic(&mut self, session: u64) -> Result<bool> {
        let rights = self.rights()?;
        Ok(!rights.off && !rights.pickup_paused.contains(&session))
    }
    pub fn set_automatic(&mut self, session: u64, on: bool) -> Result<()> {
        let mut rights = self.rights()?.clone();
        if on {
            rights.pickup_paused.remove(&session);
            rights.automatic.insert(session);
        } else {
            rights.automatic.remove(&session);
            rights.pickup_paused.insert(session);
        }
        self.keep_rights(rights)
    }

    pub fn turn(&mut self, on: bool) -> Result<()> {
        let rights = self.rights()?.clone();
        self.keep_rights(Rights { off: !on, ..rights })
    }

    pub fn grants(&mut self) -> Result<&[Grant]> {
        Ok(&self.rights()?.grants)
    }

    #[cfg(any(test, feature = "reach-setup"))]
    pub fn right(&mut self, from: &Key, to: &Key) -> Result<Option<Right>> {
        let mut grants = self.rights()?.grants.iter();
        let found = grants.find(|grant| grant.from.key == *from && grant.to.key == *to);
        Ok(found.map(|grant| grant.right))
    }

    /// A person takes a right back.
    pub fn end(&mut self, from: &Key, to: &Key) -> Result<()> {
        let mut rights = self.rights()?.clone();
        rights
            .grants
            .retain(|grant| grant.from.key != *from || grant.to.key != *to);
        self.keep_rights(rights)
    }

    /// A person allows it, or changes what was allowed.
    pub fn allow(&mut self, from: Party, to: Party, right: Right) -> Result<()> {
        ensure!(from.key != to.key, "Choose another session.");
        let mut rights = self.rights()?.clone();
        let before = rights.grants.len();
        rights
            .grants
            .retain(|grant| grant.from.key != from.key || grant.to.key != to.key);
        // A person can always lower a right, also when nothing more fits.
        if rights.grants.len() == before {
            has_room(&rights.grants, &from.key)?;
        }
        rights.grants.push(Grant { from, to, right });
        self.keep_rights(rights)
    }

    /// The names of sessions change without anyone changing a right.
    pub fn rename(&mut self, now: &[Party]) -> Result<()> {
        let mut rights = self.rights()?.clone();
        let mut changed = false;
        for grant in &mut rights.grants {
            for party in [&mut grant.from, &mut grant.to] {
                if let Some(new) = now.iter().find(|new| new.key == party.key)
                    && new != party
                {
                    *party = new.clone();
                    changed = true;
                }
            }
        }
        if changed {
            self.keep_rights(rights)?;
        }
        Ok(())
    }

    /// A deleted session has no rights, and nobody has one to it.
    pub fn forget(&mut self, gone: &BTreeSet<u64>) -> Result<()> {
        let is_gone = |key: &Key| key.host.is_none() && gone.contains(&key.session);
        let hit = |grant: &Grant| is_gone(&grant.from.key) || is_gone(&grant.to.key);
        let retired = |route: &ReplyRoute| is_gone(&route.from.key) || is_gone(&route.to.key);
        if self.rights()?.grants.iter().any(hit)
            || !self.rights()?.automatic.is_disjoint(gone)
            || !self.rights()?.pickup_paused.is_disjoint(gone)
        {
            let mut rights = self.rights()?.clone();
            rights.automatic.retain(|id| !gone.contains(id));
            rights.pickup_paused.retain(|id| !gone.contains(id));
            // Archiving a session retires its grants, not an entire team.
            // Keep owner history and the exact unavailable seat. Host
            // membership is rechecked for every offer and assignment.
            rights.grants.retain(|grant| !hit(grant));
            self.keep_rights(rights)?;
        } else if gone.is_empty() || !self.all()?.routes.iter().any(retired) {
            return Ok(());
        }
        self.recount(|all| {
            all.routes.retain(|route| !retired(route));
            all.counts
                .retain(|row| !is_gone(&row.from) && !is_gone(&row.to));
        })
    }

    /// When this computer joined, as far as something here depends on it.
    pub fn joined(&mut self, host: &str) -> Result<Option<u64>> {
        Ok(self.rights()?.joined.get(host).copied())
    }

    /// The paired computers with a right, and when each of them joined.
    #[cfg(feature = "reach-setup")]
    pub fn computers(&mut self) -> Result<Vec<(String, u64)>> {
        Ok(self.rights()?.joined.clone().into_iter().collect())
    }

    #[cfg(test)]
    pub fn join(&mut self, host: &str, at: u64) -> Result<()> {
        self.join_from(host, at, "fixture")
    }
    pub fn origin(&mut self, host: &str) -> Result<Option<String>> {
        Ok(self.rights()?.origins.get(host).cloned())
    }
    pub fn join_from(&mut self, host: &str, at: u64, origin: &str) -> Result<()> {
        if self.joined(host)? == Some(at) && self.origin(host)?.as_deref() == Some(origin) {
            return Ok(());
        }
        if self.all()?.change == 0 && self.rights()?.joined.is_empty() {
            let initial = self.all()?.clone();
            self.keep_letters(initial)?;
        }
        let mut rights = self.rights()?.clone();
        rights.joined.insert(host.to_owned(), at);
        rights.origins.insert(host.to_owned(), origin.into());
        self.keep_rights(rights)
    }

    /// Whether a right with a session of this computer is known here.
    pub fn knows(&mut self, host: &str) -> Result<bool> {
        let rights = self.rights()?;
        let there = |key: &Key| key.host.as_deref() == Some(host);
        Ok(rights
            .grants
            .iter()
            .any(|grant| there(&grant.from.key) || there(&grant.to.key))
            || rights.told.iter().any(|told| there(&told.to)))
    }

    /// Ends every right with the sessions of another computer. The messages
    /// stay for the person to read.
    pub fn leave(&mut self, host: &str) -> Result<()> {
        let there = |key: &Key| key.host.as_deref() == Some(host);
        if self.knows(host)? || self.joined(host)?.is_some() {
            let mut rights = self.rights()?.clone();
            rights
                .grants
                .retain(|grant| !there(&grant.from.key) && !there(&grant.to.key));
            rights.told.retain(|told| !there(&told.to));
            rights.joined.remove(host);
            rights.origins.remove(host);
            self.keep_rights(rights)?;
        }
        self.recount(|all| {
            all.routes
                .retain(|row| !there(&row.from.key) && !there(&row.to.key));
            all.counts
                .retain(|row| !there(&row.from) && !there(&row.to));
        })
    }

    #[cfg(test)]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the messages and what was counted are kept.
    #[cfg(test)]
    pub fn file(&self) -> PathBuf {
        Record::new(&self.root, Kind::Letters, "").path()
    }

    /// Changes only the counters and reply metadata.
    fn recount(&mut self, change: impl FnOnce(&mut Letters)) -> Result<()> {
        let mut all = self.all()?.clone();
        change(&mut all);
        if all.counts != self.all()?.counts || all.routes != self.all()?.routes {
            self.keep_letters(all)?;
        }
        Ok(())
    }

    /// A person did something in this session, so its exchanges begin again.
    pub fn person(&mut self, session: u64, now: u64) -> Result<()> {
        let own = Key::here(session);
        let counts = self.all()?.counts.iter().filter(|row| row.sent > 0);
        let others: BTreeSet<Key> = counts
            .filter_map(|row| match (row.from == own, row.to == own) {
                (true, _) => Some(row.to.clone()),
                (_, true) => Some(row.from.clone()),
                _ => None,
            })
            .collect();
        self.recount(|all| {
            for other in &others {
                all.begin_again(&own, other, now);
            }
        })
    }

    /// A person decided something about these two.
    pub fn begin_again(&mut self, one: &Key, two: &Key, now: u64) -> Result<()> {
        self.recount(|all| all.begin_again(one, two, now))
    }

    /// The number of the next message between two sessions, and when a person
    /// last did something in one of them.
    pub fn next_step(&mut self, from: &Key, to: &Key) -> Result<(u32, u64)> {
        let mut counts = self.all()?.counts.iter();
        let row = counts.find(|row| row.from == *from && row.to == *to);
        Ok(row.map_or((1, 0), |row| (row.sent.saturating_add(1), row.since)))
    }

    pub fn told(&mut self) -> Result<&[Told]> {
        Ok(&self.rights()?.told)
    }

    /// Another computer confirmed a right, or its end.
    pub fn tell(&mut self, from: u64, to: &Key, right: Option<Right>) -> Result<()> {
        let mut rights = self.rights()?.clone();
        rights
            .told
            .retain(|told| told.from != from || told.to != *to);
        if let Some(right) = right {
            rights.told.push(Told {
                from,
                to: to.clone(),
                right,
            });
        }
        self.keep_rights(rights)
    }

    /// Oldest first.
    pub fn letters(&mut self) -> Result<&VecDeque<Kept>> {
        Ok(&self.all()?.letters)
    }

    /// Keep unresolved messages visible even after a burst of newer traffic.
    /// A legacy review belongs to the sender until the person releases it.
    pub fn visible(&mut self, session: u64, recent: usize) -> Result<Vec<Letter>> {
        let letters = self.letters()?.iter().rev();
        Ok(letters
            .filter(|kept| {
                kept.sent_by(session)
                    || (kept.sent_to(session)
                        && !matches!(kept.letter.receipt, Receipt::Held { .. }))
            })
            .enumerate()
            .filter(|(index, kept)| {
                *index < recent
                    || kept.letter.receipt.open()
                    || kept.letter.receipt == Receipt::Unknown
            })
            .map(|(_, kept)| kept.letter.clone())
            .collect())
    }

    pub fn letter(&mut self, id: &str) -> Result<Option<&Kept>> {
        let mut letters = self.all()?.letters.iter();
        Ok(letters.find(|kept| kept.letter.id == id))
    }

    /// Never include these in a history, directory, or tool response.
    pub fn old_route(&mut self, id: &str) -> Result<Option<&ReplyRoute>> {
        Ok(self.all()?.routes.iter().find(|route| route.id == id))
    }

    #[cfg(feature = "reach-setup")]
    pub fn old_routes(&mut self) -> Result<&VecDeque<ReplyRoute>> {
        Ok(&self.all()?.routes)
    }

    /// A paired host can retry a frame after we trimmed the full message.
    /// Wire ids start with "m-" and cannot equal the local hex digests.
    pub fn received_before(&mut self, id: &str) -> Result<bool> {
        Ok(self.all()?.used.iter().any(|known| known == id) || self.old_route(id)?.is_some())
    }

    #[cfg(feature = "reach-setup")]
    pub fn definitely_absent(&mut self, id: &str) -> Result<bool> {
        Ok(self.all()?.complete_ids == Some(true)
            && self.letter(id)?.is_none()
            && !self.received_before(id)?)
    }

    /// The number of the last change of any message.
    pub fn change(&mut self) -> Result<u64> {
        Ok(self.all()?.change)
    }

    /// Whether a session already used this id, and for what.
    pub fn earlier(
        &mut self,
        session: u64,
        own: &str,
        to: Option<&Key>,
        answers: Option<&str>,
        text: &str,
    ) -> Result<Earlier> {
        let all = self.all()?;
        let mut letters = all.letters.iter();
        let known = letters.find(|kept| kept.sent_by(session) && kept.own == own);
        Ok(match known {
            Some(kept)
                if kept.letter.text == text
                    && kept.letter.answers.as_deref() == answers
                    && to.is_none_or(|to| kept.letter.to.key == *to) =>
            {
                Earlier::Same(Box::new(kept.clone()))
            }
            Some(_) => Earlier::Other,
            None if all.used.contains(&used(session, own))
                || all
                    .routes
                    .iter()
                    .any(|route| route.from.key == Key::here(session) && route.own == own) =>
            {
                Earlier::Other
            }
            None => Earlier::New,
        })
    }

    /// Kept before it goes out, so nothing is ever sent twice.
    pub fn add(&mut self, letter: Letter, own: &str) -> Result<()> {
        self.store(letter, own, false, Wake::Legacy)
    }

    /// For a paired computer that may send messages without terminal access.
    #[cfg(any(test, feature = "reach-setup"))]
    pub fn add_to_inbox(&mut self, letter: Letter, own: &str) -> Result<()> {
        self.store(letter, own, true, Wake::Legacy)
    }

    /// Store a request for tool pickup without changing its access requirements.
    pub fn add_for_tool(&mut self, letter: Letter, own: &str, wake: Wake) -> Result<()> {
        self.store(letter, own, false, wake)
    }

    fn store(&mut self, letter: Letter, own: &str, mailbox_only: bool, wake: Wake) -> Result<()> {
        let remote = letter
            .from
            .key
            .host
            .as_deref()
            .or(letter.to.key.host.as_deref());
        let origin = match remote {
            Some(host) => self.origin(host)?,
            None => None,
        };
        let membership = match remote {
            Some(device) => self.joined(device)?,
            None => None,
        };
        let mut all = self.all()?.clone();
        all.change += 1;
        if !letter.only_receipt && !matches!(letter.receipt, Receipt::Held { .. }) {
            all.count(&letter);
        }
        all.letters.push_back(Kept {
            ready: letter.to.key.host.is_some() && letter.receipt == Receipt::Sending,
            letter,
            own: own.to_owned(),
            change: all.change,
            left: false,
            mailbox_only,
            signalled: false,
            offered: false,
            wake,
            membership,
            origin,
            no_answer: None,
        });
        while all.letters.len() > LETTERS {
            // A pending reply needs its parent for matching. Keeping every
            // ancestor forever would stop a continuous conversation once its
            // history filled up. Never evict a pending message, or the new one.
            let pending = |kept: &Kept| kept.left || kept.letter.receipt.open();
            let needed: BTreeSet<&str> = all
                .letters
                .iter()
                .filter(|kept| pending(kept))
                .filter_map(|kept| kept.letter.answers.as_deref())
                .collect();
            let trim = all
                .letters
                .iter()
                .take(all.letters.len() - 1)
                .position(|kept| !pending(kept) && !needed.contains(kept.letter.id.as_str()));
            let old = trim.and_then(|at| all.letters.remove(at)).context(
                "Too many messages are still pending. Wait for an answer or review them in Togle.",
            )?;
            all.remember_reply(&old);
            if old.letter.from.key.host.is_none() {
                let id = used(old.letter.from.key.session, &old.own);
                all.used.push_back(id);
            } else {
                all.used.push_back(old.letter.id);
            }
        }
        // Never discard an id to make room. The encrypted record size limit
        // fails a new admission safely instead of permitting a duplicate.
        self.keep_letters(all)
    }

    /// Changes one message. False when it is not here or stays as it was.
    pub fn edit(&mut self, id: &str, edit: impl FnOnce(&mut Kept)) -> Result<bool> {
        let mut all = self.all()?.clone();
        let next = all.change + 1;
        let Some(kept) = all.letters.iter_mut().find(|kept| kept.letter.id == id) else {
            return Ok(false);
        };
        let before = kept.clone();
        edit(kept);
        if *kept == before {
            return Ok(false);
        }
        kept.change = next;
        all.change = next;
        self.keep_letters(all)?;
        Ok(true)
    }

    // Only a synchronous refusal before the socket write may release an
    // attempt. Never call this on a timeout or on restart.
    pub fn unwritten_batch(&mut self, session: u64, ids: &BTreeSet<String>) -> Result<()> {
        let mut all = self.all()?.clone();
        for kept in &mut all.letters {
            if ids.contains(&kept.letter.id) {
                ensure!(
                    kept.sent_to(session)
                        && kept.signalled
                        && !kept.offered
                        && kept.letter.receipt == Receipt::Waiting,
                    "Mailbox changed"
                );
                kept.signalled = false;
            }
        }
        self.keep_letters(all)
    }

    pub fn signal_batch(&mut self, session: u64, ids: &BTreeSet<String>) -> Result<()> {
        ensure!(!ids.is_empty(), "No messages");
        let mut all = self.all()?.clone();
        let mut count = 0;
        for kept in &mut all.letters {
            if ids.contains(&kept.letter.id) {
                ensure!(
                    kept.can_signal() && kept.sent_to(session),
                    "Mailbox changed before automatic pickup"
                );
                kept.signalled = true;
                count += 1;
            }
        }
        ensure!(count == ids.len(), "Missing message");
        self.keep_letters(all)
    }

    /// Commit the whole response before handing it to the bridge. A failed
    /// save exposes no bodies. A lost response leaves every ID recoverable.
    pub fn offer(&mut self, session: u64, ids: &BTreeSet<String>) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut all = self.all()?.clone();
        let mut count = 0;
        all.change += 1;
        for kept in &mut all.letters {
            if ids.contains(&kept.letter.id) {
                ensure!(
                    kept.sent_to(session)
                        && !kept.offered
                        && matches!(kept.letter.receipt, Receipt::Waiting | Receipt::Sending),
                    "Mailbox changed during pickup."
                );
                kept.offered = true;
                kept.change = all.change;
                kept.letter.receipt = Receipt::Waiting;
                // A recovered reminder has already been retired from the journal.
                kept.wake = Wake::Quiet;
                count += 1;
            }
        }
        ensure!(count == ids.len(), "Missing message during pickup.");
        self.keep_letters(all)
    }

    /// What became of a message. Something settled stays as it is.
    pub fn settle(&mut self, id: &str, receipt: Receipt) -> Result<bool> {
        self.edit(id, |kept| {
            if kept.letter.receipt.open() {
                kept.letter.receipt = receipt;
            }
        })
    }

    /// Evidence from the original recipient can settle an uncertain delivery
    /// even after the message body has been discarded. Never enqueue it again.
    pub fn confirm_arrival(&mut self, id: &str) -> Result<()> {
        if let Some(kept) = self.letter(id)? {
            if matches!(
                kept.letter.receipt,
                Receipt::Unknown | Receipt::Waiting | Receipt::Sending
            ) {
                self.edit(id, |kept| kept.letter.receipt = Receipt::Received)?;
            }
        } else if self.old_route(id)?.is_some_and(|route| !route.received) {
            self.recount(|all| {
                if let Some(route) = all.routes.iter_mut().find(|route| route.id == id) {
                    route.received = true;
                }
            })?;
        }
        Ok(())
    }

    /// Backpressure follows the destination's terminal capacity, shared by all
    /// senders. A receipt is collected by a tool and uses no terminal slot.
    pub fn full(&mut self, to: &Key) -> Result<bool> {
        let waits = |kept: &&Kept| {
            kept.letter.to.key == *to
                && !kept.mailbox_only
                && !kept.letter.only_receipt
                && matches!(kept.letter.receipt, Receipt::Sending | Receipt::Waiting)
        };
        Ok(self.all()?.letters.iter().filter(waits).count() >= WAITING)
    }

    #[cfg(test)]
    pub fn held(&mut self, session: u64) -> Result<usize> {
        let held = |kept: &&Kept| {
            kept.sent_by(session) && matches!(kept.letter.receipt, Receipt::Held { .. })
        };
        Ok(self.all()?.letters.iter().filter(held).count())
    }

    /// A decision on a held message releases exactly that message. In
    /// particular, upgrading never silently sends a previously held request.
    pub fn let_go(&mut self, id: &str, now: u64) -> Result<Option<Kept>> {
        let Some(kept) = self.letter(id)?.cloned() else {
            return Ok(None);
        };
        let Receipt::Held { .. } = kept.letter.receipt else {
            return Ok(None);
        };
        let mut going = kept.letter;
        self.begin_again(&going.from.key, &going.to.key, now)?;
        (going.step, going.since) = self.next_step(&going.from.key, &going.to.key)?;
        going.receipt = Receipt::Sending;
        self.recount(|all| all.count(&going))?;
        self.edit(id, |kept| {
            kept.ready = going.to.key.host.is_some();
            kept.letter = going;
        })?;
        Ok(self.letter(id)?.cloned())
    }

    /// The host starts again. What was on its way to a session here has an
    /// unknown end, unless the session's own record knows it.
    pub fn open(&mut self) -> Result<Vec<Kept>> {
        let open = |kept: &&Kept| {
            kept.left
                || matches!(
                    kept.letter.receipt,
                    Receipt::Sending | Receipt::Waiting | Receipt::Held { .. }
                )
        };
        Ok(self.all()?.letters.iter().filter(open).cloned().collect())
    }
}

#[cfg(test)]
mod tests;
