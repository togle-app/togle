//! Follow records from the same CLI that owns the master PTY. The reader
//! cannot launch a CLI, write to a provider file, paste input or answer a
//! request. Nothing is published until the original session is verified.
use super::{
    AgentPort, Archive, Launch, Provider, ResumeRecord, Session, State, found::usage::Figures,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    time::{Duration, Instant},
};

mod activity;
mod agy;
mod grok;
pub(super) use agy::file as agy_file;
pub(super) use grok::file as grok_file;
pub(super) use owner::agy_thread;
pub(super) mod claude;
mod count;
mod hermes;
mod jsonl;
mod merge;
mod owner;
mod part;
#[cfg(feature = "geni-api")]
pub(super) mod review;
mod search;
#[cfg(test)]
mod tests;
mod turn;
pub(crate) use agy::step_usage as agy_step_usage;
pub(super) use hermes::{
    database as hermes_database, identify as hermes_thread, latest as hermes_latest,
};
pub(super) use jsonl::codex_request;
use merge::Message;
pub(super) use merge::Progress;
#[cfg(windows)]
pub(super) use owner::writer as codex_writer;
pub(super) use owner::{Program, threads as codex_threads};
#[cfg(all(test, windows))]
pub(super) use owner::{pretend, questions};
pub(crate) use part::Older;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Cursor {
    /// Last event observed by this run of the CLI. Resuming a saved
    /// transcript must not present an old answer as a newly finished turn.
    #[serde(skip)]
    report: Option<super::status::Report>,
    /// Codex can repeat one answer in both response_item and event_msg.
    /// Preserve only recent fingerprints across incremental reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    codex_replies: Vec<u64>,
    /// What the records before `offset` say about the use of the agent.
    #[serde(default, skip_serializing_if = "Figures::is_empty")]
    usage: Figures,
    key: String,
    offset: u64,
    anchor: String,
    skip: bool,
    paginated: bool,
    #[cfg(feature = "geni-api")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end: Option<review::End>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hermes_id: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    grok_reply: String,
}

impl Progress {
    /// A discovered thread can be resumed directly from a live in-memory
    /// snapshot. Its old result is history even when the restart was fast.
    pub(super) fn begin_run(&mut self) -> u64 {
        self.cursor.report = None;
        self.cursor.offset
    }

    pub(super) fn report(&self) -> Option<super::status::Report> {
        self.cursor.report
    }
}

impl Cursor {
    fn bind(&mut self, source: &ResumeRecord) -> Result<()> {
        // UI preferences may change at exit. They are checked on every read
        // but should not invalidate the record boundary of the original file.
        let material = serde_json::to_vec(&(
            source.binding.provider,
            &source.binding.id,
            &source.folder,
            &source.thread,
        ))?;
        let key = format!("{:x}", Sha256::digest(material));
        ensure!(
            self.key.is_empty() || self.key == key,
            "The original conversation changed"
        );
        self.key = key;
        Ok(())
    }
}

impl Archive {
    pub(super) fn check_index(&self, source: &ResumeRecord) -> Result<()> {
        let mut cursor = self.progress.cursor.clone();
        ensure!(!cursor.key.is_empty() && cursor.offset > 0);
        cursor.bind(source)?;
        let mut file = std::fs::File::open(source.file()?)?;
        ensure!(jsonl::anchor(&mut file, cursor.offset)? == cursor.anchor);
        Ok(())
    }

