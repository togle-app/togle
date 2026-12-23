//! Agent sessions run in the same host PTY as a project terminal.
//! This module keeps task links and drafts, never a second transport.
use crate::process::{AgentPort, Process};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use togle_session::{
    AgentProfile, Chat, ChatMessage, ContextUsage, DeliveredReply, Delivery, Draft, PairedReply,
    Provider, QueuedMessage, Session, Usage,
};

mod batch;
pub(crate) use batch::Batch;
#[cfg(feature = "reach-setup")]
mod continuation;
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
#[cfg(feature = "reach-setup")]
pub(crate) use messages::Typed;
mod profile;
pub(crate) mod prompt;
mod queue;
mod resume;
#[cfg(test)]
pub(crate) mod scripted;
mod transcript;
mod turns;
#[cfg(feature = "geni-api")]
pub(crate) use transcript::review::Turn as CheckedTurn;

pub(crate) use history::{
    CopiedCodex, can_resume, copied_codex, copied_messages, copied_sessions, earlier_saved_chat,
    older_saved, saved, saved_chat,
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
pub(crate) use transcript::Older;

const DIRECTORY: &str = "terminal-sessions";
const LEGACY_DIRECTORY: &str = "acp-conversations";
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
    /// Someone started this conversation outside Togle. Its thread alone
    /// identifies it, since its agent can change folders on the way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    found: bool,
}

