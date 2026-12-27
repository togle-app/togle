//! Compatibility for a Windows Dev viewer awaiting a host upgrade. Use the
//! same rollout parser as the owner, only for a verified, live local PTY.
//! Never infer a question from Markdown or from text printed by the program.
use super::{base_archive, evidence::Turns, found};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::{Duration, Instant, SystemTime},
};
use togle_session::{
    AgentStatus, Chat, ChatRequest, Prompt, Provider, Session,
    codex_questions::{self, Pending},
};

// Chat is read on a background connection. The command connection in this
// process must only accept cards the reader actually displayed.
type Key = (PathBuf, u64);
static OPEN: Mutex<BTreeMap<Key, Watch>> = Mutex::new(BTreeMap::new());
const STAGED: u64 = 0x5154_0000_0000_0000;
static NEXT: AtomicU64 = AtomicU64::new(STAGED);
const STALE: &str = "This question changed. Check the conversation again.";

#[derive(PartialEq)]
struct Source {
    file: PathBuf,
    created: SystemTime,
    thread: String,
    profile: String,
    pid: u32,
    started: u64,
}

impl Source {
    fn local(root: &Path, id: u64) -> Result<Self> {
        let archive = base_archive(root, id)?;
        let session = &archive.session;
        let resume = archive.resume.context(STALE)?;
        let profile = session.cli.as_ref().context(STALE)?;
        ensure!(
            !session.ended && session.outside.is_none() && profile.provider == Provider::Codex,
            STALE
        );
        resume.verify(session)?;
        let file = resume.file()?;
        let handle = File::open(&file)?;
        let created = handle.metadata()?.created()?;
        // A Togle-owned resume can originate in either the CLI or the editor.
        let mut header = Vec::new();
        BufReader::new(handle.take(512 * 1024)).read_until(b'\n', &mut header)?;
        let row: serde_json::Value = serde_json::from_slice(&header)?;
        let meta = &row["payload"];
        ensure!(
            row["type"] == "session_meta"
                && meta["id"] == resume.thread
                && matches!(meta["source"].as_str(), Some("cli" | "vscode"))
                && meta["forked_from_id"].is_null()
                && (meta["thread_source"].is_null() || meta["thread_source"] == "user")
                && (meta["session_id"].is_null() || meta["session_id"] == resume.thread)
                && Path::new(meta["cwd"].as_str().context(STALE)?).canonicalize()? == resume.folder,
            STALE
        );
        Ok(Self {
            file,
            created,
            thread: resume.thread,
            profile: profile.id.clone(),
            pid: session.pid,
            started: found::started(session.pid).context(STALE)?,
        })
    }

    fn matches(&self, row: &Session) -> bool {
        row.pid == self.pid
            && !row.ended
            && row.outside.is_none()
            && !row.sign_in
            && row
                .cli
                .as_ref()
                .is_some_and(|p| p.provider == Provider::Codex && p.id == self.profile)
    }
}

struct Watch {
    source: Source,
    turns: Turns,
    last: Instant,
    cards: Vec<(u64, Pending)>,
    offered: BTreeSet<u64>,
    sent: BTreeSet<u64>,
}

impl Watch {
    fn new(source: Source) -> Self {
        Self {
            turns: Turns::new(source.file.clone(), &source.thread, 0),
            source,
            last: Instant::now(),
            cards: Vec::new(),
            offered: BTreeSet::new(),
            sent: BTreeSet::new(),
        }
    }

    fn refresh(&mut self) -> Result<bool> {
        let (pending, complete) = self.turns.current_questions(self.source.started)?;
        self.cards.retain(|(_, q)| pending.contains(q));
        self.offered
            .retain(|id| self.cards.iter().any(|(n, _)| n == id));
        self.sent
            .retain(|id| self.cards.iter().any(|(n, _)| n == id));
        for question in pending {
            if !self.cards.iter().any(|(_, q)| question == q) {
                self.cards
                    .push((NEXT.fetch_add(1, Ordering::Relaxed), question.clone()));
            }
        }
        self.last = Instant::now();
        Ok(complete)
    }

    fn unanswered(&self) -> impl Iterator<Item = &(u64, Pending)> {
        self.cards.iter().filter(|(id, _)| !self.sent.contains(id))
    }

    fn present(&mut self, requests: &mut Vec<ChatRequest>) {
        for (id, q) in &self.cards {
            if !self.sent.contains(id) {
                self.offered.insert(*id);
                requests.push(ChatRequest {
                    id: *id,
                    prompt: Prompt::Questions {
                        questions: vec![q.question()],
                    },
                });
            }
        }
    }

    fn prepare(&mut self, source: &Source, request: u64, item: &str, text: &str) -> Result<String> {
        ensure!(
            self.source == *source && self.offered.contains(&request),
            STALE
        );
        ensure!(
            togle_session::QuestionAnswer::valid_text(text),
            "Enter a valid answer."
        );
        ensure!(self.refresh().ok() == Some(true), STALE);
        let (_, pending) = self
            .unanswered()
            .find(|(n, q)| *n == request && q.id() == item)
            .context(STALE)?;
        let reply = pending.reply(text);
        ensure!(
            togle_session::quote::fits_reply(&reply),
            "Shorten this answer while the host update is pending."
        );
        self.sent.insert(request);
        Ok(reply)
    }
}