    pub(super) fn original_hermes_thread(&self, source: &ResumeRecord) -> Result<String> {
        hermes::verify(source, &self.progress.cursor)
    }
    // The first part of a rollout staged by the earlier app is already in
    // the imported archive. Native checkpoints need their public rows
    // restored from the beginning, after the verified metadata record.
    pub(super) fn load_codex_history(
        &mut self,
        file: &std::path::Path,
        offset: u64,
        paginated: bool,
        delivered: Vec<crate::codex::DeliveredImages>,
    ) -> Result<()> {
        let source = self
            .resume
            .as_ref()
            .context("Missing Codex session")?
            .clone();
        let mut stream = std::fs::File::open(file)?;
        let length = stream.metadata()?.len();
        ensure!(offset <= length, "The saved Codex session was shortened");
        let mut cursor = Cursor {
            paginated,
            offset,
            anchor: jsonl::anchor(&mut stream, offset)?,
            ..Default::default()
        };
        cursor.bind(&source)?;
        // Use the same public-message parser as live sessions. Input paths,
        // tool payloads and system messages stay out of the recovered chat.
        let mut read = Read {
            source,
            cursor,
            messages: Vec::new(),
            more: false,
            until: None,
        };
        let mut pictures = std::collections::BTreeMap::new();
        while read.cursor.offset < length {
            let previous = read.cursor.offset;
            jsonl::append(&mut read, &mut stream)?;
            for message in &read.messages {
                if message.user
                    && let Some(id) = &message.source_id
                    && let Some(row) = delivered.iter().find(|row| &row.message == id)
                {
                    pictures.insert(message.card_id(), row.images.clone());
                }
            }
            self.merge(std::mem::take(&mut read.messages));
            ensure!(
                read.cursor.offset > previous && read.cursor.offset <= length,
                "The saved Codex session changed or has an incomplete record"
            );
        }
        for card in &mut self.messages {
            if card.user
                && let Some(images) = pictures.remove(&card.id)
            {
                card.images = images;
            }
        }
        self.progress.cursor = read.cursor;
        Ok(())
    }

