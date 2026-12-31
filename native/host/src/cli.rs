//! Agent sessions run in the same host PTY as a project terminal.
//! This module keeps task links and drafts, never a second transport.
use crate::process::{AgentPort, Process};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};
use togle_session::{
    AgentProfile, AgentStatus, Chat, ChatMessage, ContextUsage, DeliveredReply, Delivery, Draft,
    PairedReply, Provider, QueuedMessage, Session, Usage,
};

mod account;
pub(crate) use account::{AccountThread, account_folder, view};
mod batch;
pub(crate) use batch::Batch;
#[cfg(feature = "reach-setup")]
mod continuation;
mod empty;
mod evidence;
#[cfg(feature = "reach-setup")]
pub(crate) use continuation::ReviewedCli;
pub(crate) mod found;
#[cfg(feature = "geni-api")]
pub(crate) mod goals;
mod hermes;
mod history;
mod images;
mod import;
mod legacy_claude;
mod legacy_codex;
pub(crate) use legacy_codex::{
    CONTINUED_DIRECTORY, SavedCodex, continued_codex, has_continued_codex,
};
pub(crate) use profile::Binding as ProfileBinding;
mod messages;
#[cfg(windows)]
pub(crate) mod pending_questions;
#[cfg(feature = "reach-setup")]
pub(crate) use messages::Typed;
#[cfg(feature = "reach-setup")]
pub(crate) use requests::{Lease as YoloLease, Sees as YoloSees};
#[cfg(feature = "geni-api")]
mod claude_mail;
#[cfg(feature = "geni-api")]
pub(crate) mod partner;
mod profile;
pub(crate) mod prompt;
mod queue;
pub(crate) mod reading;
pub(crate) mod recovery;
mod requests;
mod resume;
#[cfg(test)]
pub(crate) mod scripted;
#[cfg(feature = "geni-api")]
pub(crate) mod sealed;
mod status;
#[cfg(feature = "geni-api")]
pub(crate) mod team;
pub(crate) mod tools;
mod transcript;
mod turns;
pub(crate) use transcript::agy_step_usage;
#[cfg(feature = "geni-api")]
pub(crate) use transcript::review::Turn as CheckedTurn;

pub(crate) use history::{
    CopiedCodex, can_resume, copied_codex, copied_messages, copied_sessions, earlier_saved_chat,
    older_saved, records, saved, saved_chat,
};
use history::{archive, base_archive, persist};
#[cfg(feature = "reach-setup")]
pub(crate) use history::{last_change, paired_conversation_material};
pub(crate) use import::IMPORTED_SESSION as IMPORTED_SESSION_BASE;
pub(crate) use import::{import_conversation, save_copied_image};
pub(crate) use legacy_claude::stage as stage_legacy_claude;
pub(crate) use profile::replace_generation;
#[cfg(feature = "geni-api")]
pub(crate) use profile::{assistant_generation, worker_binding};
#[cfg(feature = "reach-setup")]
pub(crate) use queue::{Refused, Senders};
pub(crate) use requests::Seen;
pub(crate) use transcript::Older;

const DIRECTORY: &str = "terminal-sessions";
const LEGACY_DIRECTORY: &str = "acp-conversations";
/// Claude Code asks Togle for a permission a moment after it says that it waits.
/// A chat goes on until then, or it would point to the terminal and take that
/// back.
const CARD: std::time::Duration = std::time::Duration::from_millis(700);
/// How long a chat waits before it sends a person to the terminal, because it
/// can't tell what the agent does.
const UNCLEAR: std::time::Duration = std::time::Duration::from_secs(1);
/// How long the last screen of an agent counts while it draws and nobody can
/// read the new one.
const UNREAD: std::time::Duration = std::time::Duration::from_secs(2);
const HERMES_ARCHIVE_NOTICE: &str = "Hermes Chat archive. Continuing the original thread requires a verified account. Start a new Hermes task in this project and review any unsent messages here.";

/// Loading older archives still requires their original project and profile.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ResumeRecord {
    thread: String,
    folder: PathBuf,
    binding: profile::Binding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rollout: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original_header: Option<String>,
    /// A private server created and owned by this terminal held the writer lock.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    private_server: bool,
    /// Someone started this conversation outside Togle. Its thread alone
    /// identifies it, since its agent can change folders on the way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    found: bool,
    /// A check of an account started this conversation with `codex exec`. Only
    /// the account agent of that check opens it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    account: bool,
    /// How the person had started it in a terminal, such as its model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    flags: Vec<String>,
}

impl ResumeRecord {
    fn new(thread: String, folder: PathBuf, binding: profile::Binding) -> Self {
        Self {
            thread,
            folder,
            binding,
            rollout: None,
            original_header: None,
            private_server: false,
            found: false,
            account: false,
            flags: Vec::new(),
        }
    }

    fn check(&self, session: &Session) -> Result<()> {
        ensure!(
            (session.agent_item() || session.account_agent)
                && session
                    .cli
                    .as_ref()
                    .is_none_or(|profile| profile.provider == self.binding.provider
                        && profile.id == self.binding.id),
            "This saved session belongs to a different agent"
        );
        if let Some(source) = &session.imported {
            ensure!(
                source.provider == self.binding.provider
                    && source.profile == self.binding.id
                    && source.thread == self.thread
                    && (source.provider != Provider::Codex || self.original_header.is_some()),
                "This terminal does not match the original imported conversation"
            );
        }
        if let Some(profile) = &session.codex_profile {
            ensure!(
                self.binding.provider == Provider::Codex && profile == &self.binding.id,
                "The original Codex profile changed"
            );
        }
        let folder = session
            .folder
            .canonicalize()
            .context("The folder of this conversation is gone, so it can’t continue here.")?;
        ensure!(
            folder == self.folder,
            "The original project directory changed"
        );
        ensure!(
            !self.thread.is_empty()
                && self.thread.len() <= 200
                && !self.thread.starts_with('-')
                && self
                    .thread
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c)),
            "The saved CLI session ID is invalid"
        );
        if self.binding.provider == Provider::Hermes {
            ensure!(
                hermes::valid_thread(&self.thread),
                "Invalid Hermes conversation ID"
            );
        }
        self.binding.check()
    }
}

/// A fresh launch at the welcome screen, before a provider conversation exists.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct EmptyStart {
    folder: PathBuf,
    binding: profile::Binding,
    asks: bool,
    /// A new Codex journal must never fall through to legacy recovery.
    /// Only an exit without a submission clears this provisional state.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pending: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Archive {
    session: Session,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binding: Option<String>,
    draft: Draft,
    messages: Vec<ChatMessage>,
    #[serde(default, skip_serializing_if = "transcript::Progress::empty")]
    progress: transcript::Progress,
    queue: Vec<QueuedMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    delivered_replies: Vec<DeliveredReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context_usage: Option<ContextUsage>,
    next: u64,
    #[serde(default)]
    next_review: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resume: Option<ResumeRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    empty_start: Option<EmptyStart>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    imported_images: BTreeMap<u64, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    native_images: BTreeMap<u64, String>,
    #[serde(default)]
    legacy_loaded: bool,
    #[serde(skip)]
    copied_messages: usize,
}

