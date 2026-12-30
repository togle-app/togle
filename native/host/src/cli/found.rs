//! Conversations that agent programs keep on this computer and that Togle did
//! not start. This only reads: the folders of the agents stay as they are.
//! Continue turns one of them into a session of Togle with the same number,
//! so its links, its name and its place in a group stay.
use super::{Archive, ResumeRecord, history, profile};
use crate::local::{self, accounts};
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::Metadata,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    time::{Duration, Instant, SystemTime},
};
use togle_session::{AgentProfile, Chat, ImportedConversation, Outside, Provider, Session};

mod agy;
mod claude;
mod codex;
mod files;
mod grok;
mod hermes;
mod open;
#[cfg(windows)]
pub(super) fn started(pid: u32) -> Option<u64> {
    open::alive(pid).filter(|at| *at > 0)
}
#[cfg(windows)]
pub(in crate::cli) use open::began;
pub(in crate::cli) use open::{program, said};
pub(in crate::cli) mod pictures;
mod reader;
mod takeover;
#[cfg(test)]
mod tests;
pub(in crate::cli) mod usage;

pub(crate) use open::alive;
pub(crate) use pictures::picture;
pub(crate) use reader::settle;
pub(crate) use takeover::Takeover;

/// Numbers of these conversations. Togle's own sessions count up below them
/// and imported ones lie above.
pub(crate) const BASE: u64 = 1 << 51;

/// How often the folders are looked at while someone has the list open.
const EVERY: Duration = Duration::from_secs(4);
/// New accounts and programs show up more rarely. Each file is asked again
/// then too, even when its folder shows no change.
const ACCOUNTS_EVERY: Duration = Duration::from_secs(60);
/// The newest conversations of one account.
const MOST: usize = 400;
const TITLE: usize = 90;

/// The same conversation in the hands of Togle and of its agent.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Thread {
    pub provider: Provider,
    pub profile: String,
    pub thread: String,
}

impl Thread {
    pub fn imported(source: &ImportedConversation) -> Self {
        Self {
            provider: source.provider,
            profile: source.profile.clone(),
            thread: source.thread.clone(),
        }
    }
}

/// What a session of Togle can tell before its agent names the conversation.
pub(crate) struct Starting {
    pub provider: Provider,
    pub profile: String,
    pub folder: PathBuf,
    pub since: u64,
}

#[derive(Clone)]
struct Row {
    id: u64,
    codex_fork: bool,
    profile: AgentProfile,
    thread: String,
    folder: PathBuf,
    /// The folder of the agent.
    home: PathBuf,
    /// Its place in there. Hermes has a database instead.
    file: Option<PathBuf>,
    title: String,
    created: u64,
    updated: u64,
    /// Its folder is still there, and the agent finds the conversation in it.
    continues: bool,
    open: Option<open::Open>,
    /// A Claude note distinguishes idle from busy. Only a completed turn
    /// recorded after this program started distinguishes ready from idle.
    result: Option<(u64, togle_session::AgentStatus)>,
}

/// What one look at a file told, until the file changes.
#[derive(Clone)]
struct Head {
    title: String,
    folder: PathBuf,
    created: u64,
    continues: bool,
    window: bool,
    codex_fork: bool,
    result: Option<(u64, togle_session::AgentStatus)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    changed: SystemTime,
}

impl Stamp {
    fn of(data: &Metadata) -> Option<Self> {
        data.is_file().then_some(())?;
        Some(Self {
            size: data.len(),
            changed: data.modified().ok()?,
        })
    }
}

type Heads = HashMap<PathBuf, (Stamp, Option<Head>)>;

/// What a look passes on to the next one.
#[derive(Default)]
struct Memory {
    heads: Heads,
    files: files::Files,
}

/// A conversation file, and when its agent last wrote to it.
struct Record {
    path: PathBuf,
    thread: String,
    stamp: Stamp,
}

#[derive(Default)]
struct Finder {
    rows: Arc<Vec<Row>>,
    memory: Memory,
    looked: Option<Instant>,
    accounts: Option<Instant>,
    work: Option<Receiver<(Vec<Row>, Memory)>>,
}

static FINDERS: LazyLock<Mutex<BTreeMap<PathBuf, Finder>>> = LazyLock::new(Mutex::default);

pub(crate) fn is(id: u64) -> bool {
    (BASE..super::IMPORTED_SESSION_BASE).contains(&id)
}

pub(crate) fn number(provider: Provider, profile: &str, thread: &str) -> u64 {
    let mut hash = Sha256::new();
    for part in [provider.key(), profile, thread] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    let bytes: [u8; 8] = hash.finalize()[..8].try_into().expect("eight bytes");
    BASE | (u64::from_be_bytes(bytes) & (BASE - 1))
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|time| u64::try_from(time.as_millis()).ok())
        .unwrap_or_default()
}