    // A copied Claude transcript was already imported and matched by UUID.
    // Start at the end of that copy before Claude can append to the file.
    pub(super) fn continue_copy(&mut self, record: ResumeRecord) -> Result<()> {
        if let Some(old) = self.resume.as_ref() {
            ensure!(
                old.same_thread(&record),
                "The original Claude thread changed"
            );
        }
        if self.progress.cursor.key.is_empty() {
            let mut file = std::fs::File::open(record.file()?)?;
            let offset = file.metadata()?.len();
            self.progress.cursor.bind(&record)?;
            self.progress.cursor.offset = offset;
            self.progress.cursor.anchor = jsonl::anchor(&mut file, offset)?;
        }
        self.resume = Some(record);
        Ok(())
    }
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// Only open provider databases and their ordinary sidecars in place.
/// Never create a store, migrate it, or open a linked WAL from elsewhere.
pub(in crate::cli) fn database(path: &std::path::Path) -> Result<rusqlite::Connection> {
    use rusqlite::{Connection, OpenFlags};
    let parent = path
        .parent()
        .context("Missing database folder")?
        .canonicalize()?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("Invalid database name")?;
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let file = parent.join(format!("{name}{suffix}"));
        match file.symlink_metadata() {
            Ok(meta) => ensure!(
                meta.is_file() && file.canonicalize()?.parent() == Some(&parent),
                "Unexpected agent history location"
            ),
            Err(e) if !suffix.is_empty() && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let db = Connection::open_with_flags(
        parent.join(name),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(30))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    Ok(db)
}

struct Read {
    source: ResumeRecord,
    cursor: Cursor,
    messages: Vec<Message>,
    more: bool,
    /// Leave out the records that begin here or later.
    until: Option<u64>,
}

impl Read {
    fn next(session: &Session, source: ResumeRecord, mut cursor: Cursor) -> Result<Self> {
        if cursor.key.is_empty() {
            source.verify(session)?;
        } else {
            source.check(session)?;
        }
        cursor.bind(&source)?;
        let mut read = Self {
            source,
            cursor,
            messages: Vec::new(),
            more: false,
            until: None,
        };
        match read.source.binding.provider {
            Provider::Hermes => hermes::read(&mut read)?,
            Provider::Antigravity => agy::read(&mut read)?,
            Provider::Grok | Provider::Claude | Provider::Codex => {
                jsonl::read(&mut read)?;
                // The conversation goes on without these figures.
                let _ = count::earlier(&read.source, &mut read.cursor);
                count::size(&read.source, &mut read.cursor);
            }
        }
        read.source.check(session)?;
        Ok(read)
    }
}

impl Launch {
    /// Reads the conversation that its agent has open right now. For Codex the
    /// proof comes last, so a record that can't be read never leads to one.
    /// `locks` becomes what was seen on the way.
    fn active(
        &self,
        locks: &mut Vec<String>,
        read: impl FnOnce(ResumeRecord) -> Option<Read>,
    ) -> Option<Read> {
        match self {
            Self::Codex(launch) | Self::Antigravity(launch) => launch.active(locks, read),
            Self::Hermes(launch) => launch.active().and_then(read),
        }
    }

    fn at_exit(&self, port: &AgentPort) -> Option<ResumeRecord> {
        let tail = port.successful_exit_tail()?;
        match self {
            Self::Codex(launch) | Self::Antigravity(launch) => {
                launch.resolve(&tail, port.activity().1)
            }
            Self::Hermes(launch) => launch.resolve(&tail),
        }
    }
}

impl ResumeRecord {
    fn same_thread(&self, other: &Self) -> bool {
        self.folder == other.folder
            && self.private_server == other.private_server
            && self.binding.id == other.binding.id
            && self.binding.provider == other.binding.provider
            && (self.thread == other.thread
                || (self.binding.provider == Provider::Hermes
                    && other.thread.starts_with("local-")
                    && other.thread.len() == 22
                    && self.thread.starts_with(&other.thread)))
            && self.rollout == other.rollout
            && self.original_header == other.original_header
    }
}

/// What one look at the record brought.
struct Looked {
    read: Option<Read>,
    ended: Instant,
    locks: Vec<String>,
}

#[derive(Default)]
pub(super) struct Follower {
    pending: Option<Receiver<Looked>>,
    last: Option<(Instant, u64)>,
    search: search::Search,
    finished: bool,
    #[cfg(feature = "geni-api")]
    verified: bool,
    pub(super) line: Option<String>,
}

/// The last answer can get into the record a moment after the turn.
const AFTER_A_TURN: Duration = Duration::from_secs(3);

impl Follower {
    /// Reads the record again without waiting. This doesn't speed up the
    /// search for a conversation, since a flickering screen asks for it too.
    pub(super) fn now(&mut self) {
        self.last = None;
    }
}

impl State {
    pub(super) fn follow(&mut self, port: &AgentPort, revision: u64) {
        if self.follow.finished || port.ended() {
            return;
        }
        if let Some(reader) = self.follow.pending.as_ref() {
            let result = match reader.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.follow.search.ended(Instant::now(), Vec::new());
                    None
                }
                Ok(looked) => {
                    self.follow.search.ended(looked.ended, looked.locks);
                    looked.read
                }
            };
            self.follow.pending = None;
            if let Some(read) = result {
                // The worker has already checked ownership after reading.
                // An exit between polls must not discard that evidence.
                if port.ended() {
                    self.finish_with(port, Some(read));
                    return;
                }
                let more = read.more;
                let counting = read.cursor.usage.earlier().is_some();
                if self.accept(read).is_ok() {
                    if more || counting {
                        self.follow.last = None;
                    }
                    #[cfg(feature = "geni-api")]
                    {
                        self.follow.verified = !more;
                    }
                }
            }
        }
        if self.archive.resume.is_none() {
            // Nothing is known to be read yet, however often the screen
            // changes. A look can cost more than all other work of the host.
            let pid = self.archive.session.pid;
            let sign = search::Sign {
                pid,
                entered: port.entered(),
                turn: self.turns.newest(),
            };
            if self.launch.is_none() || !self.follow.search.due(sign, Instant::now()) {
                return;
            }
            if let Some(Launch::Codex(launch) | Launch::Antigravity(launch)) = &mut self.launch {
                launch.runs_in(port, pid);
            }
        } else if let Some((last, previous)) = self.follow.last {
            let busy = previous != revision
                || self.last_sent == Some(revision)
                || self.status == super::prompt::Prompt::Working
                || self
                    .idle
                    .is_some_and(|since| since.elapsed() < AFTER_A_TURN);
            let interval = if busy {
                Duration::from_millis(400)
            } else {
                Duration::from_secs(3)
            };
            if last.elapsed() < interval {
                return;
            }
        }
        let known = self.archive.resume.clone();
        let launch = self.launch.clone();
        let cursor = self.archive.progress.cursor.clone();
        let session = self.archive.session.clone();
        let (tx, rx) = sync_channel(1);
        self.follow.last = Some((Instant::now(), revision));
        #[cfg(feature = "geni-api")]
        {
            self.follow.verified = false;
        }
        // Slow disks, a busy SQLite store and writer-lock lookup must not
        // block terminal keystrokes, shell switching or draft updates.
        let task = std::thread::Builder::new()
            .name("togle-cli-history".into())
            .spawn(move || {
                let mut locks = Vec::new();
                let next = |record| Read::next(&session, record, cursor).ok();
                let read = match known {
                    Some(record) => next(record),
                    None => launch.and_then(|launch| launch.active(&mut locks, next)),
                };
                let _ = tx.send(Looked {
                    read,
                    ended: Instant::now(),
                    locks,
                });
            });
        if task.is_ok() {
            self.follow.pending = Some(rx);
        }
    }

