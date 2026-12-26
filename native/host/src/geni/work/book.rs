//! What Geni did and what someone last read about their agents. It belongs to
//! one account and stays encrypted on this computer, like the conversations.
use super::Tokens;
use crate::{
    geni::{Geni, account, older::Older},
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

/// So many of the latest entries are in the book. The others are in the older
/// history.
const ENTRIES: usize = 100;
const SEEN: usize = 256;
const DISMISSED: usize = 500;
/// The vault takes up to 256 KiB.
const LARGEST: usize = 240 * 1024;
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
    }

    /// What has no room beside the latest entries, the oldest first.
    pub fn over(&self) -> Vec<Entry> {
        self.entries.iter().skip(ENTRIES).rev().cloned().collect()
    }

    pub fn shorten(&mut self) {
        self.entries.truncate(ENTRIES);
    }

    /// The text of a book that fits. What someone read longest ago goes first.
    fn written(&self) -> Result<Zeroizing<String>> {
        let mut text = Zeroizing::new(serde_json::to_string(self)?);
        let mut book = None;
        while text.len() > LARGEST {
            let book = book.get_or_insert_with(|| self.clone());
            if book.seen.is_empty() {
                break;
            }
            book.seen.drain(..book.seen.len().min(16));
            text = Zeroizing::new(serde_json::to_string(book)?);
        }
        Ok(text)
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
        let text = book.written()?;
        Vault::new(&self.root)?.save(record(owner), &text)
    }

    /// Entries that leave the book, the oldest first.
    pub(crate) fn keep_activity(&self, owner: &str, entries: &[Entry]) -> Result<()> {
        #[cfg(test)]
        if self.pretend.is_some() {
            return Ok(());
        }
        let rows: Vec<_> = entries
            .iter()
            .map(|entry| Ok((name(entry)?, entry)))
            .collect::<Result<_>>()?;
        Older::new(&self.root).keep(&shelf(owner), rows)
    }

    /// Entries that left the book, the newest first, and where the next ones
    /// go on.
    pub(crate) fn earlier_activity(
        &self,
        owner: &str,
        before: &str,
        most: usize,
    ) -> Result<(Vec<Entry>, Option<String>)> {
        let older = Older::new(&self.root);
        let (entries, more) = older.page(&shelf(owner), Some(before), most, 256 * 1024)?;
        let next = entries.last().filter(|_| more).map(name).transpose()?;
        Ok((entries, next))
    }

    pub(crate) fn has_earlier_activity(&self, owner: &str) -> bool {
        Older::new(&self.root).has(&shelf(owner))
    }
}

fn shelf(owner: &str) -> String {
    format!("activity/{:x}", Sha256::digest(owner.as_bytes()))
}

/// Tells two entries of the same moment apart.
fn name(entry: &Entry) -> Result<String> {
    let text = Zeroizing::new(serde_json::to_vec(entry)?);
    let words = format!("{:x}", Sha256::digest(&*text));
    Ok(format!("{}/{}", entry.at, &words[..16]))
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
    fn the_book_keeps_the_newest_part_and_fits_the_record() {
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
        for index in 0..DISMISSED {
            book.dismiss(&format!("alert/{index}/{}", "a".repeat(64)));
        }
        let over = book.over();
        assert_eq!((over.len(), over[0].at, over[199].at), (200, 0, 199));
        book.shorten();
        assert_eq!(book.entries.len(), ENTRIES);
        assert_eq!(book.entries[0].at, 299);
        assert_eq!(book.seen(&target(299)).unwrap().text.chars().count(), TEXT);
        assert!(book.seen(&target(10)).is_none());
        assert_eq!(book.dismissed.len(), DISMISSED);
        assert!(book.written().unwrap().len() <= LARGEST);
        for index in 0..300 {
            book.see(&target(index), index, GoalState::Idle, &"漢".repeat(900));
        }
        let text = book.written().unwrap();
        assert!(text.len() <= LARGEST);
        let saved: Book = serde_json::from_str(&text).unwrap();
        assert!(saved.seen(&target(299)).is_some() && saved.seen.len() < SEEN);
        assert_eq!(saved.entries, book.entries);
    }

    #[test]
    fn entries_that_left_the_book_come_back_in_parts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let geni = Geni::new(root.path().into());
        let entry = |at| Entry {
            at,
            label: "Sent a message".into(),
            detail: format!("Message {at}"),
            session: None,
            show: None,
        };
        // Two of the same moment.
        let entries: Vec<_> = (0..150).map(|at| entry(at / 2 + at % 2)).collect();
        assert!(!geni.has_earlier_activity("one"));
        geni.keep_activity("one", &entries[..100])?;
        geni.keep_activity("one", &entries[100..])?;
        assert!(geni.has_earlier_activity("one") && !geni.has_earlier_activity("another"));
        let (mut before, mut all) = (String::new(), Vec::new());
        loop {
            let (part, next) = geni.earlier_activity("one", &before, 40)?;
            all.extend(part);
            match next {
                Some(next) => before = next,
                None => break,
            }
        }
        assert_eq!(all.first(), entries.last());
        assert!(all.len() >= 75 && all.iter().any(|row| row.at == 0));
        Ok(())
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