impl Archive {
    /// A record without messages, for reading a conversation of this source.
    /// The record of a session that just started.
    fn fresh(session: Session, resume: Option<ResumeRecord>) -> Result<Self> {
        Ok(Self {
            session,
            draft: Draft::default(),
            messages: Vec::new(),
            progress: Default::default(),
            queue: Vec::new(),
            delivered_replies: Vec::new(),
            context_usage: None,
            next: 0,
            next_review: 0,
            resume,
            empty_start: None,
            imported_images: BTreeMap::new(),
            native_images: BTreeMap::new(),
            legacy_loaded: false,
            copied_messages: 0,
            binding: Some(thread_id()?),
        })
    }

    fn blank(source: &ResumeRecord) -> Self {
        Self {
            session: Session {
                id: 0,
                pid: 0,
                folder: source.folder.clone(),
                parent: None,
                ended: true,
                codex_profile: None,
                cli: None,
                updated_at: 0,
                label: None,
                sign_in: false,
                waiting: 0,
                working: false,
                commands_running: false,
                new_turn: None,
                agent_status: None,
                background_job: None,
                can_resume: false,
                legacy_chat: false,
                imported: None,
                outside: None,
                program: None,
                account_agent: false,
                queued_start: false,
            },
            binding: None,
            draft: Draft::default(),
            messages: Vec::new(),
            progress: Default::default(),
            queue: Vec::new(),
            delivered_replies: Vec::new(),
            context_usage: None,
            next: 0,
            next_review: 0,
            resume: Some(source.clone()),
            empty_start: None,
            imported_images: BTreeMap::new(),
            native_images: BTreeMap::new(),
            legacy_loaded: false,
            copied_messages: 0,
        }
    }

    /// The conversation in the hands of the agent.
    fn thread(&self) -> Option<found::Thread> {
        if let Some(source) = &self.session.imported {
            return Some(found::Thread::imported(source));
        }
        let record = self.resume.as_ref()?;
        Some(found::Thread {
            provider: record.binding.provider,
            profile: record.binding.id.clone(),
            thread: record.thread.clone(),
        })
    }

    fn copied_claude(&self) -> bool {
        self.session
            .imported
            .as_ref()
            .is_some_and(|source| source.provider == Provider::Claude)
    }

    fn check_empty(&self, start: &EmptyStart) -> Result<()> {
        let session = &self.session;
        ensure!(
            self.resume.is_none()
                && !start.pending
                && self.binding.is_some()
                && self.messages.is_empty()
                && self.empty_input(start.binding.provider)
                && (start.binding.provider != Provider::Codex || start.binding.home().is_dir())
                && session.agent_item()
                && session.imported.is_none()
                && session.background_job.is_none()
                && session.cli.as_ref().is_some_and(
                    |p| p.provider == start.binding.provider && p.id == start.binding.id
                )
                && session.folder.is_dir()
                && session.folder.canonicalize()? == start.folder,
            "The original agent session changed"
        );
        start.binding.check()
    }

    fn can_resume(&self, root: Option<&Path>) -> bool {
        if let Some(start) = &self.empty_start {
            return self.check_empty(start).is_ok();
        }
        // Only a staged Claude copy rechecks its owner at every launch.
        // A promoted Codex conversation always needs its original binding.
        if self.copied_claude() {
            return root.is_some_and(|root| {
                legacy_claude::Prepared::read(root, &self.session).is_ok_and(|copy| copy.is_some())
            });
        }
        !is_hermes_archive(&self.session)
            && self.resume.as_ref().is_some_and(|resume| {
                resume.check(&self.session).is_ok()
                    && if resume.binding.provider == Provider::Hermes {
                        self.original_hermes_thread(resume).is_ok()
                    } else {
                        resume
                            .file()
                            .is_ok_and(|path| path.metadata().is_ok_and(|meta| meta.len() > 0))
                    }
            })
    }
}

pub(crate) struct Journal {
    pub session: Session,
    since: u64,
    bound: Arc<BoundJournal>,
}

/// The PTY, journal, and permission listener always have the same lifetime.
/// A local Chat send can hold them while the host serves other clients.
pub(crate) struct BoundJournal {
    port: AgentPort,
    state: Mutex<State>,
    requests: Arc<requests::Requests>,
    /// Where Claude Code asks for permission.
    address: Option<requests::Address>,
    sending: Mutex<Option<Sending>>,
    /// How its agent works with other sessions.
    tools: OnceLock<tools::Tools>,
    /// Whether the paired devices that wrote to it still may.
    senders: OnceLock<queue::Senders>,
    /// Messages of other sessions whose right ended. They never go in, also
    /// when the same right is there again.
    #[cfg_attr(not(feature = "geni-api"), allow(dead_code))]
    kept_back: Mutex<Vec<PairedReply>>,
    /// A test says that the agent takes something in.
    #[cfg(test)]
    pub(crate) busy: std::sync::atomic::AtomicBool,
}

impl std::ops::Deref for Journal {
    type Target = BoundJournal;

    fn deref(&self) -> &Self::Target {
        &self.bound
    }
}

/// Read-only polls should not indirectly wait on an editor through the
/// host's session table. Nothing here authorizes an action or an answer.
struct Sending {
    pending: PendingSend,
    thread: Option<found::Thread>,
    chat: Chat,
    status: AgentStatus,
    notice: Option<(u64, bool)>,
}

/// A waiter must neither retain an exited editor nor follow its session ID
/// to a replacement. The receipt is signalled even if sending fails.
#[derive(Clone)]
pub(crate) struct PendingSend {
    bound: Weak<BoundJournal>,
    done: Arc<OnceLock<()>>,
}

impl PendingSend {
    pub(crate) fn wait(&self) {
        self.done.wait();
    }

    pub(crate) fn current(&self, journal: &Journal) -> bool {
        self.bound.as_ptr() == Arc::as_ptr(&journal.bound)
    }
}

pub(crate) struct Outgoing {
    journal: Journal,
    write: Option<crate::process::ChatWrite>,
    /// The head of the queue when this send became due. The recipient
    /// might collect it through check_messages before this worker runs.
    queued: Option<u64>,
}

impl Outgoing {
    pub(crate) fn send(
        self,
        text: String,
        version: Option<u64>,
        quote: Option<togle_session::Quote>,
        interrupt: bool,
    ) -> Result<()> {
        self.journal.send_or_wait(text, version, quote, interrupt)
    }

    /// Sends now, or fails without typing anything.
    pub(crate) fn send_now(self, text: String) -> Result<()> {
        self.journal.send(text, None, None)
    }

