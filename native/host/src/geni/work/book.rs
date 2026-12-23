//! What Geni did and what someone last read about their agents. It belongs to
//! one account and stays encrypted on this computer, like the conversations.
use super::Tokens;
use crate::{
    geni::{Geni, account},
    vault::{Record, Vault},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use togle_session::{
    geni_work::{Entry, Today},
    goals::{GoalState, GoalTarget},
};
use zeroize::Zeroizing;

const ENTRIES: usize = 100;
const SEEN: usize = 64;
const DISMISSED: usize = 200;
const TEXT: usize = 240;

/// What a session said when someone last read about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Seen {
    pub key: String,
    pub at: u64,
    pub state: GoalState,
    pub text: String,
}

/// Requests of one day. A provider bills them, so a person can look them up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Spent {
    pub day: String,
    pub requests: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// Agent reports that answered again instead of a new agent run.
    pub reused: u64,
}

impl Spent {
    pub fn today(&self) -> Today {
        Today {
            requests: self.requests,
            input: self.input,
            output: self.output,
            cached: self.cached,
            reused: self.reused,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Book {
    /// Newest first.
    pub entries: Vec<Entry>,
    pub seen: Vec<Seen>,
    pub dismissed: Vec<String>,
    /// Alerts that were on a screen.
    pub read: Vec<String>,
    pub spent: Spent,
    /// Unix time in milliseconds.
    pub last_answer: Option<u64>,
}

/// Keeps the newest names of a list. Returns whether this one is new.
fn remember(list: &mut Vec<String>, name: &str) -> bool {
    if list.iter().any(|id| id == name) {
        return false;
    }
    list.push(name.to_owned());
    if list.len() > DISMISSED {
        list.remove(0);
    }
    true
}

impl Book {
    pub fn add(&mut self, entry: Entry) {
        self.entries.insert(0, entry);
        self.entries.truncate(ENTRIES);
    }

    /// Replaces what was known about a session. The oldest one goes first.
    pub fn see(&mut self, target: &GoalTarget, at: u64, state: GoalState, text: &str) {
        let key = target.key();
        self.seen.retain(|seen| seen.key != key);
        let text = text.chars().take(TEXT).collect();
        let seen = Seen {
            key,
            at,
            state,
            text,
        };
        self.seen.push(seen);
        if self.seen.len() > SEEN {
            self.seen.remove(0);
        }
    }

    pub fn seen(&self, target: &GoalTarget) -> Option<&Seen> {
        let key = target.key();
        self.seen.iter().find(|seen| seen.key == key)
    }

    pub fn dismiss(&mut self, insight: &str) {
        remember(&mut self.dismissed, insight);
    }

    /// Returns whether it was new.
    pub fn read(&mut self, insight: &str) -> bool {
        remember(&mut self.read, insight)
    }

    pub fn spend(&mut self, day: &str, tokens: Tokens) {
        self.start(day);
        self.spent.requests += 1;
        self.spent.input += tokens.input;
        self.spent.output += tokens.output;
        self.spent.cached += tokens.cached;
    }

    pub fn reuse(&mut self, day: &str) {
        self.start(day);
        self.spent.reused += 1;
    }

    fn start(&mut self, day: &str) {
        if self.spent.day != day {
            self.spent = Spent {
                day: day.to_owned(),
                ..Spent::default()
            };
        }
    }
}

impl Geni {
    /// The account that the notes belong to. It stays the same when someone
    /// selects another profile and comes back.
    pub(crate) fn work_owner(&self) -> Result<String> {
        account::account(&self.root, &self.connection()?)
    }

    /// Nothing is created before there is something to keep.
    pub(crate) fn read_book(&self, owner: &str) -> Result<Book> {
        let Some(saved) = Vault::new(&self.root)?.read(record(owner))? else {
            return Ok(Book::default());
        };
        serde_json::from_str(&saved).context("Could not read Geni's activity.")
    }

    pub(crate) fn save_book(&self, owner: &str, book: &Book) -> Result<()> {
        // A test must not add a key to the person's own key store.
        #[cfg(test)]
        if self.pretend.is_some() {
            return Ok(());
        }
        let text = Zeroizing::new(serde_json::to_string(book)?);
        Vault::new(&self.root)?.save(record(owner), &text)
    }
}

fn record(owner: &str) -> Record {
    Record::GeniWork(Sha256::digest(owner.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(session: u64) -> GoalTarget {
        GoalTarget {
            host: None,
            session,
            version: "v".into(),
        }
    }

    #[test]
    fn a_long_history_keeps_its_newest_part_and_fits_the_record() {
        let mut book = Book::default();
        for index in 0..300 {
            book.add(Entry {
                at: index,
                label: "Sent a message".into(),
                detail: "é".repeat(200),
                session: Some(target(index)),
                show: None,
            });
            book.see(&target(index), index, GoalState::Idle, &"é".repeat(900));
            book.dismiss(&format!("task/{}", "a".repeat(64)));
            book.dismiss(&format!("task/{index}/{}", "a".repeat(64)));
        }
        assert_eq!(book.entries.len(), ENTRIES);
        assert_eq!(book.entries[0].at, 299);
        assert_eq!(book.seen(&target(299)).unwrap().text.chars().count(), TEXT);
        assert!(book.seen(&target(10)).is_none());
        assert_eq!(book.dismissed.len(), DISMISSED);
        // The vault takes up to 256 KiB.
        assert!(serde_json::to_string(&book).unwrap().len() < 200 * 1024);
    }

    #[test]
    fn a_new_day_starts_a_new_count() {
        let tokens = Tokens {
            input: 900,
            output: 100,
            cached: 600,
        };
        let mut book = Book::default();
        book.spend("2026-12-22", tokens);
        book.spend("2026-12-22", tokens);
        book.reuse("2026-12-22");
        assert_eq!((book.spent.requests, book.spent.input), (2, 1_800));
        assert_eq!((book.spent.cached, book.spent.reused), (1_200, 1));
        book.spend("2026-12-23", tokens);
        assert_eq!((book.spent.requests, book.spent.output), (1, 100));
    }

    #[test]
    fn the_latest_state_of_a_session_replaces_the_earlier_one() {
        let mut book = Book::default();
        book.see(&target(1), 1, GoalState::Working, "Reads the tests");
        book.see(&target(1), 2, GoalState::Idle, "The tests pass");
        assert_eq!(book.seen.len(), 1);
        assert_eq!(book.seen(&target(1)).unwrap().state, GoalState::Idle);
    }
}
