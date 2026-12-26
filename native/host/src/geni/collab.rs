//! Which sessions work together, and what they wrote to each other, as this
//! computer keeps it. The rules here need no running agent.
use super::storage::{Kind, Record};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
};
use togle_session::{
    collab::{Hold, Letter, PARTNERS, Party, RATE, RATE_TIME, Receipt, Right, STEPS, WAITING},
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
/// Ids of messages that are gone. None of them can go out a second time.
const USED: usize = 4_000;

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
    format: u8,
    grants: Vec<Grant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    told: Vec<Told>,
    /// When a person let a session that had sent too many messages go on.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    calm: BTreeMap<u64, u64>,
    /// New agents start without the tools.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    off: bool,
    /// When each paired computer with a right joined. One that was removed
    /// and paired again joined at another time.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    joined: BTreeMap<String, u64>,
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
    /// Why no answer to it can come in now, for the agent that asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_answer: Option<String>,
}

impl Kept {
    /// Its sender runs on this computer.
    pub fn sent_by(&self, session: u64) -> bool {
        self.letter.from.key == Key::here(session)
    }

    pub fn sent_to(&self, session: u64) -> bool {
        self.letter.to.key == Key::here(session)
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
    ensure!(
        count(&|key| key == from) < PARTNERS,
        "One session can work with up to {PARTNERS} others. End one of these first."
    );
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
                    rights.format == 1 && rights.grants.len() <= GRANTS,
                    "Invalid rights"
                );
                Ok(())
            };
            let kept = Record::new(&self.root, Kind::Rights, "").read(check)?;
            self.rights = Some(kept.unwrap_or(Rights {
                format: 1,
                ..Rights::default()
            }));
        }
        self.rights
            .as_ref()
            .context("Could not read the rights between sessions.")
    }

    /// Nothing counts before it is on the disk.
    fn keep_rights(&mut self, rights: Rights) -> Result<()> {
        Record::new(&self.root, Kind::Rights, "").write(&rights)?;
        self.rights = Some(rights);
        Ok(())
    }

    fn all(&mut self) -> Result<&Letters> {
        if self.letters.is_none() {
            let check = |kept: &Letters| {
                ensure!(kept.format == 1, "Invalid messages");
                Ok(())
            };
            let kept = Record::new(&self.root, Kind::Letters, "").read(check)?;
            self.letters = Some(kept.unwrap_or(Letters {
                format: 1,
                ..Letters::default()
            }));
        }
        self.letters
            .as_ref()
            .context("Could not read the messages between sessions.")
    }

    fn keep_letters(&mut self, letters: Letters) -> Result<()> {
        Record::new(&self.root, Kind::Letters, "").write(&letters)?;
        self.letters = Some(letters);
        Ok(())
    }

    pub fn off(&mut self) -> Result<bool> {
        Ok(self.rights()?.off)
    }

    pub fn turn(&mut self, on: bool) -> Result<()> {
        let rights = self.rights()?.clone();
        self.keep_rights(Rights { off: !on, ..rights })
    }

    pub fn grants(&mut self) -> Result<&[Grant]> {
        Ok(&self.rights()?.grants)
    }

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
        if !self.rights()?.grants.iter().any(hit) {
            return Ok(());
        }
        let mut rights = self.rights()?.clone();
        rights.grants.retain(|grant| !hit(grant));
        self.keep_rights(rights)?;
        self.recount(|all| {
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

    pub fn join(&mut self, host: &str, at: u64) -> Result<()> {
        if self.joined(host)? == Some(at) {
            return Ok(());
        }
        let mut rights = self.rights()?.clone();
        rights.joined.insert(host.to_owned(), at);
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
            self.keep_rights(rights)?;
        }
        self.recount(|all| {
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

    /// Changes only what was counted.
    fn recount(&mut self, change: impl FnOnce(&mut Letters)) -> Result<()> {
        let mut all = self.all()?.clone();
        change(&mut all);
        if all.counts != self.all()?.counts {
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

    /// Always include outgoing reviews. Otherwise a busy conversation can
    /// push the very message a notice opens beyond the recent history.
    pub fn visible(&mut self, session: u64, recent: usize) -> Result<Vec<Letter>> {
        let letters = self.letters()?.iter().rev();
        Ok(letters
            .filter(|kept| kept.sent_by(session) || kept.sent_to(session))
            .enumerate()
            .filter(|(index, kept)| {
                *index < recent
                    || (kept.sent_by(session)
                        && matches!(kept.letter.receipt, Receipt::Held { .. }))
            })
            .map(|(_, kept)| kept.letter.clone())
            .collect())
    }

    pub fn letter(&mut self, id: &str) -> Result<Option<&Kept>> {
        let mut letters = self.all()?.letters.iter();
        Ok(letters.find(|kept| kept.letter.id == id))
    }

    /// A paired host can retry a frame after we trimmed the full message.
    /// Wire ids start with "m-" and cannot equal the local hex digests.
    pub fn received_before(&mut self, id: &str) -> Result<bool> {
        Ok(self.all()?.used.iter().any(|known| known == id))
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
            None if all.used.contains(&used(session, own)) => Earlier::Other,
            None => Earlier::New,
        })
    }

    /// Kept before it goes out, so nothing is ever sent twice.
    pub fn add(&mut self, letter: Letter, own: &str) -> Result<()> {
        let mut all = self.all()?.clone();
        all.change += 1;
        if !letter.only_receipt && !matches!(letter.receipt, Receipt::Held { .. }) {
            all.count(&letter);
        }
        all.letters.push_back(Kept {
            letter,
            own: own.to_owned(),
            change: all.change,
            left: false,
            no_answer: None,
        });
        while all.letters.len() > LETTERS {
            // Keep pending messages and every ancestor needed to check
            // their permission. If nothing can go, leave the book unchanged.
            let mut needed = BTreeSet::new();
            let mut trim = None;
            for (at, kept) in all.letters.iter().enumerate().rev() {
                let row = &kept.letter;
                if kept.left || row.receipt.open() || needed.contains(&row.id) {
                    if let Some(id) = &row.answers {
                        needed.insert(id);
                    }
                } else {
                    trim = Some(at);
                }
            }
            let old = trim.and_then(|at| all.letters.remove(at)).context(
                "Too many messages are still pending. Wait for an answer or review them in Togle.",
            )?;
            if old.letter.from.key.host.is_none() {
                let id = used(old.letter.from.key.session, &old.own);
                all.used.push_back(id);
            } else {
                all.used.push_back(old.letter.id);
            }
        }
        while all.used.len() > USED {
            all.used.pop_front();
        }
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

    /// What became of a message. Something settled stays as it is.
    pub fn settle(&mut self, id: &str, receipt: Receipt) -> Result<bool> {
        self.edit(id, |kept| {
            if kept.letter.receipt.open() {
                kept.letter.receipt = receipt;
            }
        })
    }

    /// Unread messages between two sessions.
    pub fn waiting(&mut self, from: &Key, to: &Key) -> Result<usize> {
        let waits = |kept: &&Kept| {
            kept.letter.from.key == *from
                && kept.letter.to.key == *to
                && matches!(kept.letter.receipt, Receipt::Sending | Receipt::Waiting)
        };
        Ok(self.all()?.letters.iter().filter(waits).count())
    }

    pub fn full(&mut self, from: &Key, to: &Key) -> Result<bool> {
        Ok(self.waiting(from, to)? >= WAITING)
    }

    pub fn held(&mut self, session: u64) -> Result<usize> {
        let held = |kept: &&Kept| {
            kept.sent_by(session) && matches!(kept.letter.receipt, Receipt::Held { .. })
        };
        Ok(self.all()?.letters.iter().filter(held).count())
    }

    /// Answers that `from` already gave to a message.
    pub fn answers(&mut self, from: &Key, message: &str) -> Result<usize> {
        let answers = |kept: &&Kept| {
            kept.letter.from.key == *from && kept.letter.answers.as_deref() == Some(message)
        };
        Ok(self.all()?.letters.iter().filter(answers).count())
    }

    /// Messages that this session sent in the last minutes.
    pub fn sent_lately(&mut self, from: &Key, now: u64) -> Result<usize> {
        let calm = match from.host {
            None => self.rights()?.calm.get(&from.session).copied(),
            Some(_) => None,
        };
        let since = now.saturating_sub(RATE_TIME).max(calm.unwrap_or(0));
        let sent = |kept: &&Kept| {
            kept.letter.from.key == *from
                && kept.letter.at > since
                && !kept.letter.only_receipt
                && !matches!(
                    kept.letter.receipt,
                    Receipt::Held { .. } | Receipt::Refused { .. }
                )
        };
        Ok(self.all()?.letters.iter().filter(sent).count())
    }

    /// Why a new message waits for a person.
    pub fn limit(&mut self, letter: &Letter) -> Result<Option<Hold>> {
        let from = &letter.from.key;
        Ok(if letter.step > STEPS {
            Some(Hold::Chain)
        } else if self.sent_lately(from, letter.at)? >= RATE {
            Some(Hold::Rate)
        } else {
            None
        })
    }

    /// A person looked and lets it go on. The count starts again.
    pub fn let_go(&mut self, id: &str, now: u64) -> Result<Option<Kept>> {
        let Some(kept) = self.letter(id)?.cloned() else {
            return Ok(None);
        };
        let Receipt::Held { why } = kept.letter.receipt else {
            return Ok(None);
        };
        if why == Hold::Rate && kept.letter.from.key.host.is_none() {
            let mut rights = self.rights()?.clone();
            let least = now.saturating_sub(RATE_TIME);
            rights.calm.retain(|_, at| *at > least);
            rights.calm.insert(kept.letter.from.key.session, now);
            self.keep_rights(rights)?;
        }
        let mut going = kept.letter;
        self.begin_again(&going.from.key, &going.to.key, now)?;
        (going.step, going.since) = self.next_step(&going.from.key, &going.to.key)?;
        going.receipt = Receipt::Sending;
        self.recount(|all| all.count(&going))?;
        self.edit(id, |kept| kept.letter = going)?;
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