    fn accept(&mut self, read: Read) -> Result<()> {
        let current = self.archive.resume.as_ref();
        ensure!(
            current.is_none_or(|known| known.same_thread(&read.source)),
            "Unexpected CLI thread"
        );
        if current == Some(&read.source)
            && let Some(update) = self.archive.progress.live_only(&read.messages)
        {
            // Restarting from the previous checkpoint replays at most a
            // transient update. No message ID or receipt can change.
            self.archive.progress.cursor = read.cursor;
            update.apply(&mut self.follow.line);
            return Ok(());
        }
        let mut next = self.archive.clone();
        next.empty_start = None;
        next.resume = Some(read.source);
        let update = next.merge(read.messages);
        next.progress.cursor = read.cursor;
        self.replace(next)?;
        update.apply(&mut self.follow.line);
        Ok(())
    }

    pub(super) fn finish(&mut self, port: &AgentPort) {
        if self.follow.finished || !port.ended() {
            return;
        }
        // Never block shutdown on a filesystem lookup. Only a completed
        // read has the second proof of ownership from the running process.
        let read = self
            .follow
            .pending
            .take()
            .and_then(|answer| answer.try_recv().ok())
            .and_then(|look| look.read);
        self.finish_with(port, read);
    }

    fn finish_with(&mut self, port: &AgentPort, read: Option<Read>) {
        self.follow.finished = true;
        self.requests.close();
        self.follow.line = None;
        if self.archive.resume.is_none()
            && matches!(self.launch, Some(Launch::Codex(_)))
            && let Some(read) = read
            && read.source.verify(&self.archive.session).is_ok()
        {
            let _ = self.accept(read);
        }
        // The verified, full ID takes precedence over an abbreviated exit
        // summary. Recheck preferences at exit only for that very same ID.
        let mut source = self.archive.resume.clone();
        if let Some(mut resolved) = self.launch.take().and_then(|launch| launch.at_exit(port))
            && source
                .as_ref()
                .is_none_or(|record| record.same_thread(&resolved))
        {
            if let Some(record) = &source {
                resolved.thread.clone_from(&record.thread);
            }
            source = Some(resolved);
        }
        // Finish types a single /exit. Every other Enter may have submitted
        // work, even when a provider's transcript is missing or unreadable.
        if let Some(mut start) = self.empty_start.take()
            && port.entered() == u64::from(self.exit_sent)
            && !matches!(port.exit(), Some(togle_session::ProgramExit::Failed(_)))
            && source.as_ref().is_none_or(|source| {
                source.binding.provider == Provider::Grok && source.file().is_err()
            })
        {
            if start.binding.provider == Provider::Codex {
                // An unresolved exit hint may name a real, missing rollout.
                if self.was_stopped(port)
                    || port.successful_exit_tail().is_some_and(|tail| {
                        super::resume::exit_text(&tail).contains("codex resume ")
                    })
                {
                    return;
                }
                let Ok(binding) = start.binding.codex_at_exit() else {
                    return;
                };
                start.binding = binding;
            }
            let mut next = self.archive.clone();
            next.resume = None;
            if next.check_empty(&start).is_ok() {
                next.empty_start = Some(start);
                let _ = self.replace(next);
                return;
            }
        }
        let Some(source) = source else { return };
        // A short-lived CLI can finish before the first poll. Read its last
        // complete records exactly once even if no Chat tab was ever open.
        if let Ok(read) = Read::next(
            &self.archive.session,
            source.clone(),
            self.archive.progress.cursor.clone(),
        ) {
            let _ = self.accept(read);
        } else if self.archive.resume.as_ref() != Some(&source) {
            // Keep a confirmed exit handoff even on versions without a
            // supported transcript, or if the provider database is busy.
            let mut next = self.archive.clone();
            next.empty_start = None;
            next.resume = Some(source);
            let _ = self.replace(next);
        }
    }
}
