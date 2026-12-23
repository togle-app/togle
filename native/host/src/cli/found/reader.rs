//! Conversations that somebody has open in Togle. Reading happens in a thread:
//! a slow disk or a very long record never holds up a terminal.
use super::{Archive, Row, Stamp, history, row};
use crate::cli::prompt::Prompt;
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};
use togle_session::Chat;

/// Conversations kept in memory after they were read.
const KEPT: usize = 8;
const LOADING: &str = "Loading the conversation…";

struct Reading {
    archive: Archive,
    /// What the agent is doing, in its own words.
    line: Option<String>,
}

#[derive(Default)]
struct Reader {
    ready: Option<Reading>,
    problem: Option<String>,
    /// The state of the record when the last read began.
    seen: Option<Stamp>,
    /// That read only counts what the agent used earlier.
    counts: bool,
    work: Option<Receiver<Result<Reading>>>,
    used: Option<Instant>,
}

type Readers = BTreeMap<(PathBuf, u64), Reader>;
static READERS: LazyLock<Mutex<Readers>> = LazyLock::new(Mutex::default);

fn read(root: &Path, row: &Row, before: Option<Reading>) -> Result<Reading> {
    let mut reading = match before {
        Some(reading) => reading,
        None => Reading {
            archive: row.archive(root)?,
            line: None,
        },
    };
    reading.archive.follow_found(&mut reading.line)?;
    Ok(reading)
}

impl Reader {
    /// Take in what is done, and read on when the record changed.
    fn update(&mut self, root: &Path, row: &Row) {
        self.used = Some(Instant::now());
        if let Some(work) = &self.work {
            match work.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {}
                Ok(Ok(ready)) => {
                    self.problem = None;
                    self.ready = Some(ready);
                }
                Ok(Err(error)) => self.problem = Some(error.to_string()),
            }
            self.work = None;
        }
        let state = row.state();
        let same = self.seen == Some(state);
        let counting = |ready: &Reading| ready.archive.progress.counting();
        if same && (self.problem.is_some() || !self.ready.as_ref().is_some_and(counting)) {
            return;
        }
        let before = self.ready.as_ref().map(|ready| Reading {
            archive: ready.archive.clone(),
            line: ready.line.clone(),
        });
        let (tell, work) = sync_channel(1);
        let (root, row) = (root.to_owned(), row.clone());
        let started = std::thread::Builder::new()
            .name("togle-read-session".into())
            .spawn(move || {
                // A record that was cut or replaced is read again.
                let reading = read(&root, &row, before).or_else(|_| read(&root, &row, None));
                let _ = tell.send(reading);
            });
        if started.is_ok() {
            self.seen = Some(state);
            self.counts = same;
            self.work = Some(work);
        }
    }
}

fn with<T>(root: &Path, id: u64, show: impl FnOnce(&Row, &Reader) -> T) -> Result<T> {
    let row = row(root, id).context("This conversation is no longer on this computer.")?;
    let mut readers = READERS.lock().unwrap();
    let key = (root.to_owned(), id);
    if !readers.contains_key(&key) && readers.len() >= KEPT {
        let oldest = readers.iter().min_by_key(|(_, reader)| reader.used);
        if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
            readers.remove(&oldest);
        }
    }
    let reader = readers.entry(key).or_default();
    reader.update(root, &row);
    Ok(show(&row, reader))
}

/// The conversation as Chat shows it.
pub(super) fn chat(root: &Path, id: u64) -> Result<Chat> {
    with(root, id, |row, reader| {
        let session = row.session();
        // An external session has no local input channel. Its active turn
        // must still filter provisional text and the agent's own queue.
        let status = if session.waiting > 0 {
            Prompt::Waiting
        } else if session.working {
            Prompt::Working
        } else {
            Prompt::Unknown
        };
        let mut chat = match &reader.ready {
            Some(ready) => ready.archive.turn_snapshot(status),
            None => row.archive(root)?.snapshot(),
        };
        chat.can_resume = session.can_resume;
        chat.working = status == Prompt::Working;
        chat.progress = reader
            .ready
            .as_ref()
            .and_then(|ready| ready.line.clone())
            .filter(|_| chat.working);
        chat.notice = match (&reader.ready, &reader.problem) {
            (Some(_), _) => None,
            (None, Some(problem)) => Some(problem.clone()),
            (None, None) => Some(LOADING.into()),
        };
        Ok(chat)
    })?
}

/// The whole record that is in memory, for Continue and for older pages.
pub(super) fn archive(root: &Path, id: u64) -> Result<Archive> {
    with(root, id, |row, reader| {
        let Some(ready) = &reader.ready else {
            bail!(
                "{}",
                reader
                    .problem
                    .as_deref()
                    .unwrap_or("This conversation is still loading. Try again.")
            );
        };
        let mut archive = ready.archive.clone();
        archive.session = row.session();
        Ok(archive)
    })?
}

/// Wait until the conversation is read. Call this without the host's lock.
pub(crate) fn settle(root: &Path, id: u64, patience: Duration) {
    if !super::is(id) || history::path(root, id).exists() {
        return;
    }
    let limit = Instant::now() + patience;
    let reads = |row: &Row, reader: &Reader| {
        let new = !reader.counts || reader.seen != Some(row.state());
        reader.work.is_some() && new
    };
    while with(root, id, reads).unwrap_or(false) && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(10));
    }
}