    #[cfg(feature = "reach-setup")]
    pub(crate) fn send_image(self, text: String, name: &str, bytes: &[u8]) -> Result<()> {
        self.journal.send_image(text, name.to_owned(), bytes)
    }

    pub(crate) fn answer(self, request: u64, answers: &[(String, String)]) -> Result<()> {
        self.journal.answer(request, answers)
    }

    /// Ends the program. Its session cannot start again before this is over.
    pub(crate) fn finish(self) -> Result<()> {
        self.journal.finish_terminal()
    }

    /// Sends what waited for the agent, unless it does something else by now.
    pub(crate) fn release(self) {
        let mut state = self.journal.state.lock().unwrap();
        self.journal.release_due(&mut state, self.queued);
    }

    pub(crate) fn control(self, control: togle_session::TurnControl) -> Result<Option<Draft>> {
        self.journal.control(control)
    }
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        let mut sending = self.journal.sending.lock().unwrap();
        // Whoever waited for this one can begin at once.
        self.write = None;
        let send = sending.take();
        drop(sending);
        if let Some(send) = send {
            let _ = send.pending.done.set(());
        }
    }
}

#[derive(Clone)]
enum Launch {
    Codex(resume::Launch),
    Antigravity(resume::Launch),
    Hermes(hermes::Launch),
}

struct State {
    archive: Archive,
    path: PathBuf,
    observed: Option<u64>,
    /// What the agent does now.
    status: prompt::Prompt,
    evidence: evidence::Evidence,
    /// What its screen shows, whether that counts or not.
    screen: prompt::Prompt,
    /// Since when it shows something else that nobody has read.
    unread: Option<std::time::Instant>,
    shown: Option<requests::Shown>,
    /// Its input box is empty, so it also takes words while it works.
    open: bool,
    /// An exact, current Claude suggestion can allow a notification after
    /// an answer. It never authorizes keyboard input or closing a terminal.
    claude_hint: Option<u64>,
    /// The CLI shows only its own empty marker, without a box.
    plain: bool,
    /// What the CLI asks for while it waits, and since when.
    need: togle_session::TerminalNeed,
    asked: Option<std::time::Instant>,
    /// Since when nothing tells what it does.
    unclear: Option<std::time::Instant>,
    turns: turns::Turns,
    activity: status::Activity,
    /// Cached by the host job monitor and normal reads. Terminal frames
    /// must never wait for an in-progress paste or touch a provider's files.
    reported: Option<AgentStatus>,
    /// Since when it waits at its prompt.
    idle: Option<std::time::Instant>,
    last_sent: Option<u64>,
    hold: queue::Hold,
    // A keyboard queue can be resumed manually. That cannot authorize a
    // restored mailbox reminder whose letter may already be answered.
    #[cfg(feature = "geni-api")]
    unverified_reminder: Option<u64>,
    stopped: crate::commands::Stopped,
    empty_start: Option<EmptyStart>,
    exit_sent: bool,
    launch: Option<Launch>,
    follow: transcript::Follower,
    requests: Arc<requests::Requests>,
}

impl State {
    fn new(path: PathBuf, mut archive: Archive, requests: Arc<requests::Requests>) -> Self {
        let after = archive.progress.begin_run();
        Self {
            requests,
            hold: queue::Hold::kept(&archive),
            #[cfg(feature = "geni-api")]
            unverified_reminder: archive.queued_start().then(|| archive.queue[0].id),
            archive,
            path,
            observed: None,
            last_sent: None,
            stopped: Default::default(),
            empty_start: None,
            exit_sent: false,
            launch: None,
            follow: Default::default(),
            status: prompt::Prompt::Unknown,
            evidence: evidence::Evidence::starting(after),
            screen: prompt::Prompt::Unknown,
            unread: None,
            shown: None,
            open: false,
            claude_hint: None,
            plain: false,
            need: Default::default(),
            asked: None,
            unclear: None,
            turns: turns::Turns::default(),
            activity: status::Activity::default(),
            reported: None,
            idle: None,
        }
    }

    /// Codex and Claude leave some commands running. Hermes ends them.
    fn commands_left(&mut self, port: &AgentPort, agent: u32) -> bool {
        let provider = self.archive.session.cli.as_ref().map(|cli| cli.provider);
        if !matches!(provider, Some(Provider::Claude | Provider::Codex)) {
            return false;
        }
        let asked = self.archive.messages.iter().rev().find(|row| row.user);
        let asked = asked.and_then(|row| row.meta.at);
        let asked = asked.map(|at| std::time::UNIX_EPOCH + std::time::Duration::from_millis(at));
        let presses = port.interrupts().wrapping_add(self.hold.stops);
        let working = self.status == prompt::Prompt::Working;
        self.stopped.watch(working, presses, asked);
        if self.evidence.commands_since().is_some() {
            // The program says it itself. A screen that Togle can't read for
            // a moment doesn't change that.
            return !matches!(
                self.status,
                prompt::Prompt::Waiting | prompt::Prompt::Working
            );
        }
        self.status.rests() && self.stopped.left(agent)
    }

    /// A stop in this run prevents another agent from starting a turn.
    fn was_stopped(&self, port: &AgentPort) -> bool {
        self.hold.stopped_here(port) || self.evidence.stopped(self.archive.progress.report())
    }

    fn can_resume(&self) -> bool {
        self.archive
            .can_resume(self.path.parent().and_then(Path::parent))
    }

    fn replace(&mut self, next: Archive) -> Result<()> {
        persist(&self.path, &next)?;
        self.archive = next;
        Ok(())
    }