impl ResumeRecord {
    fn check(&self, session: &Session) -> Result<()> {
        ensure!(
            session.agent_item()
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
        ensure!(
            session.folder.canonicalize()? == self.folder,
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
                new_turn: None,
                background_job: None,
                can_resume: false,
                legacy_chat: false,
                imported: None,
                outside: None,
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

    fn can_resume(&self, root: Option<&Path>) -> bool {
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
    port: AgentPort,
    state: Mutex<State>,
}

#[derive(Clone)]
enum Launch {
    Codex(resume::Launch),
    Hermes(hermes::Launch),
}

struct State {
    archive: Archive,
    path: PathBuf,
    observed: Option<u64>,
    status: prompt::Prompt,
    /// The CLI works and its input box is empty, so it takes words meanwhile.
    open: bool,
    /// What the CLI asks for while it waits.
    need: togle_session::TerminalNeed,
    turns: turns::Turns,
    /// Since when it waits at its prompt.
    idle: Option<std::time::Instant>,
    last_sent: Option<u64>,
    hold: queue::Hold,
    launch: Option<Launch>,
    follow: transcript::Follower,
}

impl State {
    fn new(path: PathBuf, archive: Archive) -> Self {
        Self {
            hold: queue::Hold::kept(&archive),
            archive,
            path,
            observed: None,
            last_sent: None,
            launch: None,
            follow: Default::default(),
            status: prompt::Prompt::Unknown,
            open: false,
            need: Default::default(),
            turns: turns::Turns::default(),
            idle: None,
        }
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

    fn status(&mut self, port: &AgentPort) -> (u64, prompt::Prompt) {
        let (revision, _) = port.activity();
        self.follow(port, revision);
        if self.last_sent == Some(revision) {
            return (revision, prompt::Prompt::Working);
        }
        if self.observed != Some(revision) {
            let Some((frame, editing)) = port.frame(revision) else {
                // A busy renderer can recover without another byte of output.
                return (revision, prompt::Prompt::Unknown);
            };
            let provider = self.archive.session.cli.as_ref().map(|cli| cli.provider);
            let status = provider
                .map(|provider| prompt::inspect(&frame, provider, editing))
                .unwrap_or_default();
            self.open = status == prompt::Prompt::Working
                && !editing
                && provider.is_some_and(|provider| prompt::open(&frame, provider));
            if status == prompt::Prompt::Waiting {
                self.need = prompt::need(&frame);
            }
            if status == prompt::Prompt::Waiting && self.status != status {
                self.archive.next_review = self.archive.next_review.saturating_add(1);
            }
            self.turns.observe(status);
            self.status = status;
            self.observed = Some(revision);
        }
        if self.status == prompt::Prompt::Ready {
            self.follow.line = None;
            self.hold.turn_ended();
            self.idle.get_or_insert_with(std::time::Instant::now);
        } else {
            self.idle = None;
        }
        (revision, self.status)
    }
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
    pub fn launch(
        root: &Path,
        id: u64,
        profile: AgentProfile,
        program: PathBuf,
        folder: PathBuf,
    ) -> Result<(Process, Self)> {
        let provider = profile.provider;
        let account = crate::local::account(provider, &profile.id)?;
        account.prepare()?;
        let (args, launch, thread) = match provider {
            Provider::Codex => {
                let launch = resume::Launch::record(&account, &folder).ok();
                (vec!["--no-daemon".into()], launch.map(Launch::Codex), None)
            }
            Provider::Claude => {
                let thread = thread_id()?;
                (
                    vec!["--session-id".into(), thread.clone()],
                    None,
                    Some(thread),
                )
            }
            Provider::Hermes => {
                let launch = hermes::Launch::new(&account, &folder)?;
                (launch.arguments(), Some(Launch::Hermes(launch)), None)
            }
        };
        let resume = thread
            .map(|thread| -> Result<ResumeRecord> {
                Ok(ResumeRecord {
                    thread,
                    folder: folder.canonicalize()?,
                    binding: profile::Binding::record(&account)?,
                    rollout: None,
                    original_header: None,
                    found: false,
                })
            })
            .transpose()?;
        let agent = Some((provider, account.home.as_path()));
        let mut process = Process::spawn_in(id, program, args, folder, agent)?;
        process.session.label = Some(profile.label());
        process.session.cli = Some(profile);
        process.session.updated_at = process.updated_millis();
        let record = Archive {
            session: process.session.clone(),
            draft: Draft::default(),
            messages: Vec::new(),
            progress: Default::default(),
            queue: Vec::new(),
            delivered_replies: Vec::new(),
            context_usage: None,
            next: 0,
            next_review: 0,
            resume,
            imported_images: BTreeMap::new(),
            native_images: BTreeMap::new(),
            legacy_loaded: false,
            copied_messages: 0,
            binding: Some(thread_id()?),
        };
        let path = root.join(DIRECTORY).join(format!("{id}.json"));
        ensure!(!path.try_exists()?, "The session ID already exists");
        let (process, mut journal) = Self::attach(process, path, record)?;
        journal.state.get_mut().unwrap().launch = launch;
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
        check_home: impl FnOnce(&Path, &AgentProfile, &str) -> Result<()>,
    ) -> Result<(Process, Self)> {
        let record = archive(root, id)?;
        Self::resume_record(root, id, record, check_home)
    }

    fn resume_record(
        root: &Path,
        id: u64,
        mut record: Archive,
        check_home: impl FnOnce(&Path, &AgentProfile, &str) -> Result<()>,
    ) -> Result<(Process, Self)> {
        ensure!(
            record.session.id == id && record.session.agent_item(),
            "Choose an interactive agent"
        );
        ensure!(!is_hermes_archive(&record.session), HERMES_ARCHIVE_NOTICE);
        let copied = legacy_claude::Prepared::read(root, &record.session)?;
        ensure!(
            !record.copied_claude() || copied.is_some(),
            "Stage the original Claude transcript before continuing this conversation"
        );
        let (provider, profile_id, thread) = if let Some(copy) = &copied {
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
        let home = &account.home;
        check_home(home, &profile, &thread)?;
        found::check_free(home, provider, &thread)?;
        if provider == Provider::Codex {
            resume::ensure_writer_free(home, &thread)?;
            // The CLI receives a thread ID, not a file path. Its lookup
            // must have just one candidate even for a freshly created CLI.
            let known = record.resume.as_ref().context("No saved Codex identity")?;
            ensure!(
                Some(resume::unique_rollout(home, &thread, known.found)?) == known.rollout,
                "The selected Codex session moved"
            );
        }
        let program = crate::local::executable(provider)
            .with_context(|| format!("Install {} first", provider.label()))?;
        let (folder, path) = if let Some(copy) = copied {
            let folder = copy.provider_folder()?;
            legacy_claude::Launch::prepare(
                copy,
                root,
                &record.session,
                &account,
                record.legacy_loaded,
            )?;
            record.continue_copy(ResumeRecord {
                thread: thread.clone(),
                folder: folder.canonicalize()?,
                binding: profile::Binding::record(&account)?,
                rollout: None,
                original_header: None,
                found: false,
            })?;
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
        let args = match provider {
            Provider::Claude => vec!["--resume".into(), thread],
            Provider::Hermes => vec![
                "--tui".into(),
                "--resume".into(),
                thread,
                "--no-restore-cwd".into(),
            ],
            Provider::Codex
                if record
                    .resume
                    .as_ref()
                    .is_some_and(|resume| resume.original_header.is_some()) =>
            {
                vec![
                    "--no-daemon".into(),
                    "resume".into(),
                    "--sandbox".into(),
                    "read-only".into(),
                    "--ask-for-approval".into(),
                    "on-request".into(),
                    thread,
                ]
            }
            Provider::Codex => vec!["--no-daemon".into(), "resume".into(), thread],
        };
        let agent = Some((provider, account.home.as_path()));
        let mut process = Process::spawn_in(id, program, args, folder, agent)?;
        process.session.imported = record.session.imported.clone();
        process.session.label = record
            .session
            .label
            .clone()
            .or_else(|| Some(profile.label()));
        process.session.cli = Some(profile);
        process.session.background_job = record.session.background_job;
        process.session.updated_at = process.updated_millis();
        record.session = process.session.clone();
        record.progress.forget_queue();
        Self::attach(process, path, record)
    }

    fn attach(process: Process, path: PathBuf, archive: Archive) -> Result<(Process, Self)> {
        fs::create_dir_all(path.parent().context("Invalid session path")?)?;
        let port = process.agent_port()?;
        persist(&path, &archive)?;
        let journal = Self {
            session: process.session.clone(),
            since: transcript::now(),
            port,
            state: Mutex::new(State::new(path, archive)),
        };
        Ok((process, journal))
    }

    pub fn rename(&mut self, profile: &AgentProfile) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let mut next = state.archive.clone();
        next.session.cli = Some(profile.clone());
        next.session.label = Some(profile.label());
        state.replace(next)?;
        self.session = state.archive.session.clone();
        Ok(())
    }

    pub fn live(&self) -> Session {
        let mut session = self.session.clone();
        session.ended = self.port.ended();
        session.updated_at = self.port.activity().1;
        let mut state = self.state.lock().unwrap();
        if session.ended {
            state.finish(&self.port);
            session.can_resume = state.can_resume();
        } else {
            let status = state.status(&self.port).1;
            session.waiting = u16::from(status == prompt::Prompt::Waiting);
            session.working = status == prompt::Prompt::Working;
        }
        session
    }

    /// A notice navigates to the PTY. Only the CLI can display or decide the
    /// choices. No action token is generated from terminal text.
    pub fn attention(&self) -> Option<u64> {
        if self.port.ended() {
            return None;
        }
        let mut state = self.state.lock().unwrap();
        (state.status(&self.port).1 == prompt::Prompt::Waiting).then_some(state.archive.next_review)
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
        (first.meta.delivery == Some(togle_session::ChatDelivery::Delivered)
            && first.images.is_empty()
            && !first.text.starts_with("[Image]")
            && (!first.id.starts_with("terminal-") || first.id == "terminal-1"))
            .then(|| first.text.chars().take(4000).collect())
    }

    pub fn chat(&self) -> Chat {
        let mut state = self.state.lock().unwrap();
        let ended = self.port.ended();
        if ended {
            state.finish(&self.port);
        }
        let mut status = state.status(&self.port).1;
        if ended {
            status = prompt::Prompt::Unknown;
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
        chat.asks = (status == prompt::Prompt::Waiting).then_some(state.need);
        state.show_queue(&mut chat);
        chat.notice = if ended {
            (!chat.can_resume).then_some("This terminal session ended.")
        } else {
            (status == prompt::Prompt::Unknown)
                .then_some("Open Terminal to finish setup, answer a prompt or continue typing.")
        }
        .map(str::to_owned);
        chat
    }

    pub(crate) fn older(&self, before: &str) -> Option<Older> {
        self.state.lock().unwrap().archive.older(before)
    }

    pub fn earlier(&self, before: &str) -> Result<togle_session::ChatPage> {
        self.state.lock().unwrap().archive.page_before(before)
    }
}

impl Drop for Journal {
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
