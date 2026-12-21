use acp::v1::{ConnectionTo, schema::*};
use agent_client_protocol as acp;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use togle_session::{
    Chat, ChatMessage, ChatRequest, ContextUsage, DeliveredReply, Delivery, Draft, JobState,
    PairedReply, Prompt, Provider, QueuedMessage, Session, SessionCost, Usage,
};

mod import;
mod legacy_claude;
mod profile;
pub(crate) use import::IMPORTED_SESSION as IMPORTED_SESSION_BASE;
pub use import::import_conversation;
pub(crate) use import::save_copied_image;
pub(crate) use legacy_claude::stage as stage_legacy_claude;
pub(crate) use profile::replace_generation;

const HERMES_ARCHIVE_NOTICE: &str = "Hermes Chat archive. Continuing the original thread requires a verified account. Start a new Hermes task in this project and review any unsent messages here.";

pub struct Agent {
    pub session: Session,
    pub profile_home: Option<PathBuf>,
    state: Arc<Mutex<State>>,
    wake: async_channel::Sender<()>,
    stop: async_channel::Sender<()>,
}

#[derive(Clone)]
pub struct ProfileLaunch {
    pub provider: Provider,
    pub id: String,
    pub home: PathBuf,
    pub label: String,
    pub background_job: Option<u64>,
}