    /// What the agent does now, and which screen Togle looked at.
    fn status(&mut self, port: &AgentPort) -> (u64, prompt::Prompt) {
        self.terminal_message(port);
        let (revision, _) = port.activity();
        self.follow(port, revision);
        if self.last_sent == Some(revision) {
            self.reported = Some(AgentStatus::Working);
            return (revision, prompt::Prompt::Working);
        }
        let provider = self.archive.session.cli.as_ref().map(|cli| cli.provider);
        let new = self.observed != Some(revision);
        let read = !new || self.read_screen(port, revision, provider);
        let (mut earlier, mut kept) = (false, false);
        if read {
            self.unread = None;
        } else if !crate::process::ahead::waits() {
            let shows = !self.evidence.began();
            earlier = shows && self.read_earlier(port, provider);
            let now = std::time::Instant::now();
            let since = self.unread.get_or_insert(now);
            if earlier {
                *since = now;
            }
            // Without a look at it, the last screen counts for a moment. So no
            // state goes back only because the terminal drew something just now.
            kept = shows && !earlier && since.elapsed() < UNREAD;
        }
        let fresh = new && !kept;
        // A busy renderer can recover without another byte of output.
        let screen = if read || earlier || kept {
            self.screen
        } else {
            prompt::Prompt::Unknown
        };
        self.evidence.look(&self.archive, port.osc_status());
        if provider == Some(Provider::Codex) {
            self.archive.next_review = self.requests.codex(self.evidence.questions());
        }
        let now = std::time::Instant::now();
        let sees = self.shown.is_some();
        let status = self.evidence.settle(provider, screen, sees, now);
        // A request keeps its number while its screen is drawn again.
        let redraws =
            status == prompt::Prompt::Waiting && self.status == status && self.screen != status;
        if (fresh && !redraws) || status != self.status {
            self.status = status;
            let shown = self.shown.clone();
            self.archive.next_review = self.requests.look(status, shown);
        }
        let since = |state, before: Option<_>| (status == state).then(|| before.unwrap_or(now));
        self.asked = since(prompt::Prompt::Waiting, self.asked);
        self.unclear = since(prompt::Prompt::Unknown, self.unclear);
        self.turns.observe(status, self.evidence.rests());
        self.answer_for_person(port, revision);
        if self.status.rests() {
            self.follow.line = None;
            self.hold.turn_ended();
            if self.idle.is_none() {
                self.idle = Some(now);
                self.follow.now();
            }
        } else {
            self.idle = None;
        }
        let status = self.requests.status(self.status);
        let report = self.evidence.report(self.archive.progress.report());
        let breaks = port.interrupts().wrapping_add(self.hold.stops);
        let confirmed = self.evidence.works() || self.screen == prompt::Prompt::Working;
        self.activity
            .observe(status, confirmed, self.evidence.rests(), report, breaks);
        let commands = self.evidence.commands_since().is_some()
            || self.reported == Some(AgentStatus::Watching) && status.rests();
        self.reported = Some(self.activity.status(status, commands));
        (revision, status)
    }

    /// Sampled once a second by the job monitor even when there is no local
    /// window open. A stopped turn can have a background command left over.
    fn sample(&mut self, port: &AgentPort, pid: u32) -> (AgentStatus, bool) {
        if !self.display_ready() {
            let status = self.reported.unwrap_or(AgentStatus::Working);
            return (status, status == AgentStatus::Watching);
        }
        self.sample_now(port, pid)
    }

    fn display_ready(&mut self) -> bool {
        self.evidence.display_ready(&self.archive)
    }

    fn sample_now(&mut self, port: &AgentPort, pid: u32) -> (AgentStatus, bool) {
        let prompt = self.status(port).1;
        let commands = self.commands_left(port, pid);
        let status = self.activity.status(prompt, commands);
        self.reported = Some(status);
        (status, commands)
    }

    /// Returns false when that screen is not drawn yet.
    fn read_screen(&mut self, port: &AgentPort, revision: u64, provider: Option<Provider>) -> bool {
        let Some((frame, editing)) = port.frame(revision) else {
            return false;
        };
        self.see(&frame, editing, provider);
        // Claude suggests arbitrary next steps after an answer. Only the
        // current frame can confirm that suggestion; a recalled line, Home
        // or another key invalidates this extra evidence of an empty box.
        let suggestion = provider == Some(Provider::Claude)
            && self.screen == prompt::Prompt::Unknown
            && self.open
            && prompt::claude_suggestion(&frame);
        self.claude_hint = (suggestion && prompt::claude_footer(&frame)).then_some(revision);
        if suggestion && self.last_sent.is_some() && port.last_input_was_host_enter() {
            self.screen = prompt::Prompt::Ready;
        }
        self.observed = Some(revision);
        true
    }

    /// The same with a screen that is not the last one. It never counts as
    /// observed, so nothing is typed by it.
    fn read_earlier(&mut self, port: &AgentPort, provider: Option<Provider>) -> bool {
        let Some((frame, editing)) = port.earlier_frame() else {
            return false;
        };
        self.see(&frame, editing, provider);
        true
    }

    fn see(&mut self, frame: &togle_session::Frame, editing: bool, provider: Option<Provider>) {
        self.shown = provider.and_then(|provider| requests::shown(frame, provider));
        self.screen = match provider {
            _ if self.shown.is_some() => prompt::Prompt::Waiting,
            Some(provider) => prompt::inspect(frame, provider, editing),
            None => prompt::Prompt::Unknown,
        };
        self.open = !editing && provider.is_some_and(|provider| prompt::open(frame, provider));
        self.plain = !editing
            && !self.open
            && self.screen == prompt::Prompt::Ready
            && provider.is_some_and(|provider| prompt::plain(frame, provider));
        self.need = if self.shown.is_some() {
            togle_session::TerminalNeed::Approval
        } else {
            prompt::need(frame)
        };
    }
}

/// What tells an agent to ask before commands and edits. Hermes has no way.
fn asking(provider: Provider) -> &'static [&'static str] {
    match provider {
        Provider::Claude => &["--permission-mode", "default"],
        Provider::Codex => &["--sandbox", "read-only", "--ask-for-approval", "on-request"],
        Provider::Grok => &["--permission-mode", "default"],
        Provider::Antigravity => &["--mode", "plan"],
        Provider::Hermes => &[],
    }
}

/// Where the record of a new session goes.
fn new_archive(root: &Path, id: u64) -> Result<PathBuf> {
    let path = root.join(DIRECTORY).join(format!("{id}.json"));
    ensure!(
        !crate::save::exists(&path)?,
        "The session ID already exists"
    );
    Ok(path)
}

fn thread_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Could not create a session ID"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = format!("{:032x}", u128::from_be_bytes(bytes));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

impl Journal {
    fn keep_tools(&self, tools: Option<tools::Tools>) {
        if let Some(tools) = tools {
            let _ = self.tools.set(tools);
        }
    }

    pub fn launch(
        root: &Path,
        id: u64,
        profile: AgentProfile,
        program: PathBuf,
        folder: PathBuf,
        asks: bool,
    ) -> Result<(Process, Self)> {
        Self::start_new(root, id, profile, program, folder, asks, None)
    }