/// One line without credentials, the way a list shows it.
fn title(text: &str) -> String {
    let cut = &text[..text.floor_char_boundary(2000)];
    let line = togle_session::credentials::redacted(cut, 2000);
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TITLE {
        return line;
    }
    let short: String = line.chars().take(TITLE - 1).collect();
    format!("{}…", short.trim_end())
}

impl Finder {
    /// Take in a finished look, and start the next one when it is time. The
    /// first one and then one each minute look at the whole.
    fn poll(
        &mut self,
        root: &Path,
        now: Instant,
        look: impl FnOnce(&Path, &mut Memory, bool) -> Vec<Row> + Send + 'static,
    ) {
        let within =
            |last: Option<Instant>, time| last.is_some_and(|last| now.duration_since(last) < time);
        if let Some(work) = &self.work {
            match work.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {}
                Ok((rows, memory)) => {
                    self.rows = Arc::new(rows);
                    self.memory = memory;
                }
            }
            self.work = None;
            self.looked = Some(now);
        }
        if within(self.looked, EVERY) {
            return;
        }
        let mut memory = std::mem::take(&mut self.memory);
        let whole = !within(self.accounts, ACCOUNTS_EVERY);
        if whole {
            self.accounts = Some(now);
        }
        let (tell, work) = sync_channel(1);
        let root = root.to_owned();
        let started = std::thread::Builder::new()
            .name("togle-sessions".into())
            .spawn(move || {
                let rows = look(&root, &mut memory, whole);
                let _ = tell.send((rows, memory));
            });
        if started.is_ok() {
            self.work = Some(work);
        }
    }
}

/// Look through every account that Togle knows. A look at the `whole` asks
/// about each file again.
fn look(root: &Path, memory: &mut Memory, whole: bool) -> Vec<Row> {
    let Memory { heads, files } = memory;
    files.begin(whole);
    let mut rows: Vec<Row> = Vec::new();
    let mut kept = Heads::new();
    for provider in Provider::ALL {
        for profile in local::profiles_in(root, provider).unwrap_or_default() {
            let Ok(account) = local::account_in(root, provider, &profile.id) else {
                continue;
            };
            rows.extend(match provider {
                Provider::Claude => claude::rows(&account.home, &profile, heads, &mut kept, files),
                Provider::Codex => codex::rows(
                    &account.home,
                    &profile,
                    account.found(),
                    heads,
                    &mut kept,
                    files,
                ),
                Provider::Hermes => hermes::rows(&account.home, &profile),
                Provider::Grok => grok::rows(&account.home, &profile, heads, &mut kept, files),
                Provider::Antigravity => agy::rows(&account.home, &profile),
            });
        }
    }
    *heads = kept;
    files.end();
    // Togle's checks and account agents work there. Their conversations can
    // hold mail, so nothing lists them or offers to go on with them.
    if let Ok(home) = crate::codex::dev_home() {
        let reading = home.join("reading");
        rows.retain(|row| {
            let folder = row.folder.to_string_lossy();
            !matches!(row.profile.provider, Provider::Codex | Provider::Grok)
                || !super::reading::same_folder(&folder, &reading)
        });
    }
    // Two accounts can share a folder of conversations. The newest copy wins.
    rows.sort_by_key(|row| std::cmp::Reverse(row.updated));
    let mut seen = BTreeSet::new();
    rows.retain(|row| seen.insert((row.profile.provider, row.thread.clone())));
    rows
}

/// The records of one account whose first and last lines have to be read.
fn heads(
    mut records: Vec<Record>,
    before: &Heads,
    kept: &mut Heads,
    read: impl Fn(&Record) -> Option<Head>,
) -> Vec<(Record, Head)> {
    records.sort_by_key(|record| std::cmp::Reverse(record.stamp.changed));
    records.truncate(MOST);
    records
        .into_iter()
        .filter_map(|record| {
            let known = before
                .get(&record.path)
                .filter(|(stamp, _)| *stamp == record.stamp);
            let head = known.map_or_else(|| read(&record), |(_, head)| head.clone());
            kept.insert(record.path.clone(), (record.stamp, head.clone()));
            Some((record, head?))
        })
        .collect()
}