fn eligible(chat: &Chat) -> bool {
    chat.working && !chat.disconnected && chat.pending.is_empty() && chat.asks.is_none()
}

/// Warm up active conversations even when the window is on Terminal or a
/// different task. A single bounded queue discards redundant list refreshes.
type Scan = Vec<(Key, u32)>;
static SCANNER: LazyLock<Option<SyncSender<Scan>>> = LazyLock::new(|| {
    let (tx, rx) = sync_channel::<Scan>(1);
    std::thread::Builder::new()
        .name("local-codex-questions".into())
        .spawn(move || {
            for batch in rx {
                for (key, pid) in batch {
                    read(key, Some(pid), None);
                }
            }
        })
        .ok()
        .map(|_| tx)
});

fn read(key: Key, pid: Option<u32>, chat: Option<&mut Chat>) {
    let Ok(mut all) = OPEN.lock() else { return };
    all.retain(|_, watch| watch.last.elapsed() < Duration::from_secs(60));
    if let Some(watch) = all.get(&key)
        && pid.is_some_and(|pid| pid != watch.source.pid)
    {
        all.remove(&key);
    }
    if !all.contains_key(&key) {
        // Do the potentially large initial read outside the shared lock.
        drop(all);
        let Ok(source) = Source::local(&key.0, key.1) else {
            return;
        };
        if pid.is_some_and(|pid| pid != source.pid) {
            return;
        }
        let mut watch = Watch::new(source);
        if watch.refresh().is_err() {
            return;
        }
        let Ok(again) = OPEN.lock() else { return };
        all = again;
        all.entry(key.clone()).or_insert(watch);
    }
    let Some(watch) = all.get_mut(&key) else {
        return;
    };
    if watch.refresh().is_err() {
        all.remove(&key);
        return;
    }
    if let Some(chat) = chat {
        watch.present(&mut chat.pending);
        watch.turns.hide_question_copies(chat);
    }
}

pub(crate) fn show(root: &Path, id: u64, chat: &mut Chat) {
    let key = (root.to_owned(), id);
    if eligible(chat) {
        read(key, None, Some(chat));
    } else if let Ok(mut all) = OPEN.lock() {
        // A concurrent terminal prompt can briefly hide a card. Preserve
        // its stable id and any sent marker until the rollout resolves it.
        if chat.disconnected {
            all.remove(&key);
        } else if let Some(watch) = all.get_mut(&key) {
            watch.offered.clear();
        }
    }
}

pub(crate) fn status(root: &Path, rows: &mut [Session]) {
    // Never delay a repaint behind disk IO on the reader connection.
    let Ok(all) = OPEN.try_lock() else { return };
    let mut scan = Vec::new();
    for row in rows {
        if !row.working
            || row.pid == 0
            || row.ended
            || row.sign_in
            || row.outside.is_some()
            || !row
                .cli
                .as_ref()
                .is_some_and(|p| p.provider == Provider::Codex)
        {
            continue;
        }
        let key = (root.to_owned(), row.id);
        let watch = all.get(&key).filter(|w| w.source.matches(row));
        if watch.is_none_or(|w| w.last.elapsed() >= Duration::from_millis(650)) {
            scan.push((key, row.pid));
        }
        if watch.is_some_and(|w| {
            w.last.elapsed() < Duration::from_secs(3) && w.unanswered().next().is_some()
        }) {
            row.set_agent_status(AgentStatus::Waiting);
        }
    }
    drop(all);
    if !scan.is_empty()
        && let Some(sender) = SCANNER.as_ref()
    {
        let _ = sender.try_send(scan);
    }
}

pub(crate) fn ours(request: u64, answers: &[(String, String)]) -> bool {
    request >> 48 == STAGED >> 48 && answers.iter().any(|(id, _)| codex_questions::is_async(id))
}

pub(crate) fn answer(
    root: &Path,
    id: u64,
    request: u64,
    answers: &[(String, String)],
    rows: &[Session],
    chat: &Chat,
) -> Result<String> {
    ensure!(eligible(chat), STALE);
    ensure!(
        chat.queue.accepts
            && !chat.queue.holds
            && !chat.queue.stopping
            && !chat.queue.paused
            && chat.queued.iter().all(|row| row.kept_back()),
        "Finish the current input in Terminal before answering."
    );
    let [(item, text)] = answers else {
        anyhow::bail!(STALE)
    };
    let current = Source::local(root, id).ok().context(STALE)?;
    ensure!(
        rows.iter().any(|row| row.id == id && current.matches(row)),
        STALE
    );
    let mut all = OPEN.lock().ok().context(STALE)?;
    let watch = all.get_mut(&(root.to_owned(), id)).context(STALE)?;
    watch.prepare(&current, request, item, text)
}

pub(crate) fn refused(root: &Path, id: u64, request: u64) {
    if let Ok(mut all) = OPEN.lock()
        && let Some(watch) = all.get_mut(&(root.to_owned(), id))
    {
        watch.sent.remove(&request);
    }
}

#[cfg(test)]
mod tests;