    fn start_new(
        root: &Path,
        id: u64,
        profile: AgentProfile,
        program: PathBuf,
        folder: PathBuf,
        asks: bool,
        previous: Option<Archive>,
    ) -> Result<(Process, Self)> {
        let provider = profile.provider;
        let account = crate::local::account(provider, &profile.id)?;
        if previous.is_none() {
            account.prepare()?;
        }
        let path = if previous.is_some() {
            history::path(root, id)
        } else {
            new_archive(root, id)?
        };
        let review = previous.as_ref().map_or(0, |record| record.next_review);
        let hearing = requests::Hearing::open(root, provider, &folder, review);
        let (mut args, launch, thread) = match provider {
            Provider::Codex => {
                let launch = resume::Launch::record(&account, &folder);
                let launch = if let Some(record) = &previous {
                    let launch = launch?;
                    let start = record
                        .empty_start
                        .as_ref()
                        .context("Missing launch identity")?;
                    ensure!(launch.matches(start), "The original Codex session changed");
                    Some(launch)
                } else {
                    launch.ok()
                };
                (vec!["--no-daemon".into()], launch.map(Launch::Codex), None)
            }
            Provider::Antigravity => {
                let launch = resume::Launch::record(&account, &folder)?;
                (Vec::new(), Some(Launch::Antigravity(launch)), None)
            }
            Provider::Claude | Provider::Grok => {
                let thread = thread_id()?;
                let mut args = vec!["--session-id".into(), thread.clone()];
                // The Chat adapter needs Grok's framed editor, even if the
                // user's standalone terminal defaults to minimal mode.
                if provider == Provider::Grok {
                    args.push("--fullscreen".into());
                }
                (args, None, Some(thread))
            }
            Provider::Hermes => {
                let launch = hermes::Launch::new(&account, &folder)?;
                (launch.arguments(), Some(Launch::Hermes(launch)), None)
            }
        };
        if asks {
            args.extend(asking(provider).iter().map(|arg| (*arg).to_owned()));
        }
        let resume = thread
            .map(|thread| -> Result<ResumeRecord> {
                Ok(ResumeRecord::new(
                    thread,
                    folder.canonicalize()?,
                    profile::Binding::record(&account)?,
                ))
            })
            .transpose()?;
        let empty_start = match (&launch, &resume) {
            (Some(Launch::Antigravity(start) | Launch::Codex(start)), _) => {
                Some(start.empty_start(asks))
            }
            (_, Some(source)) if provider == Provider::Grok => Some(EmptyStart {
                folder: source.folder.clone(),
                binding: source.binding.clone(),
                asks,
                pending: false,
            }),
            _ => None,
        };
        let handed = tools::Tools::open(root, provider);
        #[cfg(feature = "geni-api")]
        let mut launch = launch;
        if let Some(handed) = &handed {
            #[cfg(feature = "geni-api")]
            if provider == Provider::Claude
                && let Some(saved) = &resume
            {
                let _ = claude_mail::attach(&program, &saved.thread, true, &hearing, handed);
            }
            #[cfg(feature = "geni-api")]
            if let Some(Launch::Codex(start)) = &mut launch
                && previous.as_ref().is_none_or(|a| {
                    !a.session.account_agent
                        && a.session.imported.is_none()
                        && a.session.background_job.is_none()
                })
                && let Ok(server) = crate::codex::mail::Pickup::launch(
                    &program,
                    &account.home,
                    &folder,
                    None,
                    &handed.arguments,
                    &handed.key,
                )
            {
                server.verify_profile(&account)?;
                start.use_writer(server.pid().context("Codex server ended")?)?;
                args.splice(0..1, ["--remote".to_owned(), server.address()]);
                *handed.tools.pickup.lock().unwrap() = Some(server);
            }
            if args.first().is_none_or(|arg| arg != "--remote") {
                tools::join(provider, &mut args, &handed.arguments);
            }
        }
        args.extend(hearing.arguments());
        let agent = (provider, account.home.as_path());
        let key = handed
            .as_ref()
            .filter(|_| args.first().is_none_or(|arg| arg != "--remote"))
            .map(|handed| &handed.key);
        let mut process = Process::spawn_agent(id, program, args, folder, agent, key)?;
        process.session.label = Some(profile.label());
        process.session.cli = Some(profile);
        process.session.updated_at = process.updated_millis();
        let record =
            Archive::launched(&mut process.session, previous, resume, empty_start.as_ref())?;
        let (process, journal) = Self::attach(process, path, record, hearing)?;
        journal.keep_tools(handed.map(|handed| handed.tools));
        {
            let mut state = journal.state.lock().unwrap();
            state.launch = launch;
            state.empty_start = empty_start;
        }
        Ok((process, journal))
    }

    pub(crate) fn owns_thread(&self, profile: &AgentProfile, thread: &str) -> bool {
        if self.port.ended()
            || self
                .session
                .cli
                .as_ref()
                .is_none_or(|live| live.provider != profile.provider || live.id != profile.id)
        {
            return false;
        }
        self.state
            .lock()
            .unwrap()
            .archive
            .thread()
            .is_some_and(|own| own.thread == thread)
    }

    /// The conversation of its agent, once the agent has named it.
    pub(crate) fn thread(&self) -> Option<found::Thread> {
        if let Some(sending) = self.sending.lock().unwrap().as_ref() {
            return sending.thread.clone();
        }
        self.state.lock().unwrap().archive.thread()
    }

    /// Until then: where to expect the conversation, and since when.
    pub(crate) fn starting(&self) -> Option<found::Starting> {
        let profile = self.session.cli.as_ref()?;
        Some(found::Starting {
            provider: profile.provider,
            profile: profile.id.clone(),
            folder: self.session.folder.clone(),
            since: self.since,
        })
    }

    pub fn resume(
        root: &Path,
        id: u64,
        flags: Vec<String>,
        check_home: impl FnOnce(&Path, &AgentProfile, Option<&str>) -> Result<()>,
    ) -> Result<(Process, Self)> {
        let record = archive(root, id)?;
        if let Some(start) = &record.empty_start {
            ensure!(flags.is_empty(), "Start a new agent to change its options");
            let provider = start.binding.provider;
            let profile =
                record.reopen(root, start, |home, profile| check_home(home, profile, None))?;
            let program = crate::local::executable(provider)
                .with_context(|| format!("Install {} first", provider.label()))?;
            return Self::start_new(
                root,
                id,
                profile,
                program,
                record.session.folder.clone(),
                start.asks,
                Some(record),
            );
        }
        let mut ready = Ready::check(root, id, record, |home, profile, thread| {
            check_home(home, profile, Some(thread))
        })?;
        ready.ordinary()?;
        // Without new ones the session keeps those it had.
        if let Some(record) = ready.record.resume.as_mut().filter(|_| !flags.is_empty()) {
            record.flags = flags;
        }
        ready.start(root)
    }

    /// The program in a terminal that has the conversation open. Togle could
    /// go on with it: that is checked first, so nobody loses a program for a
    /// session that cannot open.
    pub fn in_terminal(
        root: &Path,
        id: u64,
        check_home: impl FnOnce(&Path, &AgentProfile, &str) -> Result<()>,
    ) -> Result<Option<found::Takeover>> {
        let ready = Ready::check(root, id, archive(root, id)?, check_home)?;
        ready.ordinary()?;
        ensure!(
            ready.record.session.folder.is_dir(),
            "The folder of this conversation is gone, so it can’t continue here."
        );
        found::Takeover::find(&ready.account.home, ready.profile.provider, &ready.thread)
    }

    fn attach(
        process: Process,
        path: PathBuf,
        archive: Archive,
        hearing: requests::Hearing,
    ) -> Result<(Process, Self)> {
        fs::create_dir_all(path.parent().context("Invalid session path")?)?;
        let port = process.agent_port()?;
        persist(&path, &archive)?;
        let journal = Self::bound(
            process.session.clone(),
            transcript::now(),
            port,
            State::new(path, archive, hearing.requests.clone()),
            hearing.requests,
            hearing.address,
        );
        Ok((process, journal))
    }