#[cfg(all(test, windows))]
thread_local! {
    /// How many files this thread opened only to ask for their size.
    static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn stamp(path: &Path) -> Option<Stamp> {
    #[cfg(all(test, windows))]
    ASKED.set(ASKED.get() + 1);
    Stamp::of(&path.metadata().ok()?)
}

impl Row {
    fn thread(&self) -> Thread {
        Thread {
            provider: self.profile.provider,
            profile: self.profile.id.clone(),
            thread: self.thread.clone(),
        }
    }

    fn session(&self) -> Session {
        let mut session = Session {
            id: self.id,
            pid: 0,
            folder: self.folder.clone(),
            parent: None,
            ended: true,
            codex_profile: None,
            cli: Some(self.profile.clone()),
            updated_at: self.updated,
            label: Some(self.title.clone()),
            sign_in: false,
            waiting: 0,
            working: false,
            commands_running: false,
            new_turn: None,
            agent_status: None,
            background_job: None,
            account_agent: false,
            queued_start: false,
            can_resume: self.continues,
            legacy_chat: false,
            imported: None,
            outside: Some(Outside::Saved),
            program: None,
        };
        self.opened(&mut session);
        session
    }

    /// What the program does that has it open outside Togle. The look can be
    /// a few seconds old, and the program can have ended since.
    fn now(&self) -> (Option<open::Open>, u64) {
        let Some(open) = &self.open else {
            return (None, self.updated);
        };
        match self.profile.provider {
            Provider::Claude => (
                open.again(&self.home, &self.thread, self.result),
                self.updated,
            ),
            Provider::Codex => codex::again(self, open),
            Provider::Hermes | Provider::Antigravity => (Some(open.clone()), self.updated),
            Provider::Grok => (open.grok_again(&self.home, &self.thread), self.updated),
        }
    }

    /// Somebody has the conversation open outside Togle.
    fn opened(&self, session: &mut Session) {
        let (open, updated) = self.now();
        // The final answer may have closed the outside program already.
        session.updated_at = session.updated_at.max(updated);
        if let Some(open) = open {
            session.outside = Some(open.how);
            let status = open.status();
            session.commands_running = status == togle_session::AgentStatus::Watching;
            session.set_agent_status(status);
            // Only work in the background has a screen that anyone can open.
            session.can_resume = open.job.is_some() && self.continues;
        }
    }

    fn source(&self, root: &Path) -> Result<ResumeRecord> {
        let account = local::account_in(root, self.profile.provider, &self.profile.id)?;
        let folder = self.folder.canonicalize();
        let folder = folder.unwrap_or_else(|_| self.folder.clone());
        let binding = profile::Binding::record(&account)?;
        Ok(ResumeRecord {
            rollout: self.file.clone(),
            found: true,
            ..ResumeRecord::new(self.thread.clone(), folder, binding)
        })
    }

    /// How much its agent has written until now.
    fn state(&self) -> Stamp {
        let file = self.file.as_ref();
        file.and_then(|file| stamp(&self.home.join(file)))
            .unwrap_or(Stamp {
                size: 0,
                changed: SystemTime::UNIX_EPOCH + Duration::from_millis(self.updated),
            })
    }

    fn archive(&self, root: &Path) -> Result<Archive> {
        let mut archive = Archive::blank(&self.source(root)?);
        archive.session = self.session();
        Ok(archive)
    }
}

/// What the last look found. The next look runs on its own.
fn rows(root: &Path) -> Arc<Vec<Row>> {
    let mut finders = FINDERS.lock().unwrap();
    let finder = finders.entry(root.to_owned()).or_default();
    finder.poll(root, Instant::now(), |root, memory, whole| {
        if whole && std::env::var_os("TOGLE_NATIVE_PENDING_DESKTOP").is_none() {
            let _ = accounts::refresh(root);
        }
        look(root, memory, whole)
    });
    Arc::clone(&finder.rows)
}

fn row(root: &Path, id: u64) -> Option<Row> {
    rows(root).iter().find(|row| row.id == id).cloned()
}

/// The account of a conversation from outside Togle.
pub(crate) fn account(root: &Path, id: u64) -> Option<AgentProfile> {
    row(root, id).map(|row| row.profile)
}

/// The same identities as the Sessions list, without reading any transcript.
pub(crate) fn known_threads(root: &Path) -> BTreeMap<u64, Thread> {
    if !accounts::enabled() {
        return BTreeMap::new();
    }
    rows(root)
        .iter()
        .map(|row| (row.id, row.thread()))
        .collect()
}

/// Wait for the first look after a start, so a list does not begin without
/// the conversations that its tabs show. Call this without the host's lock.
pub(crate) fn first_look(root: &Path, patience: Duration) {
    if !accounts::enabled() {
        return;
    }
    let limit = Instant::now() + patience;
    loop {
        rows(root);
        let looked = |finder: &Finder| finder.looked.is_some();
        if FINDERS.lock().unwrap().get(root).is_some_and(looked) || Instant::now() >= limit {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Togle's own sessions with the names their agents gave them, then every
/// conversation that none of them holds, newest first.
pub(crate) fn complete(
    root: &Path,
    own: Vec<(Session, Option<Thread>)>,
    starting: &[Starting],
    hidden: &[Thread],
) -> Vec<Session> {
    if !accounts::enabled() {
        return own.into_iter().map(|(session, _)| session).collect();
    }
    let rows = rows(root);
    let rows = rows.iter().filter(|row| !hidden.contains(&row.thread()));
    joined(&rows.cloned().collect::<Vec<_>>(), own, starting)
}

fn joined(
    rows: &[Row],
    own: Vec<(Session, Option<Thread>)>,
    starting: &[Starting],
) -> Vec<Session> {
    let mut found: BTreeMap<_, _> = rows.iter().map(|row| (row.thread(), row)).collect();
    let mut sessions = Vec::with_capacity(own.len() + rows.len());
    for (mut session, thread) in own {
        if let Some(row) = thread.and_then(|thread| found.remove(&thread))
            && !session.queued_start
        {
            session.label = Some(row.title.clone());
            if session.ended {
                row.opened(&mut session);
            }
        }
        sessions.push(session);
    }
    // An agent names its conversation a little after its start.
    let begins = |row: &Row| {
        starting.iter().any(|session| {
            session.provider == row.profile.provider
                && session.profile == row.profile.id
                && row.created.saturating_add(2_000) >= session.since
                && local::same_folder(&session.folder, &row.folder)
        })
    };
    let mut listed: BTreeSet<_> = sessions.iter().map(|session| session.id).collect();
    let others = rows.iter().filter(|row| {
        found.contains_key(&row.thread())
            && (row.codex_fork || !begins(row))
            && listed.insert(row.id)
    });
    sessions.extend(others.map(Row::session));
    sessions
}

/// Whether this number stands for a conversation that Togle has not continued.
pub(crate) fn outside(root: &Path, id: u64) -> bool {
    is(id) && !crate::save::exists(&history::path(root, id)).unwrap_or(false)
}

/// Refresh only rows that the previous host has already listed. Never
/// replace a terminal, even when its original conversation is still on disk.
#[cfg(windows)]
pub(crate) fn refresh_external(root: &Path, sessions: &mut [Session]) {
    let latest = rows(root);
    let by_id: BTreeMap<_, _> = latest.iter().map(|row| (row.id, row)).collect();
    for session in sessions {
        if session.ended
            && session.pid == 0
            && session.outside.is_some()
            && let Some(row) = by_id.get(&session.id)
            && session
                .cli
                .as_ref()
                .is_some_and(|cli| cli.provider == row.profile.provider && cli.id == row.profile.id)
            && session.folder == row.folder
            && outside(root, session.id)
        {
            let fresh = row.session();
            if row.codex_fork {
                session.label = fresh.label;
            }
            session.outside = fresh.outside;
            session.working = fresh.working;
            session.waiting = fresh.waiting;
            session.commands_running = fresh.commands_running;
            session.agent_status = fresh.agent_status;
            session.updated_at = fresh.updated_at;
            session.cli = fresh.cli;
        }
    }
}

/// An earlier desktop can still own this CLI. Only the exact conversation
/// from the local finder may be followed. A saved label is not an identity.
/// Whoever gets this answer may type there, so it is proven at each call.
#[cfg(windows)]
pub(crate) fn console_for_input(root: &Path, id: u64, on_host: bool) -> Option<(u32, u64)> {
    if !accounts::enabled() || !outside(root, id) {
        return None;
    }
    let row = row(root, id)?;
    if row.profile.provider != Provider::Codex || row.open?.how != Outside::Terminal {
        return None;
    }
    codex::console_for_input(&row.home, row.file.as_deref()?, &row.thread, on_host)
}

/// The conversation as Chat shows it, or `None` when Togle has its own record.
pub(super) fn chat(root: &Path, id: u64) -> Option<Result<Chat>> {
    outside(root, id).then(|| reader::chat(root, id))
}

/// The conversation of a number that Togle has not continued yet.
pub(super) fn archive(root: &Path, id: u64) -> Result<Option<Archive>> {
    outside(root, id)
        .then(|| reader::archive(root, id))
        .transpose()
}

/// The same without its messages.
#[cfg(feature = "reach-setup")]
pub(super) fn identity(root: &Path, id: u64) -> Result<Option<Archive>> {
    if !outside(root, id) {
        return Ok(None);
    }
    let row = row(root, id).context("This conversation is no longer on this computer.")?;
    row.archive(root).map(Some)
}

const ELSEWHERE: &str = "This conversation is open in another window. Close it there first.";

/// Right before Togle starts the agent: nobody else may have it open. What
/// Claude Code runs in the background has no window, so its name comes back:
/// Togle opens the screen of that one.
pub(super) fn free(home: &Path, provider: Provider, thread: &str) -> Result<Option<String>> {
    match open::now(home, provider, thread) {
        None => Ok(None),
        Some(open) => open.job.context(ELSEWHERE).map(Some),
    }
}