impl ProfileLaunch {
    pub fn command(&self, folder: &Path) -> Result<(PathBuf, Vec<String>)> {
        ensure!(
            crate::local::acp_profile_program(self.provider).is_some(),
            "Install an ACP adapter for this agent"
        );
        let folder = folder
            .to_str()
            .context("Choose a Unicode project path")?
            .to_owned();
        Ok((
            std::env::current_exe()?,
            vec![
                "profile-adapter".into(),
                "serve".into(),
                self.provider.key().into(),
                self.id.clone(),
                folder,
            ],
        ))
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct ResumeRecord {
    thread: SessionId,
    folder: PathBuf,
    binding: profile::Binding,
}

impl ResumeRecord {
    fn check(&self, folder: &Path) -> Result<()> {
        ensure!(
            folder.canonicalize()? == self.folder,
            "The original project directory changed"
        );
        self.binding.check()
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Archive {
    session: Session,
    draft: Draft,
    messages: Vec<ChatMessage>,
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
    #[serde(default)]
    legacy_loaded: bool,
    #[serde(skip)]
    copied_messages: usize,
}

impl Archive {
    fn can_resume(&self) -> bool {
        !is_hermes_archive(&self.session)
            && self
                .resume
                .as_ref()
                .is_some_and(|resume| resume.check(&self.session.folder).is_ok())
    }
}

struct State {
    archive: Archive,
    path: PathBuf,
    thread: Option<SessionId>,
    replay: Option<ReplayWitness>,
    pending: BTreeMap<u64, (ChatRequest, async_channel::Sender<bool>)>,
    inflight: Option<u64>,
    answer: Option<String>,
    truncated_answer: bool,
    job_outcome: Option<JobState>,
    ended: bool,
    notice: Option<String>,
}

struct ReplayWitness {
    thread: SessionId,
    text: String,
    tail: String,
    matched: bool,
}

impl ReplayWitness {
    fn observe(&mut self, note: &SessionNotification) {
        if self.matched || note.session_id != self.thread {
            return;
        }
        if let SessionUpdate::UserMessageChunk(chunk) = &note.update
            && let ContentBlock::Text(content) = &chunk.content
        {
            self.tail.push_str(&content.text);
            self.matched = self.tail.contains(&self.text);
            let start = self.tail.len().saturating_sub(self.text.len());
            self.tail.drain(..self.tail.floor_char_boundary(start));
        } else if matches!(note.update, SessionUpdate::AgentMessageChunk(_)) {
            self.tail.clear();
        }
    }
}

impl Agent {
    pub fn launch(
        root: &Path,
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        profile: Option<ProfileLaunch>,
    ) -> Result<Self> {
        ensure!(
            program.is_absolute() && program.is_file(),
            "Choose an installed ACP executable"
        );
        ensure!(
            folder.is_absolute() && folder.is_dir(),
            "Choose an existing project folder"
        );
        ensure!(
            args.len() <= 64 && args.iter().map(String::len).sum::<usize>() <= 8192,
            "Too many ACP arguments"
        );
        let program = program.canonicalize()?;
        let name = program
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("ACP agent");
        let session = Session {
            id,
            pid: 0,
            folder,
            parent: None,
            ended: false,
            codex_profile: None,
            label: Some(
                profile
                    .as_ref()
                    .map_or_else(|| name.to_owned(), |profile| profile.label.clone()),
            ),
            sign_in: false,
            waiting: 0,
            working: false,
            background_job: profile.as_ref().and_then(|profile| profile.background_job),
            can_resume: false,
            acp: true,
            imported: None,
        };
        let archive = Archive {
            session: session.clone(),
            draft: Draft::default(),
            messages: Vec::new(),
            queue: Vec::new(),
            delivered_replies: Vec::new(),
            context_usage: None,
            next: 0,
            next_review: 0,
            resume: None,
            imported_images: BTreeMap::new(),
            legacy_loaded: false,
            copied_messages: 0,
        };
        Self::spawn(root, program, args, archive, profile, None)
    }

    pub fn resume(
        root: &Path,
        id: u64,
        check_home: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<Self> {
        let mut archive = archive(root, id)?;
        ensure!(!is_hermes_archive(&archive.session), HERMES_ARCHIVE_NOTICE);
        let copied = legacy_claude::Prepared::read(root, &archive.session)?;
        let (provider, id) = if let Some(copied) = &copied {
            (Provider::Claude, copied.profile.as_str())
        } else {
            let recorded = archive
                .resume
                .as_ref()
                .context("The adapter did not save a resumable session")?;
            recorded.check(&archive.session.folder)?;
            (recorded.binding.provider, recorded.binding.id.as_str())
        };
        let profile = crate::local::profile(provider, id)?;
        let launch = ProfileLaunch {
            provider,
            home: crate::local::home(provider, &profile.id)?,
            id: profile.id,
            label: format!("{} · {}", provider.label(), profile.name),
            background_job: archive.session.background_job,
        };
        check_home(&launch.home)?;
        let copied_folder = copied
            .as_ref()
            .map(legacy_claude::Prepared::provider_folder)
            .transpose()?;
        let folder = copied_folder.as_deref().unwrap_or(&archive.session.folder);
        let (program, args) = launch.command(folder)?;
        archive.session.ended = false;
        archive.session.can_resume = false;
        if copied.is_none() && archive.session.background_job.is_none() {
            archive.session.label = Some(launch.label.clone());
        }
        Self::spawn(root, program, args, archive, Some(launch), copied)
    }

    pub fn uses_profile(&self, home: &Path) -> bool {
        self.profile_home.as_deref() == Some(home)
    }

    fn spawn(
        root: &Path,
        program: PathBuf,
        args: Vec<String>,
        archive: Archive,
        profile: Option<ProfileLaunch>,
        copied: Option<legacy_claude::Prepared>,
    ) -> Result<Self> {
        let session = archive.session.clone();
        let id = session.id;
        let directory = root.join(if copied.is_some() {
            legacy_claude::CHECKPOINTS
        } else {
            "acp-conversations"
        });
        fs::create_dir_all(&directory)?;
        let state = State {
            archive,
            path: directory.join(format!("{id}.json")),
            thread: None,
            replay: None,
            pending: BTreeMap::new(),
            inflight: None,
            answer: None,
            truncated_answer: false,
            job_outcome: None,
            ended: false,
            notice: None,
        };
        state.persist()?;
        let state = Arc::new(Mutex::new(state));
        let (wake, work) = async_channel::bounded(1);
        let (stop, ending) = async_channel::bounded(1);
        let worker = state.clone();
        let project = session.folder.clone();
        let launched_profile = profile.clone();
        let root = root.to_path_buf();
        std::thread::Builder::new()
            .name(format!("togle-acp-{id}"))
            .spawn(move || {
                let outcome = (|| {
                    let legacy = if let Some(copied) = copied {
                        let profile = launched_profile
                            .as_ref()
                            .context("Select a Claude profile")?;
                        let saved = worker.lock().unwrap().archive.clone();
                        let legacy = legacy_claude::Launch::prepare(
                            copied,
                            &root,
                            &saved.session,
                            &profile.home,
                            saved.legacy_loaded,
                        )
                        .inspect_err(|error| {
                            setup_error(&worker, error.to_string());
                        })?;
                        Some(legacy)
                    } else {
                        None
                    };
                    let connector =
                        acp::AcpAgent::new(acp::AcpAgentConfig::new(program).args(args));
                    pollster::block_on(run(
                        connector,
                        project,
                        launched_profile,
                        legacy,
                        worker.clone(),
                        work,
                        ending,
                    ))
                })();
                let mut state = worker.lock().unwrap();
                state.ended = true;
                state.pending.clear();
                state.inflight = None;
                for reply in &mut state.archive.queue {
                    reply.state = Delivery::Unconfirmed;
                }
                if state.archive.session.background_job.is_some() && state.job_outcome.is_none() {
                    state.job_outcome = Some(if outcome.is_ok() {
                        JobState::Interrupted
                    } else {
                        JobState::Failed
                    });
                }
                if state.notice.is_none() {
                    state.notice = Some(
                        if outcome.is_ok() {
                            "Agent session stopped."
                        } else {
                            "The ACP connection closed."
                        }
                        .into(),
                    );
                }
                let _ = state.persist();
            })?;
        Ok(Self {
            session,
            profile_home: profile.map(|profile| profile.home),
            state,
            wake,
            stop,
        })
    }

    pub fn chat(&self) -> Chat {
        self.state.lock().unwrap().snapshot()
    }

    pub fn earlier(&self, before: &str) -> Result<togle_session::ChatPage> {
        let state = self.state.lock().unwrap();
        crate::chat_history::before(&state.archive.messages, before)
    }

    pub fn live(&self) -> Session {
        let state = self.state.lock().unwrap();
        let mut session = self.session.clone();
        session.ended = state.ended;
        session.can_resume = state.ended && state.can_resume();
        session.working = state.inflight.is_some() || state.answer.is_some();
        session.waiting = state.pending.len().min(u16::MAX as usize) as u16;
        session
    }

    pub fn busy(&self) -> bool {
        let state = self.state.lock().unwrap();
        !state.ended
            && (state.thread.is_none()
                || state.inflight.is_some()
                || state.answer.is_some()
                || state
                    .archive
                    .queue
                    .iter()
                    .any(|reply| reply.state != Delivery::Unconfirmed))
    }

    pub fn job_progress(&self) -> (bool, Option<JobState>) {
        let state = self.state.lock().unwrap();
        (
            state.thread.is_some() && !state.ended,
            state
                .job_outcome
                .or(state.ended.then_some(JobState::Interrupted)),
        )
    }

    pub fn final_text(&self) -> Option<String> {
        let state = self.state.lock().unwrap();
        state
            .archive
            .messages
            .last()
            .filter(|row| !row.user)
            .map(|row| row.text.clone())
    }

    pub fn notice(&self) -> Option<String> {
        self.state.lock().unwrap().notice.clone()
    }

    pub fn draft(&self, text: String, version: u64) -> Result<Draft> {
        ensure!(text.len() <= 16_000, "Draft is too long");
        let mut state = self.state.lock().unwrap();
        ensure!(
            state.archive.draft.version == version,
            "The draft changed in another window"
        );
        let mut next = state.archive.clone();
        next.draft.text = text;
        next.draft.version = version.checked_add(1).context("Draft version overflow")?;
        state.replace(next)?;
        Ok(state.archive.draft.clone())
    }

    pub fn remove_copied_image(&self, image: u64, version: u64) -> Result<Draft> {
        let mut state = self.state.lock().unwrap();
        ensure!(
            state.archive.draft.version == version,
            "The draft changed in another window"
        );
        let mut next = state.archive.clone();
        let index = next
            .draft
            .images
            .iter()
            .position(|row| row.id == image)
            .context("This copied image is no longer attached")?;
        next.draft.images.remove(index);
        next.draft.version = version.checked_add(1).context("Draft version overflow")?;
        state.replace(next)?;
        Ok(state.archive.draft.clone())
    }

    pub fn send(&self, text: String, version: Option<u64>) -> Result<()> {
        self.send_from(text, version, None)
    }

    #[cfg(feature = "reach-setup")]
    pub fn send_paired(&self, text: String, reply: PairedReply) -> Result<()> {
        self.send_from(text, None, Some(reply))
    }

    fn send_from(
        &self,
        text: String,
        version: Option<u64>,
        paired_reply: Option<PairedReply>,
    ) -> Result<()> {
        let limit = if self.session.background_job.is_some() {
            16_000
        } else {
            4_000
        };
        ensure!(
            !text.trim().is_empty() && text.len() <= limit,
            "Enter a message up to {limit} bytes"
        );
        let mut state = self.state.lock().unwrap();
        ensure!(
            state.thread.is_some() && !state.ended,
            "This ACP agent is not connected"
        );
        ensure!(
            state.archive.queue.len() < 8,
            "This conversation already has eight queued messages"
        );
        let mut next = state.archive.clone();
        if let Some(version) = version {
            ensure!(
                next.draft.version == version && next.draft.text == text,
                "The draft changed in another window"
            );
            ensure!(
                next.draft.images.is_empty(),
                "Save the copied images and remove them from this draft before sending in Chat"
            );
            next.draft.text.clear();
            next.draft.version = version.checked_add(1).context("Draft version overflow")?;
        }
        next.next = next
            .next
            .checked_add(1)
            .context("Session message limit reached")?;
        next.queue.push(QueuedMessage {
            id: next.next,
            text,
            state: Delivery::Queued,
            legacy_receipt: None,
            paired_reply,
            images: Vec::new(),
        });
        state.replace(next)?;
        let _ = self.wake.try_send(());
        Ok(())
    }

    pub fn remove(&self, message: u64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        ensure!(
            state.inflight != Some(message),
            "The agent is receiving this message"
        );
        let mut next = state.archive.clone();
        next.queue.retain(|reply| reply.id != message);
        state.replace(next)
    }

    pub fn decide(&self, request: u64, allow: bool) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let (_, sender) = state
            .pending
            .remove(&request)
            .context("This request was already resolved")?;
        sender
            .try_send(allow)
            .map_err(|_| anyhow::anyhow!("The agent withdrew this request"))
    }

    pub fn stop(&self) {
        self.stop.close();
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.stop();
    }
}

impl State {
    fn can_resume(&self) -> bool {
        self.archive.session.imported.is_some() || self.archive.can_resume()
    }

    fn persist(&self) -> Result<()> {
        persist(&self.path, &self.archive)
    }

    fn replace(&mut self, next: Archive) -> Result<()> {
        persist(&self.path, &next)?;
        self.archive = next;
        Ok(())
    }

    fn snapshot(&self) -> Chat {
        let recent = crate::chat_history::recent(&self.archive.messages);
        Chat {
            ready: self.thread.is_some() && !self.ended,
            working: self.inflight.is_some() || self.answer.is_some(),
            disconnected: self.ended,
            can_resume: self.ended && self.can_resume(),
            can_save_copied_images: !self.archive.imported_images.is_empty(),
            messages: recent.messages,
            earlier: recent.earlier,
            pending: self
                .pending
                .values()
                .map(|(request, _)| request.clone())
                .collect(),
            draft: self.archive.draft.clone(),
            queued: self.archive.queue.clone(),
            delivered_replies: self.archive.delivered_replies.clone(),
            notice: self.notice.clone(),
            usage: Usage {
                context: self.archive.context_usage.clone(),
                ..Usage::default()
            },
            yolo: Default::default(),
            can_interrupt: false,
        }
    }

    fn begin(&mut self) -> Result<Option<QueuedMessage>> {
        let mut next = self.archive.clone();
        let Some(reply) = next
            .queue
            .iter_mut()
            .find(|reply| reply.state == Delivery::Queued)
        else {
            return Ok(None);
        };
        reply.state = Delivery::Sending;
        let reply = reply.clone();
        self.replace(next)?;
        self.inflight = Some(reply.id);
        self.truncated_answer = false;
        Ok(Some(reply))
    }

    fn acknowledge(&mut self) {
        let Some(id) = self.inflight.take() else {
            return;
        };
        let Some(index) = self.archive.queue.iter().position(|reply| reply.id == id) else {
            return;
        };
        let reply = self.archive.queue.remove(index);
        let message = format!("acp-{id}");
        if let Some(origin) = reply.paired_reply {
            DeliveredReply::record(&mut self.archive.delivered_replies, origin, message.clone());
        }
        self.answer = Some(format!("acp-{id}-answer"));
        self.push(ChatMessage {
            id: message,
            user: true,
            text: reply.text,
            images: Vec::new(),
        });
    }

    fn push(&mut self, message: ChatMessage) {
        let preserved = self
            .archive
            .copied_messages
            .min(self.archive.messages.len());
        if self.archive.messages.len() >= preserved + 64 {
            self.archive.messages.remove(preserved);
        }
        self.archive.messages.push(message);
    }

    fn append(&mut self, text: &str) -> Result<()> {
        self.acknowledge();
        let Some(id) = &self.answer else {
            return Ok(());
        };
        let limit = if self.archive.session.background_job.is_some() {
            24_000
        } else {
            4_000
        };
        let text: String = text
            .chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .take(limit + 1)
            .collect();
        if let Some(last) = self.archive.messages.last_mut().filter(|row| row.id == *id) {
            let remaining = limit.saturating_sub(last.text.len());
            self.truncated_answer |= text.len() > remaining;
            last.text
                .push_str(&text[..text.floor_char_boundary(remaining)]);
        } else {
            self.truncated_answer |= text.len() > limit;
            self.push(ChatMessage {
                id: id.clone(),
                text: text[..text.floor_char_boundary(limit)].into(),
                user: false,
                images: Vec::new(),
            });
        }
        self.persist()
    }

    fn update_usage(&mut self, update: UsageUpdate) -> Result<()> {
        let cost = update
            .cost
            .filter(|cost| {
                cost.amount.is_finite()
                    && cost.amount >= 0.0
                    && (1..=16).contains(&cost.currency.len())
                    && cost.currency.bytes().all(|c| c.is_ascii_alphanumeric())
            })
            .map(|cost| SessionCost {
                amount: cost.amount,
                currency: cost.currency,
            });
        let reading = ContextUsage {
            used: update.used,
            capacity: update.size,
            cost,
        };
        if self.archive.context_usage.as_ref() != Some(&reading) {
            self.archive.context_usage = Some(reading);
            self.persist()?;
        }
        Ok(())
    }

    fn complete(&mut self, reason: &StopReason) -> Result<()> {
        self.acknowledge();
        self.answer = None;
        if self.archive.session.background_job.is_some() {
            self.job_outcome = Some(match reason {
                StopReason::EndTurn if !self.truncated_answer => JobState::Finished,
                StopReason::Cancelled => JobState::Interrupted,
                _ => {
                    self.notice = Some(
                        if self.truncated_answer {
                            "The agent’s report exceeded 24 KB."
                        } else {
                            "The agent stopped before finishing its report."
                        }
                        .into(),
                    );
                    JobState::Failed
                }
            });
        }
        self.persist()
    }
}

fn persist(path: &Path, archive: &Archive) -> Result<()> {
    let directory = path.parent().context("Missing ACP session directory")?;
    let file = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(file.as_file(), archive)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn base_archive(root: &Path, id: u64) -> Result<Archive> {
    let directory = if id >= import::IMPORTED_SESSION {
        import::DIRECTORY
    } else {
        "acp-conversations"
    };
    let path = root.join(directory).join(format!("{id}.json"));
    read_archive(&path, id)
}

fn read_archive(path: &Path, id: u64) -> Result<Archive> {
    let archive: Archive = serde_json::from_reader(fs::File::open(path)?)?;
    ensure!(
        archive.session.id == id && (archive.session.acp || archive.session.imported.is_some()),
        "This conversation record is invalid"
    );
    Ok(archive)
}

fn archive(root: &Path, id: u64) -> Result<Archive> {
    let mut archive = base_archive(root, id)?;
    let copied =
        legacy_claude::Prepared::read(root, &archive.session).is_ok_and(|record| record.is_some());
    if archive
        .session
        .imported
        .as_ref()
        .is_some_and(|source| source.provider == Provider::Claude)
    {
        let copied_messages = archive.messages.len();
        let path = legacy_claude::checkpoint(root, id);
        if path.try_exists()? {
            let latest = read_archive(&path, id)?;
            ensure!(
                latest.session.imported == archive.session.imported,
                "This checkpoint belongs to another conversation"
            );
            archive = latest;
        }
        archive.session.acp |= copied;
        archive.copied_messages = copied_messages;
    }
    archive.session.ended = true;
    archive.session.can_resume = copied || archive.can_resume();
    for reply in &mut archive.queue {
        reply.state = Delivery::Unconfirmed;
    }
    Ok(archive)
}

pub fn saved(root: &Path) -> Result<Vec<Session>> {
    saved_in(root, &["acp-conversations", import::DIRECTORY])
}

pub fn can_resume(root: &Path, id: u64) -> bool {
    archive(root, id).is_ok_and(|archive| archive.session.can_resume)
}

pub fn copied_sessions(root: &Path) -> Result<Vec<Session>> {
    saved_in(root, &[import::DIRECTORY])
}

#[cfg(feature = "reach-setup")]
pub(crate) fn paired_conversation_material(
    root: &Path,
    id: u64,
    active: Option<&Agent>,
) -> Result<Vec<u8>> {
    let material = |resume: &ResumeRecord| {
        serde_json::to_vec(&(
            resume.binding.provider,
            &resume.binding.id,
            resume.thread.0.as_ref(),
        ))
    };
    if let Some(active) = active {
        let state = active.state.lock().unwrap();
        let resume = state
            .archive
            .resume
            .as_ref()
            .context("This adapter has no saved provider thread")?;
        ensure!(
            state.thread.as_ref() == Some(&resume.thread),
            "The active ACP thread changed"
        );
        return Ok(material(resume)?);
    }
    let saved = base_archive(root, id)?;
    Ok(material(
        saved
            .resume
            .as_ref()
            .context("This adapter has no saved provider thread")?,
    )?)
}

fn saved_in(root: &Path, directories: &[&str]) -> Result<Vec<Session>> {
    let mut sessions = Vec::new();
    for &directory in directories {
        let files = match fs::read_dir(root.join(directory)) {
            Ok(files) => files,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        for file in files {
            let file = file?;
            let path = file.path();
            if file.file_type()?.is_file()
                && path
                    .extension()
                    .is_some_and(|extension| extension == "json")
                && let Some(id) = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.parse().ok())
                && (id >= import::IMPORTED_SESSION) == (directory == import::DIRECTORY)
            {
                sessions.push(archive(root, id)?.session);
            }
        }
    }
    Ok(sessions)
}

pub fn saved_chat(root: &Path, id: u64) -> Result<Chat> {
    let saved = archive(root, id)?;
    let recent = crate::chat_history::recent(&saved.messages);
    Ok(Chat {
        ready: false,
        working: false,
        disconnected: true,
        can_resume: saved.session.can_resume,
        can_save_copied_images: !saved.imported_images.is_empty(),
        messages: recent.messages,
        earlier: recent.earlier,
        pending: Vec::new(),
        notice: Some(
            if is_hermes_archive(&saved.session) {
                HERMES_ARCHIVE_NOTICE
            } else if saved.session.imported.is_some() {
                "Imported conversation. Unconfirmed messages are retained for review."
            } else {
                "This ACP conversation is saved."
            }
            .into(),
        ),
        draft: saved.draft,
        queued: saved.queue,
        delivered_replies: saved.delivered_replies,
        usage: Usage {
            context: saved.context_usage,
            ..Usage::default()
        },
        yolo: Default::default(),
        can_interrupt: false,
    })
}

fn is_hermes_archive(session: &Session) -> bool {
    session
        .imported
        .as_ref()
        .is_some_and(|source| source.provider == Provider::Hermes)
}

pub fn earlier_saved_chat(root: &Path, id: u64, before: &str) -> Result<togle_session::ChatPage> {
    crate::chat_history::before(&archive(root, id)?.messages, before)
}

pub(crate) struct CopiedCodex {
    pub session: Session,
    pub draft: Draft,
    pub queue: Vec<QueuedMessage>,
    pub images: BTreeMap<u64, PathBuf>,
    pub next_image: u64,
}

pub(crate) fn copied_codex(root: &Path, id: u64) -> Result<CopiedCodex> {
    let saved = archive(root, id)?;
    ensure!(
        saved
            .session
            .imported
            .as_ref()
            .is_some_and(|source| { source.provider == togle_session::Provider::Codex }),
        "Choose an imported Codex conversation"
    );
    let images = saved
        .draft
        .images
        .iter()
        .chain(saved.queue.iter().flat_map(|message| &message.images))
        .map(|image| {
            let name = saved
                .imported_images
                .get(&image.id)
                .context("A copied draft or pending image is missing")?;
            Ok((image.id, import::copied_image_path(root, name)?))
        })
        .collect::<Result<_>>()?;
    Ok(CopiedCodex {
        session: saved.session,
        draft: saved.draft,
        queue: saved.queue,
        images,
        next_image: saved
            .imported_images
            .keys()
            .copied()
            .max()
            .unwrap_or_default(),
    })
}

pub(crate) fn copied_messages(root: &Path, id: u64) -> Result<Vec<ChatMessage>> {
    Ok(archive(root, id)?.messages)
}

async fn run(
    connector: acp::AcpAgent,
    folder: PathBuf,
    profile: Option<ProfileLaunch>,
    legacy: Option<legacy_claude::Launch>,
    state: Arc<Mutex<State>>,
    work: async_channel::Receiver<()>,
    stop: async_channel::Receiver<()>,
) -> Result<()> {
    let updates = state.clone();
    let approvals = state.clone();
    let connected = acp::Client
        .v1()
        .on_receive_notification(
            async move |note: SessionNotification, _| {
                let mut state = updates.lock().unwrap();
                if let Some(replay) = &mut state.replay {
                    replay.observe(&note);
                }
                if state.thread.as_ref() == Some(&note.session_id) {
                    match note.update {
                        SessionUpdate::AgentMessageChunk(chunk) => {
                            if let ContentBlock::Text(text) = chunk.content {
                                state
                                    .append(&text.text)
                                    .map_err(|_| Error::internal_error())?;
                            }
                        }
                        SessionUpdate::UsageUpdate(update) => {
                            state
                                .update_usage(update)
                                .map_err(|_| Error::internal_error())?;
                        }
                        _ => {}
                    }
                }
                Ok(())
            },
            acp::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _| {
                let (id, decision) = review(&approvals, &request);
                let outcome = if let Some(decision) = decision {
                    let allow = decision.recv().await.unwrap_or(false);
                    approvals.lock().unwrap().pending.remove(&id);
                    let kind = if allow {
                        PermissionOptionKind::AllowOnce
                    } else {
                        PermissionOptionKind::RejectOnce
                    };
                    request
                        .options
                        .iter()
                        .find(|option| option.kind == kind)
                        .map(|option| {
                            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                                option.option_id.clone(),
                            ))
                        })
                        .unwrap_or(RequestPermissionOutcome::Cancelled)
                } else {
                    RequestPermissionOutcome::Cancelled
                };
                responder.respond(RequestPermissionResponse::new(outcome))
            },
            acp::on_receive_request!(),
        )
        .connect_with(
            connector,
            |connection: ConnectionTo<acp::Agent>| async move {
                let lifetime = async {
                    let initialize = initialize(
                        &connection,
                        &folder,
                        profile.as_ref(),
                        legacy.as_ref(),
                        &state,
                    );
                    let thread = futures_lite::future::race(initialize, async {
                        async_io::Timer::after(std::time::Duration::from_secs(20)).await;
                        Err(Error::internal_error())
                    })
                    .await?;
                    loop {
                        let reply = state
                            .lock()
                            .unwrap()
                            .begin()
                            .map_err(|_| Error::internal_error())?;
                        if let Some(reply) = reply {
                            if let Some(legacy) = &legacy {
                                legacy
                                    .verify_account()
                                    .map_err(|error| setup_error(&state, error.to_string()))?;
                            }
                            let response = connection
                                .send_request(PromptRequest::new(
                                    thread.clone(),
                                    vec![ContentBlock::Text(TextContent::new(reply.text))],
                                ))
                                .block_task()
                                .await?;
                            let mut state = state.lock().unwrap();
                            state
                                .complete(&response.stop_reason)
                                .map_err(|_| Error::internal_error())?;
                        } else if work.recv().await.is_err() {
                            return Ok(());
                        }
                    }
                };
                futures_lite::future::race(lifetime, async {
                    let _ = stop.recv().await;
                    Ok(())
                })
                .await
            },
        );
    connected.await?;
    Ok(())
}

async fn initialize(
    connection: &ConnectionTo<acp::Agent>,
    folder: &Path,
    profile: Option<&ProfileLaunch>,
    legacy: Option<&legacy_claude::Launch>,
    state: &Mutex<State>,
) -> std::result::Result<SessionId, Error> {
    let init = connection
        .send_request(InitializeRequest::new(acp::schema::ProtocolVersion::V1))
        .block_task()
        .await?;
    if init.protocol_version != acp::schema::ProtocolVersion::V1 {
        return Err(Error::internal_error());
    }
    let can_load = init.agent_capabilities.load_session;
    let can_resume = init
        .agent_capabilities
        .session_capabilities
        .resume
        .is_some();
    let saved = state.lock().unwrap().archive.resume.clone();
    let thread = if let Some(legacy) = legacy {
        reopen_copied_claude(connection, legacy, can_load, can_resume, state).await?
    } else if let Some(saved) = saved {
        saved
            .check(folder)
            .map_err(|error| setup_error(state, error.to_string()))?;
        // Hermes session/resume can create a new thread when its lookup misses.
        let hermes = saved.binding.provider == Provider::Hermes;
        let result = if can_resume && !hermes {
            connection
                .send_request(ResumeSessionRequest::new(saved.thread.clone(), folder))
                .block_task()
                .await
                .map(|_| ())
        } else if can_load {
            connection
                .send_request(LoadSessionRequest::new(saved.thread.clone(), folder))
                .block_task()
                .await
                .and_then(|reply| {
                    // The ACP decoder accepts an empty response. Hermes must identify the
                    // loaded thread before it is safe to route a prompt to it.
                    let confirmed = reply
                        .meta
                        .as_ref()
                        .and_then(|meta| meta.get("hermes"))
                        .and_then(|hermes| hermes.pointer("/sessionProvenance/acpSessionId"))
                        .and_then(serde_json::Value::as_str);
                    if hermes && confirmed != Some(saved.thread.0.as_ref()) {
                        return Err(Error::internal_error().into());
                    }
                    Ok(())
                })
        } else {
            return Err(setup_error(
                state,
                "This adapter version cannot continue a saved conversation.".into(),
            ));
        };
        result.map_err(|_| {
            setup_error(
                state,
                "The adapter could not reopen the original conversation.".into(),
            )
        })?;
        saved
            .check(folder)
            .map_err(|error| setup_error(state, error.to_string()))?;
        saved.thread
    } else {
        let thread = connection
            .send_request(NewSessionRequest::new(folder))
            .block_task()
            .await?
            .session_id;
        if (1..=256).contains(&thread.0.len())
            && !thread.0.chars().any(char::is_control)
            && let Some(profile) = profile
            && (can_load || can_resume && profile.provider != Provider::Hermes)
            && profile.background_job.is_none()
            && let Ok(binding) =
                profile::Binding::record(profile.provider, &profile.id, &profile.home)
            && let Ok(folder) = folder.canonicalize()
        {
            let mut state = state.lock().unwrap();
            state.archive.resume = Some(ResumeRecord {
                thread: thread.clone(),
                folder,
                binding,
            });
            state.persist().map_err(|_| Error::internal_error())?;
        }
        thread
    };
    // Replay is ignored while the thread is unset. The host already has the saved Chat and queue.
    state.lock().unwrap().thread = Some(thread.clone());
    Ok(thread)
}

async fn reopen_copied_claude(
    connection: &ConnectionTo<acp::Agent>,
    legacy: &legacy_claude::Launch,
    can_load: bool,
    can_resume: bool,
    state: &Mutex<State>,
) -> std::result::Result<SessionId, Error> {
    // Use the same canonical project directory that selected the transcript's profile bucket.
    let folder = legacy
        .copy
        .provider_folder()
        .map_err(|error| setup_error(state, error.to_string()))?;
    let thread = SessionId::new(legacy.copy.thread.clone());
    let loaded = state.lock().unwrap().archive.legacy_loaded;
    let result = if loaded && can_resume {
        connection
            .send_request(ResumeSessionRequest::new(thread.clone(), &folder))
            .block_task()
            .await
            .map(|_| ())
    } else if can_load {
        state.lock().unwrap().replay = Some(ReplayWitness {
            thread: thread.clone(),
            text: legacy.copy.witness.clone(),
            tail: String::new(),
            matched: false,
        });
        connection
            .send_request(LoadSessionRequest::new(thread.clone(), &folder))
            .block_task()
            .await
            .map(|_| ())
    } else {
        return Err(setup_error(
            state,
            "This Claude Code adapter cannot load a copied conversation.".into(),
        ));
    };
    result.map_err(|_| {
        setup_error(
            state,
            "Claude Code could not reopen the copied conversation.".into(),
        )
    })?;
    let mut current = state.lock().unwrap();
    if current
        .replay
        .take()
        .is_some_and(|witness| !witness.matched)
    {
        current.notice =
            Some("Claude Code did not replay the copied conversation. Chat is still saved.".into());
        return Err(Error::internal_error());
    }
    drop(current);
    legacy
        .verify_account()
        .map_err(|error| setup_error(state, error.to_string()))?;
    let mut current = state.lock().unwrap();
    let mut checkpoint = current.archive.clone();
    checkpoint.legacy_loaded = true;
    current
        .replace(checkpoint)
        .map_err(|_| Error::internal_error())?;
    Ok(thread)
}

fn setup_error(state: &Mutex<State>, notice: String) -> Error {
    state.lock().unwrap().notice = Some(notice);
    Error::internal_error()
}

fn review(
    state: &Mutex<State>,
    request: &RequestPermissionRequest,
) -> (u64, Option<async_channel::Receiver<bool>>) {
    let mut state = state.lock().unwrap();
    let Some(details) = request.tool_call.fields.raw_input.as_ref() else {
        return (0, None);
    };
    let Some(command) = details["command"]
        .as_str()
        .filter(|text| !text.trim().is_empty() && text.len() <= 2400)
    else {
        return (0, None);
    };
    let Some(folder) = details["cwd"].as_str().filter(|path| {
        Path::new(path).canonicalize().is_ok_and(|path| {
            state
                .archive
                .session
                .folder
                .canonicalize()
                .is_ok_and(|root| path.starts_with(root))
        })
    }) else {
        return (0, None);
    };
    if state.thread.as_ref() != Some(&request.session_id)
        || state.pending.len() >= 16
        || request
            .options
            .iter()
            .all(|option| option.kind != PermissionOptionKind::AllowOnce)
    {
        return (0, None);
    }
    let Some(id) = state.archive.next_review.checked_add(1) else {
        return (0, None);
    };
    state.archive.next_review = id;
    if state.persist().is_err() {
        return (0, None);
    }
    let (send, receive) = async_channel::bounded(1);
    state.pending.insert(
        id,
        (
            ChatRequest {
                id,
                prompt: Prompt::Command {
                    command: command.to_owned(),
                    folder: folder.to_owned(),
                    approve: true,
                    deny: true,
                },
            },
            send,
        ),
    );
    (id, Some(receive))
}