    fn bound(
        session: Session,
        since: u64,
        port: AgentPort,
        state: State,
        requests: Arc<requests::Requests>,
        address: Option<requests::Address>,
    ) -> Self {
        Self {
            session,
            since,
            bound: Arc::new(BoundJournal {
                port,
                state: Mutex::new(state),
                requests,
                address,
                sending: Mutex::default(),
                tools: OnceLock::new(),
                senders: OnceLock::new(),
                kept_back: Mutex::default(),
                #[cfg(test)]
                busy: Default::default(),
            }),
        }
    }

    pub(crate) fn pending_send(&self) -> Option<PendingSend> {
        self.sending
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.pending.clone())
    }

    /// Reserve under the session table lock. Only this conversation's state
    /// stays locked while its editor catches up and its receipt is saved.
    pub(crate) fn outgoing(&self) -> Result<Outgoing> {
        let write = self.port.reserve_chat()?;
        let state = self.state.try_lock().ok().context("The agent is busy")?;
        let prompt = state.requests.status(state.status);
        let (mut chat, status) = self.chat_snapshot(&state, false, prompt);
        // A send is not yet a receipt. Keep any real permission or
        // question on screen while the editor is processing the input.
        chat.ready = false;
        chat.queue.accepts = false;
        *self.sending.lock().unwrap() = Some(Sending {
            pending: PendingSend {
                bound: Arc::downgrade(&self.bound),
                done: Arc::default(),
            },
            thread: state.archive.thread(),
            chat,
            status,
            notice: (prompt == prompt::Prompt::Waiting).then(|| state.requests.notice()),
        });
        Ok(Outgoing {
            journal: Self {
                session: self.session.clone(),
                since: self.since,
                bound: self.bound.clone(),
            },
            write: Some(write),
            queued: None,
        })
    }

    pub fn rename(&mut self, profile: &AgentProfile) -> Result<()> {
        let mut state = self.bound.state.lock().unwrap();
        let mut next = state.archive.clone();
        next.session.cli = Some(profile.clone());
        next.session.label = Some(profile.label());
        state.replace(next)?;
        self.session = state.archive.session.clone();
        Ok(())
    }

    pub fn live(&self) -> Session {
        let mut session = self.session.clone();
        if let Some(sending) = self.sending.lock().unwrap().as_ref() {
            session.updated_at = self.port.activity().1;
            session.set_agent_status(sending.status);
            return session;
        }
        let exit = self.port.exit();
        session.ended = exit.is_some();
        session.updated_at = self.port.activity().1;
        let mut state = self.state.lock().unwrap();
        if let Some(exit) = exit {
            state.finish(&self.port);
            session.can_resume = state.can_resume();
            session.queued_start = session.can_resume && state.archive.queued_start();
            let status = match exit {
                togle_session::ProgramExit::Failed(_) => AgentStatus::Failed,
                _ => AgentStatus::Stopped,
            };
            state.reported = Some(status);
            session.set_agent_status(status);
            drop(state);
            // Continue may run before the next queue tick. Release the private
            // writer after recording the exit, before advertising a stopped CLI.
            if let Some(tools) = self.tools.get() {
                tools.clear();
            }
        } else {
            let (status, commands) = state.sample(&self.port, session.pid);
            session.commands_running = commands;
            session.set_agent_status(status);
        }
        session
    }

    /// Its terminal shows something that nobody has read yet.
    pub(crate) fn unread(&self) -> bool {
        let state = self.state.try_lock();
        !state.is_ok_and(|state| state.unread.is_none())
    }

    /// Review and confirmation both need a fresh, empty prompt. The process
    /// checks the observed revision again with its pending terminal input.
    pub(crate) fn check_update_idle(&self) -> Result<u64> {
        self.check_idle(false)
    }

    fn check_idle(&self, quiet_signal: bool) -> Result<u64> {
        ensure!(self.sending.lock().unwrap().is_none(), "The agent is busy");
        let mut state = self.state.try_lock().ok().context("The agent is busy")?;
        ensure!(
            state.display_ready(),
            "Checking the agent's latest activity"
        );
        let (status, commands) = state.sample_now(&self.port, self.session.pid);
        ensure!(
            status != AgentStatus::Waiting && !state.requests.asks(),
            "The agent is waiting for an answer or approval"
        );
        ensure!(
            status != AgentStatus::Watching && !commands,
            "The agent still has commands running"
        );
        let revision = state.observed.context("Check the agent prompt again")?;
        // The silent listener does not press Enter. A completed Claude
        // answer may leave a fully dim suggestion on an untouched line.
        // Do not change the shared prompt state used by other input paths.
        let hint = quiet_signal
            && status == AgentStatus::Ready
            && state.status == prompt::Prompt::Unknown
            && state.screen == prompt::Prompt::Unknown
            && state.claude_hint == Some(revision)
            && state.unread.is_none()
            && state.need == togle_session::TerminalNeed::Input
            && state.evidence.allows_idle_hint()
            && !state.stopped.left(self.session.pid);
        ensure!(
            state.open
                && (hint
                    || matches!(status, AgentStatus::Idle | AgentStatus::Ready)
                        && state.status == prompt::Prompt::Ready
                        && state.screen == prompt::Prompt::Ready),
            "Wait for the agent to finish and return to an empty prompt"
        );
        ensure!(
            state.archive.queue.iter().all(QueuedMessage::kept_back)
                && state.archive.progress.queued().is_empty(),
            "The agent still has queued messages"
        );
        let draft = &state.archive.draft;
        ensure!(
            quiet_signal
                || draft.text.is_empty() && draft.quote.is_none() && draft.images.is_empty(),
            "This conversation has an unsent draft"
        );
        Ok(revision)
    }

    /// The paired terminal already knows when the PTY exits. While the
    /// journal is busy keep its prior status on screen, without blocking.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn reported_status(&self) -> Option<AgentStatus> {
        self.state.try_lock().ok()?.reported
    }

    /// Ends what an earlier turn left running, and says how many commands.
    pub fn end_commands(&self) -> Result<usize> {
        self.end_left(&mut self.state.lock().unwrap())
    }

    /// The same for another device. It means what the turn that it saw left
    /// running, so a later turn keeps its commands.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn end_commands_of(&self, turn: Option<&str>, asked: u64) -> Result<usize> {
        let mut state = self.state.lock().unwrap();
        state.status(&self.port);
        state.turns.meant(turn, asked)?;
        self.end_left(&mut state)
    }

    fn end_left(&self, state: &mut State) -> Result<usize> {
        anyhow::ensure!(!self.port.ended(), "This session ended.");
        let since = state.evidence.commands_since();
        Ok(state.stopped.end(self.session.pid, since))
    }

    /// The request that a notice leads to, and whether it is a question. One
    /// without a card leads to the terminal.
    pub fn attention(&self) -> Option<(u64, bool)> {
        if self.port.ended() {
            return None;
        }
        if let Some(sending) = self.sending.lock().unwrap().as_ref() {
            return sending.notice;
        }
        let mut state = self.state.lock().unwrap();
        let status = if state.display_ready() {
            state.status(&self.port).1
        } else {
            state.requests.status(state.status)
        };
        (status == prompt::Prompt::Waiting).then(|| state.requests.notice())
    }

    /// Read only an original, provider-confirmed question. A queued paste, an
    /// imported history, or a partial transcript cannot supply a sorting hint.
    #[cfg(feature = "geni-api")]
    pub(crate) fn opening_question(&self) -> Option<String> {
        let state = self.state.try_lock().ok()?;
        let record = &state.archive;
        if record.session.imported.is_some()
            || record.resume.is_none()
            || !record.progress.has_opening()
        {
            return None;
        }
        let first = record.messages.iter().find(|row| row.user)?;
        (first.by_person()
            && first.meta.delivery == Some(togle_session::ChatDelivery::Delivered)
            && first.images.is_empty()
            && !first.text.starts_with("[Image]")
            && (!first.id.starts_with("terminal-") || first.id == "terminal-1"))
            .then(|| first.text.chars().take(4000).collect())
    }

    /// Read cached usage figures without mutating state or blocking a frame poll.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn cached_usage(&self) -> Option<Usage> {
        let state = self.state.try_lock().ok()?;
        let usage = state.archive.progress.usage();
        Some(Usage {
            context: usage
                .context
                .or_else(|| state.archive.context_usage.clone()),
            ..usage
        })
    }

    pub fn chat(&self) -> Chat {
        self.chat_status().0
    }

    /// Take the status and any pending question under the same lock. In
    /// particular, a CLI gets a moment to deliver a structured question
    /// before Chat falls back to asking someone to read its terminal.
    pub(crate) fn chat_status(&self) -> (Chat, AgentStatus) {
        if let Some(sending) = self.sending.lock().unwrap().as_ref() {
            return (sending.chat.clone(), sending.status);
        }
        let mut state = self.state.lock().unwrap();
        let ended = self.port.ended();
        if ended {
            state.finish(&self.port);
        }
        let status = if ended || state.display_ready() {
            state.status(&self.port).1
        } else {
            state.requests.status(state.status)
        };
        self.chat_snapshot(&state, ended, status)
    }

    fn chat_snapshot(
        &self,
        state: &State,
        ended: bool,
        mut status: prompt::Prompt,
    ) -> (Chat, AgentStatus) {
        let pending = state.requests.pending(&self.session.folder);
        let awaiting_card = status == prompt::Prompt::Waiting
            && pending.is_empty()
            && self.address.is_some()
            && state.asked.is_some_and(|since| since.elapsed() < CARD);
        if ended {
            status = prompt::Prompt::Unknown;
        } else if awaiting_card {
            status = prompt::Prompt::Working;
        }
        let working = status == prompt::Prompt::Working;
        let mut chat = state.archive.turn_snapshot(status);
        if working {
            chat.progress = state.follow.line.clone();
        }
        chat.ready = status == prompt::Prompt::Ready;
        chat.working = working;
        chat.disconnected = ended;
        chat.can_resume = ended && state.can_resume();
        chat.pending = pending;
        state.evidence.hide_question_copies(&mut chat);
        chat.yolo = state.requests.yolo();
        let asks = status == prompt::Prompt::Waiting && chat.pending.is_empty();
        chat.asks = asks.then_some(state.need);
        state.show_queue(&mut chat);
        chat.notice = match status {
            _ if ended => (!chat.can_resume).then_some("This terminal session ended."),
            // Between two states nothing is clear for a moment.
            prompt::Prompt::Unknown => state
                .unclear
                .is_some_and(|since| since.elapsed() >= UNCLEAR)
                .then_some("Open Terminal to finish setup, answer a prompt or continue typing."),
            prompt::Prompt::Typed => Some(
                "The agent’s terminal has unsent words. Your reply waits until they are sent or cleared.",
            ),
            _ => None,
        }
        .map(str::to_owned);
        let observed = if ended {
            match self.port.exit() {
                Some(togle_session::ProgramExit::Failed(_)) => AgentStatus::Failed,
                _ => AgentStatus::Stopped,
            }
        } else if !chat.pending.is_empty() || chat.asks.is_some() {
            AgentStatus::Waiting
        } else if awaiting_card {
            AgentStatus::Working
        } else {
            state.reported.unwrap_or(AgentStatus::Idle)
        };
        (chat, observed)
    }

    pub(crate) fn older(&self, before: &str) -> Option<Older> {
        self.state.lock().unwrap().archive.older(before)
    }

    pub fn earlier(&self, before: &str) -> Result<togle_session::ChatPage> {
        // A paired viewer can race another send after preparing its page.
        // Never hold the host table while waiting for the editor in that case.
        self.state
            .try_lock()
            .ok()
            .context("The agent is busy. Try loading earlier messages again.")?
            .archive
            .page_before(before)
    }
}

/// A saved session that its agent can go on with, as long as nobody else has
/// the conversation open.
struct Ready {
    id: u64,
    record: Archive,
    copy: Option<legacy_claude::Prepared>,
    profile: AgentProfile,
    account: crate::local::Account,
    thread: String,
    program: PathBuf,
    /// The command line that holds an account agent to looking.
    view: Option<Vec<String>>,
}

impl Ready {
    fn check(
        root: &Path,
        id: u64,
        record: Archive,
        check_home: impl FnOnce(&Path, &AgentProfile, &str) -> Result<()>,
    ) -> Result<Self> {
        ensure!(
            record.session.id == id
                && (record.session.agent_item() || record.session.account_agent),
            "Choose an interactive agent"
        );
        ensure!(!is_hermes_archive(&record.session), HERMES_ARCHIVE_NOTICE);
        let copy = legacy_claude::Prepared::read(root, &record.session)?;
        ensure!(
            !record.copied_claude() || copy.is_some(),
            "Stage the original Claude transcript before continuing this conversation"
        );
        let (provider, profile_id, thread) = if let Some(copy) = &copy {
            (Provider::Claude, copy.profile.clone(), copy.thread.clone())
        } else {
            let resume = record
                .resume
                .as_ref()
                .context("No verified CLI session is available to resume")?;
            resume.verify(&record.session)?;
            (
                resume.binding.provider,
                resume.binding.id.clone(),
                if resume.binding.provider == Provider::Hermes {
                    record.original_hermes_thread(resume)?
                } else {
                    resume.thread.clone()
                },
            )
        };
        let profile = crate::local::profile(provider, &profile_id)?;
        let account = crate::local::account(provider, &profile.id)?;
        check_home(&account.home, &profile, &thread)?;
        let program = crate::local::executable(provider)
            .with_context(|| format!("Install {} first", provider.label()))?;
        Ok(Self {
            id,
            record,
            copy,
            profile,
            account,
            thread,
            program,
            view: None,
        })
    }

    /// The terminal of an account agent opens only through its account, which
    /// holds it to looking.
    fn ordinary(&self) -> Result<()> {
        ensure!(
            !self.record.session.account_agent,
            "Open this conversation from its account."
        );
        Ok(())
    }

    fn start(self, root: &Path) -> Result<(Process, Journal)> {
        let provider = self.profile.provider;
        let job = found::free(&self.account.home, provider, &self.thread)?;
        if provider == Provider::Antigravity {
            resume::ensure_agy_free(&self.account.home, &self.thread)?;
        }
        if provider == Provider::Codex {
            let home = &self.account.home;
            resume::ensure_writer_free(home, &self.thread)?;
            // The CLI receives a thread ID, not a file path. Its lookup
            // must have just one candidate even for a freshly created CLI.
            let known = self.record.resume.as_ref();
            let known = known.context("No saved Codex identity")?;
            ensure!(
                Some(resume::unique_rollout(home, &self.thread, known.found)?) == known.rollout,
                "The selected Codex session moved"
            );
        }
        let attaching = job.is_some();
        let held = self.view.is_some();
        // A screen that already runs has the rights it started with.
        ensure!(
            !(attaching && held),
            "This conversation is open in another program."
        );
        let mut args = self.arguments(job);
        let Self {
            id,
            mut record,
            copy,
            profile,
            account,
            thread,
            program,
            view: _,
        } = self;
        let (folder, path) = if let Some(copy) = copy {
            let folder = copy.provider_folder()?;
            legacy_claude::Launch::prepare(
                copy,
                root,
                &record.session,
                &account,
                record.legacy_loaded,
            )?;
            record.continue_copy(ResumeRecord::new(
                thread,
                folder.canonicalize()?,
                profile::Binding::record(&account)?,
            ))?;
            record.legacy_loaded = true;
            (folder, legacy_claude::checkpoint(root, id))
        } else {
            record.index_legacy_cards();
            let path = if record
                .resume
                .as_ref()
                .is_some_and(|resume| resume.original_header.is_some())
            {
                legacy_codex::path(root, id)
            } else {
                history::path(root, id)
            };
            (record.session.folder.clone(), path)
        };
        let agent = (provider, account.home.as_path());
        // A screen of an agent that already runs takes no new options.
        let handed = (!attaching && !held)
            .then(|| tools::Tools::open(root, provider))
            .flatten();
        if let Some(handed) = &handed {
            // Keep the private transport while paused. Unpausing does not restart the terminal.
            #[cfg(feature = "geni-api")]
            let remote = provider == Provider::Codex
                && args.len() == 3
                && args[0] == "--no-daemon"
                && args[1] == "resume"
                && record.session.imported.is_none()
                && !record.session.account_agent
                && record.session.background_job.is_none()
                && record
                    .resume
                    .as_ref()
                    .is_some_and(|r| !r.found && !r.account && r.original_header.is_none());
            #[cfg(not(feature = "geni-api"))]
            let attached = false;
            #[cfg(feature = "geni-api")]
            let mut attached = false;
            #[cfg(feature = "geni-api")]
            if remote
                && let Some(saved) = &record.resume
                && let Ok(file) = saved.file()
                && let Ok(server) = crate::codex::mail::Pickup::launch(
                    &program,
                    &account.home,
                    &folder,
                    Some((&saved.thread, &file)),
                    &handed.arguments,
                    &handed.key,
                )
            {
                server.verify_profile(&account)?;
                args.splice(0..1, ["--remote".to_owned(), server.address()]);
                *handed.tools.pickup.lock().unwrap() = Some(server);
                attached = true;
            }
            if !attached {
                tools::join(provider, &mut args, &handed.arguments);
            }
        }
        let hearing = if attaching || held {
            requests::Hearing::terminal_only(record.next_review)
        } else {
            requests::Hearing::open(root, provider, &folder, record.next_review)
        };
        #[cfg(feature = "geni-api")]
        if provider == Provider::Claude
            && !attaching
            && !held
            && record.session.imported.is_none()
            && !record.session.account_agent
            && record.session.background_job.is_none()
            && let Some(saved) = record.resume.as_ref().filter(|r| !r.found && !r.account)
            && let Some(handed) = &handed
        {
            let _ = claude_mail::attach(&program, &saved.thread, false, &hearing, handed);
        }
        args.extend(hearing.arguments());
        let key = handed
            .as_ref()
            .filter(|_| args.first().is_none_or(|a| a != "--remote"))
            .map(|handed| &handed.key);
        let mut process = Process::spawn_agent(id, program, args, folder, agent, key)?;
        process.session.imported = record.session.imported.clone();
        process.session.label = record
            .session
            .label
            .clone()
            .or_else(|| Some(profile.label()));
        process.session.cli = Some(profile);
        process.session.background_job = record.session.background_job;
        process.session.account_agent = record.session.account_agent;
        process.session.updated_at = process.updated_millis();
        record.session = process.session.clone();
        record.progress.forget_queue();
        let (process, journal) = Journal::attach(process, path, record, hearing)?;
        journal.keep_tools(handed.map(|handed| handed.tools));
        Ok((process, journal))
    }

    /// `job` runs in the background already: Togle only opens its screen.
    fn arguments(&self, job: Option<String>) -> Vec<String> {
        if let Some(job) = job {
            return vec!["attach".into(), job];
        }
        if let Some(view) = &self.view {
            return account::resume_line(view, &self.thread);
        }
        let record = self.record.resume.as_ref().filter(|_| self.copy.is_none());
        let words: &[&str] = match self.profile.provider {
            Provider::Claude => &["--resume", &self.thread],
            Provider::Grok => &["--resume", &self.thread, "--fullscreen"],
            Provider::Antigravity => &["--conversation", &self.thread],
            Provider::Hermes => &["--tui", "--resume", &self.thread, "--no-restore-cwd"],
            Provider::Codex if record.is_some_and(|record| record.original_header.is_some()) => &[
                "--no-daemon",
                "resume",
                "--sandbox",
                "read-only",
                "--ask-for-approval",
                "on-request",
                &self.thread,
            ],
            Provider::Codex => &["--no-daemon", "resume", &self.thread],
        };
        let flags = record.map_or(&[][..], |record| &record.flags);
        words
            .iter()
            .map(|word| (*word).to_owned())
            .chain(flags.iter().cloned())
            .collect()
    }
}

impl Drop for BoundJournal {
    fn drop(&mut self) {
        if self.port.ended()
            && let Ok(state) = self.state.get_mut()
        {
            state.finish(&self.port);
        }
    }
}

fn is_hermes_archive(session: &Session) -> bool {
    session
        .imported
        .as_ref()
        .is_some_and(|source| source.provider == Provider::Hermes)
}
