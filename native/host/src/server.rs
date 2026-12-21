use crate::{
    codex::{Codex, Profiles},
    endpoint, local,
    process::Process,
    services::Check,
    workspace::Workspace,
};
use anyhow::{Context, Result};
use interprocess::local_socket::{
    Listener, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use togle_session::{
    Action, Attention, AttentionId, INPUT_BYTES, JobRun, JobState, MeetingSource, MeetingSourceId,
    Provider, Reply, Request, VERSION, read_frame, write_frame,
};

const MAX_SESSIONS: usize = 24;
const MAX_CLIENTS: usize = 32;
const MAX_SPLITS: usize = 5;
const ACP_SESSION_BASE: u64 = 1 << 50;

pub(crate) struct SessionState {
    pub(crate) process: Process,
    pub(crate) owner: Option<u64>,
    next_input: u64,
}

struct JobDispatch {
    job: u64,
    run: JobRun,
    prompt: Option<String>,
    automatic: bool,
    ready_by: Instant,
    persist: bool,
    check: Option<Check>,
    meeting: Option<u64>,
}

struct MeetingQuestion {
    owner: u64,
    meeting: u64,
    text: String,
    connection: String,
}

#[cfg(feature = "reach-setup")]
struct RemoteMeetingQuestion {
    device: String,
    membership: u64,
    meeting: u64,
    folder: PathBuf,
    ticket: u64,
    expires: Instant,
}

#[cfg(feature = "reach-setup")]
struct RemoteMeetingReceipt {
    question: RemoteMeetingQuestion,
    error: Option<String>,
}

#[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
struct RemoteCaptionSession {
    id: u64,
    meeting: u64,
    device: String,
    membership: u64,
    connection: String,
    worker: crate::paired_captions::PairedCaptions,
}

#[cfg(feature = "reach-setup")]
const REMOTE_MEETING_CLIENT: u64 = 0;

struct Host {
    workspace: Workspace,
    update_gate: Option<PathBuf>,
    recovery_pending: bool,
    geni: crate::geni::Geni,
    meeting_questions: BTreeMap<u64, MeetingQuestion>,
    #[cfg(feature = "reach-setup")]
    reach_setup: crate::reach_setup::Setup,
    #[cfg(feature = "reach-setup")]
    device_control: crate::reach_setup::Control,
    #[cfg(feature = "reach-setup")]
    device_terminals: crate::reach_setup::Terminals,
    #[cfg(feature = "reach-setup")]
    remote_signins: BTreeMap<PathBuf, crate::codex::device_login::Login>,
    #[cfg(feature = "reach-setup")]
    remote_meeting: Option<RemoteMeetingQuestion>,
    #[cfg(feature = "reach-setup")]
    remote_meeting_receipts: BTreeMap<u64, RemoteMeetingReceipt>,
    #[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
    remote_captions: Option<RemoteCaptionSession>,
    #[cfg(feature = "voice")]
    voice: crate::voice::Voice,
    #[cfg(feature = "agent-install")]
    installer: crate::install::Installer,
    jobs: BTreeMap<u64, JobDispatch>,
    read_attention: BTreeSet<AttentionId>,
    sessions: BTreeMap<u64, SessionState>,
    saved: Vec<togle_session::Session>,
    codex: BTreeMap<u64, Codex>,
    acp: BTreeMap<u64, crate::acp::Agent>,
    profiles: Profiles,
    sign_ins: BTreeMap<PathBuf, u64>,
    next_session: u64,
    next_acp: u64,
    next_client: u64,
    connected: usize,
    shutting_down: bool,
}

impl Host {
    fn new(mut workspace: Workspace, root: PathBuf) -> Result<Self> {
        let (next_session, mut saved) = crate::codex::saved_sessions()?;
        let mut next_acp = ACP_SESSION_BASE;
        for session in crate::acp::saved(&root)? {
            if session.acp {
                next_acp = next_acp.max(session.id);
            }
            if !saved.iter().any(|existing| existing.id == session.id) {
                saved.push(session);
            }
        }
        let update_gate = std::env::var_os("TOGLE_NATIVE_UPDATE_GATE").map(PathBuf::from);
        let recovery_pending = gate_closed(update_gate.as_deref());
        if recovery_pending {
            let library = std::env::var_os("TOGLE_GHOSTTY_VT")
                .map(PathBuf::from)
                .context("The staged host needs its Ghostty library")?;
            crate::renderer::check_library(&library)?;
        } else {
            workspace.recover()?;
        }
        Ok(Self {
            workspace,
            #[cfg(feature = "reach-setup")]
            reach_setup: crate::reach_setup::Setup::new(root.clone()),
            #[cfg(feature = "reach-setup")]
            device_control: crate::reach_setup::Control::default(),
            #[cfg(feature = "reach-setup")]
            device_terminals: crate::reach_setup::Terminals::default(),
            #[cfg(feature = "reach-setup")]
            remote_signins: BTreeMap::new(),
            #[cfg(feature = "reach-setup")]
            remote_meeting: None,
            #[cfg(feature = "reach-setup")]
            remote_meeting_receipts: BTreeMap::new(),
            #[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
            remote_captions: None,
            update_gate,
            recovery_pending,
            #[cfg(feature = "voice")]
            voice: crate::voice::Voice::new(root.clone()),
            geni: crate::geni::Geni::new(root),
            meeting_questions: BTreeMap::new(),
            #[cfg(feature = "agent-install")]
            installer: crate::install::Installer::default(),
            jobs: BTreeMap::new(),
            read_attention: BTreeSet::new(),
            sessions: BTreeMap::new(),
            saved,
            codex: BTreeMap::new(),
            acp: BTreeMap::new(),
            profiles: Profiles::default(),
            sign_ins: BTreeMap::new(),
            next_session,
            next_acp,
            next_client: 0,
            connected: 0,
            shutting_down: false,
        })
    }

    fn request(&mut self, client: u64, action: Action) -> Result<Reply> {
        anyhow::ensure!(!self.shutting_down, "Host is stopping");
        let staged = gate_closed(self.update_gate.as_deref());
        anyhow::ensure!(
            !staged || matches!(action, Action::HostInfo | Action::List | Action::Shutdown),
            "Native Dev is checking an update"
        );
        if !staged {
            self.recover_workspace()?;
        }
        match action {
            Action::HostInfo => Ok(Reply::HostInfo {
                revision: std::env::var("TOGLE_NATIVE_HOST_REVISION")
                    .unwrap_or_else(|_| "local".into()),
                protocol: VERSION,
                store: crate::workspace::FORMAT,
                staged,
            }),
            Action::DeviceSetup => self.device_setup(),
            Action::DeviceRecoveryKey => {
                #[cfg(feature = "reach-setup")]
                {
                    Ok(Reply::DeviceRecoveryKey(self.reach_setup.recovery_key()?))
                }
                #[cfg(not(feature = "reach-setup"))]
                anyhow::bail!("Device connections are unavailable")
            }
            Action::ManageDevices { request } => {
                #[cfg(feature = "reach-setup")]
                {
                    self.reach_setup.manage(request)?;
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = request;
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            Action::SetDeviceProjectTasks { device, enabled } => {
                #[cfg(feature = "reach-setup")]
                {
                    self.reach_setup.set_project(
                        &device,
                        togle_session::WorkspaceView::Tasks,
                        enabled,
                    )?;
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, enabled);
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            Action::StartDeviceRead {
                device,
                task,
                include_setup,
            } => {
                #[cfg(feature = "reach-setup")]
                {
                    Ok(Reply::DeviceReadTicket(self.reach_setup.reads.start(
                        client,
                        device,
                        task,
                        include_setup,
                    )?))
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, task, include_setup);
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            Action::SetDeviceWorkspace {
                device,
                view,
                enabled,
            } => {
                #[cfg(feature = "reach-setup")]
                {
                    self.reach_setup.set_project(&device, view, enabled)?;
                    if view == togle_session::WorkspaceView::Calendar
                        && !enabled
                        && self
                            .remote_meeting
                            .as_ref()
                            .is_some_and(|question| question.device == device)
                    {
                        self.cancel_remote_meeting();
                    }
                    #[cfg(feature = "voice-transcription")]
                    if view == togle_session::WorkspaceView::Calendar
                        && !enabled
                        && self
                            .remote_captions
                            .as_ref()
                            .is_some_and(|capture| capture.device == device)
                    {
                        self.remote_captions = None;
                    }
                    if view == togle_session::WorkspaceView::AgentSetup && !enabled {
                        for login in self
                            .remote_signins
                            .values_mut()
                            .filter(|login| login.owner == device)
                        {
                            login.cancel();
                        }
                    }
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, view, enabled);
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            Action::DeviceRead { ticket } => {
                #[cfg(feature = "reach-setup")]
                {
                    self.reach_setup.reads.result(client, ticket)
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = ticket;
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            Action::StartDeviceAgentRequest { device, request } => {
                #[cfg(feature = "reach-setup")]
                {
                    Ok(Reply::DeviceReadTicket(
                        self.reach_setup.reads.agent(client, device, request)?,
                    ))
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, request);
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            action @ (Action::SetDeviceChat { .. }
            | Action::SetDeviceTerminal { .. }
            | Action::SetDeviceYolo { .. }) => self.set_device_control(action),
            action @ (Action::SendDeviceCode { .. }
            | Action::VerifyDeviceCode { .. }
            | Action::JoinDeviceGroup { .. }
            | Action::CreateDeviceGroup { .. }
            | Action::RecoverDeviceGroup { .. }) => self.start_device_setup(action),
            Action::GeniConnection => Ok(Reply::GeniConnection(self.geni.connection()?)),
            Action::UseGeniProfile { profile } => {
                Ok(Reply::GeniConnection(self.geni.use_profile(profile)?))
            }
            Action::SaveGeniConnection { model, key } => {
                Ok(Reply::GeniConnection(self.geni.save(model, key)?))
            }
            Action::AskGeni {
                mut messages,
                context,
            } => {
                if let Some(expected) = context {
                    anyhow::ensure!(
                        self.geni.connection()?.context.as_ref() == Some(&expected),
                        "The Geni connection changed. Open Ask Geni again to continue."
                    );
                } else if messages.len() > 1 {
                    messages.drain(..messages.len() - 1);
                }
                Ok(Reply::GeniTicket(self.geni.ask(
                    client,
                    messages,
                    false,
                    &mut self.profiles,
                )?))
            }
            Action::GeniAnswer { ticket } => self.geni_answer(client, ticket),
            Action::Attention => Ok(Reply::Attention(self.attention())),
            Action::ReadAttention { ids } => {
                anyhow::ensure!(ids.len() <= MAX_SESSIONS * 16, "Too many notices");
                let active: BTreeSet<_> =
                    self.attention().into_iter().map(|item| item.id).collect();
                self.read_attention
                    .extend(ids.into_iter().filter(|id| active.contains(id)));
                Ok(Reply::Ok)
            }
            Action::Tasks => Ok(Reply::Tasks(self.workspace.tasks())),
            Action::ImportMarkdownTasks { source, apply } => {
                self.workspace.import_markdown_tasks(&source, apply)
            }
            Action::SaveTask {
                id,
                version,
                title,
                notes,
                done,
            } => Ok(Reply::Task(
                self.workspace.save_task(id, version, title, notes, done)?,
            )),
            Action::LinkTaskSession {
                task,
                version,
                links_version,
                session,
                linked,
            } => {
                if linked {
                    let sessions = self.list_sessions();
                    let selected = sessions
                        .iter()
                        .find(|item| {
                            item.id == session && item.background_job.is_none() && item.has_chat()
                        })
                        .context("Choose a saved agent session")?;
                    if selected.acp || selected.imported.is_some() {
                        crate::acp::saved_chat(&crate::codex::dev_home()?, session)?;
                    } else {
                        crate::codex::saved_chat(session)
                            .context("Wait until this conversation has been saved")?;
                    }
                }
                Ok(Reply::Task(self.workspace.link_session(
                    task,
                    version,
                    links_version,
                    session,
                    linked,
                )?))
            }
            Action::ScheduledJobs => Ok(Reply::ScheduledJobs(
                self.workspace.scheduled_jobs(crate::workspace::now()),
            )),
            Action::ServiceReports { job } => {
                Ok(Reply::ServiceReports(self.workspace.service_report(job)))
            }
            Action::Meetings => Ok(Reply::Meetings(self.workspace.meetings())),
            Action::Meeting { id } => Ok(Reply::Meeting(self.workspace.meeting(id)?)),
            action @ (Action::MeetingAudio { id }
            | Action::StartMeetingCapture { id, .. }
            | Action::PauseMeetingCapture { id, .. }
            | Action::StopMeetingCapture { id }
            | Action::TranscribeMeetingClip { id, .. }
            | Action::PlayMeetingClip { id, .. }
            | Action::StopMeetingPlayback { id }) => {
                self.workspace.meeting(id)?;
                self.meeting_audio(client, id, action)
            }
            Action::AskMeetingGeni {
                id,
                text,
                include_sources,
                transcript,
                live_transcript,
            } => {
                anyhow::ensure!(
                    !self
                        .meeting_questions
                        .values()
                        .any(|question| question.meeting == id),
                    "Geni is already answering in this meeting"
                );
                if include_sources || transcript.is_some() || live_transcript {
                    self.workspace.keep_meeting_chat_private(id)?;
                }
                let connection = self.geni.meeting_context()?;
                let mut messages = self.workspace.meeting_question(
                    id,
                    text.clone(),
                    include_sources,
                    &connection,
                )?;
                self.include_transcript(id, transcript, &mut messages)?;
                if live_transcript {
                    self.include_live_transcript(id, &mut messages)?;
                }
                let ticket = self.geni.ask(client, messages, true, &mut self.profiles)?;
                self.meeting_questions.insert(
                    ticket,
                    MeetingQuestion {
                        owner: client,
                        meeting: id,
                        text,
                        connection,
                    },
                );
                Ok(Reply::GeniTicket(ticket))
            }
            Action::SaveMeeting {
                id,
                version,
                title,
                starts_at,
                calendar,
            } => {
                let meeting = self
                    .workspace
                    .save_meeting(id, version, title, starts_at, calendar)?;
                #[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
                if !meeting.device_captions
                    && self
                        .remote_captions
                        .as_ref()
                        .is_some_and(|capture| capture.meeting == meeting.id)
                {
                    self.remote_captions = None;
                }
                Ok(Reply::Meeting(meeting))
            }
            Action::MeetingSources => Ok(Reply::MeetingSources(
                self.meeting_sources()
                    .into_values()
                    .map(|(source, _)| source)
                    .collect(),
            )),
            Action::SetMeetingSources {
                id,
                version,
                sources,
            } => {
                let available = self.meeting_sources();
                let sources = sources
                    .into_iter()
                    .map(|id| {
                        available
                            .get(&id)
                            .cloned()
                            .context("A selected meeting source is unavailable")
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Reply::Meeting(
                    self.workspace.set_meeting_sources(id, version, sources)?,
                ))
            }
            Action::PrepareMeeting {
                id,
                version,
                profile,
                folder,
            } => {
                local::scheduled_profile(&profile)?;
                let job = self
                    .workspace
                    .prepare_meeting(id, version, profile, folder)?;
                Ok(Reply::JobRun(self.dispatch_job(
                    job.id,
                    job.version,
                    crate::workspace::now(),
                    false,
                    None,
                )?))
            }
            Action::ShareMeetingPreparation { id, version, share } => Ok(Reply::Meeting(
                self.workspace.share_preparation(id, version, share)?,
            )),
            Action::ShareMeetingChat { id, version, share } => {
                anyhow::ensure!(
                    !share
                        || !self
                            .meeting_questions
                            .values()
                            .any(|question| question.meeting == id),
                    "Wait for Geni’s answer before sharing this conversation"
                );
                let meeting = self.workspace.share_meeting_chat(id, version, share)?;
                #[cfg(feature = "reach-setup")]
                if !share
                    && self
                        .remote_meeting
                        .as_ref()
                        .is_some_and(|question| question.meeting == id)
                {
                    self.cancel_remote_meeting();
                }
                #[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
                if !share
                    && self
                        .remote_captions
                        .as_ref()
                        .is_some_and(|capture| capture.meeting == id)
                {
                    self.remote_captions = None;
                }
                Ok(Reply::Meeting(meeting))
            }
            Action::AllowDeviceCaptions { id, version, allow } => {
                #[cfg(not(all(feature = "voice-transcription", feature = "reach-setup")))]
                anyhow::ensure!(!allow, "Paired captions are unavailable on this host");
                let meeting = self.workspace.allow_device_captions(id, version, allow)?;
                #[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
                if !allow
                    && self
                        .remote_captions
                        .as_ref()
                        .is_some_and(|capture| capture.meeting == id)
                {
                    self.remote_captions = None;
                }
                Ok(Reply::Meeting(meeting))
            }
            Action::AllowDevicePreparation { id, version, allow } => Ok(Reply::Meeting(
                self.workspace
                    .allow_device_preparation(id, version, allow)?,
            )),
            Action::ConnectService {
                service,
                profile,
                folder,
                recurring,
            } => {
                let profile = local::scheduled_profile(&profile)?;
                let now = crate::workspace::now();
                let job = self
                    .workspace
                    .connect_service(profile, service, folder, recurring, now)?;
                let run = self.dispatch_job(job.id, job.version, now, false, None)?;
                Ok(Reply::ServiceConnected { job: job.id, run })
            }
            Action::SaveScheduledJob {
                id,
                version,
                schedule,
            } => {
                anyhow::ensure!(schedule.meeting.is_none(), "Prepare the job from Meetings");
                local::scheduled_profile(&schedule.profile)?;
                Ok(Reply::ScheduledJob(self.workspace.save_job(
                    id,
                    version,
                    schedule,
                    crate::workspace::now(),
                )?))
            }
            Action::SetScheduleEnabled {
                id,
                version,
                enabled,
            } => Ok(Reply::ScheduledJob(self.workspace.enable_job(
                id,
                version,
                enabled,
                crate::workspace::now(),
            )?)),
            Action::RunScheduledJob { id, version } => Ok(Reply::JobRun(self.dispatch_job(
                id,
                version,
                crate::workspace::now(),
                false,
                None,
            )?)),
            Action::LocalSetup => Ok(Reply::LocalSetup(self.local_setup()?)),
            Action::InstallAgent { provider } => {
                #[cfg(feature = "agent-install")]
                {
                    self.installer.start(provider)?;
                    Ok(Reply::Ok)
                }
                #[cfg(not(feature = "agent-install"))]
                {
                    let _ = provider;
                    anyhow::bail!("Agent installation is unavailable on this host")
                }
            }
            Action::SaveProfile { provider, id, name } => {
                let profile = local::save(provider, id, &name)?;
                if provider == Provider::Codex {
                    for codex in self.codex.values_mut() {
                        if codex.session.codex_profile.as_ref() == Some(&profile.id) {
                            codex.session.label =
                                Some(crate::codex::profile_label(&codex.session, &profile.name));
                            let _ = codex.update_session_label();
                        }
                    }
                }
                Ok(Reply::Profile(profile))
            }
            Action::LaunchProfile {
                provider,
                id,
                folder,
            } => self.launch_profile(provider, id, folder),
            Action::LaunchProfileChat {
                provider,
                id,
                folder,
            } => self.launch_profile_chat(provider, id, folder),
            Action::SignInCodex { id, device_code } => {
                let mut args = vec!["login".to_owned()];
                if device_code {
                    args.push("--device-auth".into());
                }
                self.sign_in(Provider::Codex, &id, args)
            }
            Action::SignInProfile { provider, id } => {
                let args: &[&str] = match provider {
                    Provider::Codex => &["login"],
                    Provider::Claude => &["auth", "login"],
                    Provider::Hermes => &["setup"],
                };
                self.sign_in(
                    provider,
                    &id,
                    args.iter().map(|arg| (*arg).to_owned()).collect(),
                )
            }
            Action::StartProjectShell { folder } => {
                let (program, args) = project_shell();
                self.start(program, args, folder, None)
            }
            Action::Start {
                program,
                args,
                folder,
            } => self.start(program, args, folder, None),
            Action::OpenShell { parent } => {
                let folder = if let Some(codex) = self.codex.get(&parent) {
                    codex.thread()?;
                    codex.session.folder.clone()
                } else if let Some(agent) = self.acp.get(&parent) {
                    agent.session.folder.clone()
                } else {
                    let state = self.session(parent)?;
                    anyhow::ensure!(
                        state.process.session.parent.is_none(),
                        "Open a shell from the primary pane"
                    );
                    anyhow::ensure!(!state.process.ended(), "The primary session ended");
                    anyhow::ensure!(
                        !state.process.session.sign_in,
                        "Finish sign-in before opening a project shell"
                    );
                    state.process.session.folder.clone()
                };
                let open = self
                    .sessions
                    .values()
                    .filter(|s| s.process.session.parent == Some(parent) && !s.process.ended())
                    .count();
                anyhow::ensure!(
                    open < MAX_SPLITS,
                    "Close a shell pane before opening another"
                );
                let (program, args) = project_shell();
                self.start(program, args, folder, Some(parent))
            }
            Action::StartCodex {
                program,
                profile,
                folder,
            } => self.start_codex(program, profile, folder, None),
            Action::StartAcp {
                program,
                args,
                folder,
            } => self.start_acp(program, args, folder, None),
            Action::StopAcp { session } => {
                self.acp
                    .get(&session)
                    .context("This ACP session is not running")?
                    .stop();
                Ok(Reply::Ok)
            }
            Action::ResumeAcp { session } => self.resume_acp(session),
            Action::ResumeCodex { session } => self.resume_codex(session),
            Action::CodexChat { session } => {
                Ok(Reply::Chat(if let Some(codex) = self.codex.get(&session) {
                    codex.chat()
                } else if let Some(agent) = self.acp.get(&session) {
                    agent.chat()
                } else if self.saved.iter().any(|item| {
                    item.id == session
                        && (item.acp || item.imported.is_some() && item.codex_profile.is_none())
                }) {
                    crate::acp::saved_chat(&crate::codex::dev_home()?, session)?
                } else {
                    crate::codex::saved_chat(session)?
                }))
            }
            Action::EarlierChat { session, before } => {
                let page = if let Some(codex) = self.codex.get(&session) {
                    codex.earlier(&before)?
                } else if let Some(agent) = self.acp.get(&session) {
                    agent.earlier(&before)?
                } else if self
                    .saved
                    .iter()
                    .any(|item| item.id == session && (item.acp || item.imported.is_some()))
                {
                    crate::acp::earlier_saved_chat(&crate::codex::dev_home()?, session, &before)?
                } else {
                    anyhow::bail!("Open the saved conversation to load its history");
                };
                Ok(Reply::EarlierChat(page))
            }
            Action::CodexSend {
                session,
                text,
                draft_version,
            } => {
                self.ensure_job_idle(session)?;
                if let Some(agent) = self.acp.get(&session) {
                    agent.send(text, draft_version)?;
                } else {
                    self.codex(session)?.send(&text, draft_version)?;
                }
                Ok(Reply::Queued)
            }
            Action::CodexDraft {
                session,
                text,
                version,
            } => {
                let draft = if let Some(agent) = self.acp.get(&session) {
                    agent.draft(text, version)?
                } else {
                    self.codex(session)?.set_draft(text, version)?
                };
                Ok(Reply::Draft(draft))
            }
            action @ (Action::StartDictation { session }
            | Action::FinishDictation { session, .. }
            | Action::Dictation { session }) => self.dictation(client, session, action),
            Action::AddCodexImage {
                session,
                source,
                version,
            } => Ok(Reply::Draft(
                self.codex(session)?.add_image(&source, version)?,
            )),
            Action::SaveCopiedImage {
                session,
                image,
                destination,
            } => {
                crate::acp::save_copied_image(
                    &crate::codex::dev_home()?,
                    session,
                    image,
                    &destination,
                )?;
                Ok(Reply::Ok)
            }
            Action::RemoveCodexImage {
                session,
                image,
                version,
            } => {
                let draft = if let Some(agent) = self.acp.get(&session) {
                    agent.remove_copied_image(image, version)?
                } else {
                    self.codex(session)?.remove_image(image, version)?
                };
                Ok(Reply::Draft(draft))
            }
            Action::RemoveCodexMessage { session, message } => {
                if let Some(agent) = self.acp.get(&session) {
                    agent.remove(message)?;
                } else {
                    self.codex(session)?.remove_queued(message)?;
                }
                Ok(Reply::Ok)
            }
            Action::CodexAnswer {
                session,
                request,
                answers,
            } => {
                self.codex(session)?.answer(request, answers)?;
                Ok(Reply::Queued)
            }
            Action::CodexDecide {
                session,
                request,
                allow,
            } => {
                if let Some(agent) = self.acp.get(&session) {
                    agent.decide(request, allow)?;
                } else {
                    self.codex(session)?.decide(request, allow)?;
                }
                Ok(Reply::Queued)
            }
            Action::SetCodexYolo {
                session,
                enabled,
                version,
            } => {
                self.codex(session)?.set_yolo(enabled, version)?;
                Ok(Reply::Ok)
            }
            Action::CodexInterrupt { session } => {
                self.codex(session)?.interrupt()?;
                Ok(Reply::Queued)
            }
            Action::OpenCodexTerminal { session } => self.open_agent_terminal(session),
            Action::List => Ok(Reply::Sessions(self.list_sessions())),
            Action::Read { session, after } => {
                Ok(Reply::Output(self.session(session)?.process.read(after)?))
            }
            Action::Screen {
                session,
                revision,
                history_rows,
            } => Ok(
                match self
                    .session(session)?
                    .process
                    .screen(revision, history_rows)?
                {
                    Some(screen) => Reply::Screen(screen),
                    None => Reply::ScreenUnavailable,
                },
            ),
            Action::Acquire { session } => {
                self.ensure_job_idle(session)?;
                let state = self.session(session)?;
                anyhow::ensure!(!state.process.ended(), "Session ended");
                anyhow::ensure!(
                    state.owner.is_none() || state.owner == Some(client),
                    "Another client holds input"
                );
                state.owner = Some(client);
                let next_input = state.next_input;
                #[cfg(feature = "reach-setup")]
                self.device_terminals.release_yolo(session);
                Ok(Reply::Acquired { next_input })
            }
            Action::Release { session } => {
                self.writer(session, client)?.owner = None;
                Ok(Reply::Ok)
            }
            Action::Input {
                session,
                sequence,
                bytes,
            } => {
                let state = self.writer(session, client)?;
                anyhow::ensure!(sequence == state.next_input, "Stale or out-of-order input");
                anyhow::ensure!(
                    !bytes.is_empty() && bytes.len() <= INPUT_BYTES,
                    "Invalid terminal input length"
                );
                state.process.send(bytes)?;
                state.next_input += 1;
                Ok(Reply::Queued)
            }
            Action::Resize {
                session,
                cols,
                rows,
            } => {
                anyhow::ensure!(
                    (1..=500).contains(&cols) && (1..=500).contains(&rows),
                    "Invalid terminal dimensions"
                );
                self.writer(session, client)?.process.resize(cols, rows)?;
                Ok(Reply::Ok)
            }
            Action::Stop { session } => {
                let state = self.writer(session, client)?;
                state.process.stop()?;
                state.owner = None;
                #[cfg(feature = "reach-setup")]
                self.device_terminals.release_yolo(session);
                Ok(Reply::Ok)
            }
            Action::Shutdown => {
                #[cfg(feature = "reach-setup")]
                anyhow::ensure!(
                    !self.reach_setup.busy() && !self.reach_setup.inviting(),
                    "Device pairing is still in progress"
                );
                #[cfg(feature = "reach-setup")]
                anyhow::ensure!(
                    !self
                        .remote_signins
                        .values_mut()
                        .any(crate::codex::device_login::Login::active),
                    "Codex sign-in is still in progress"
                );
                #[cfg(feature = "agent-install")]
                anyhow::ensure!(!self.installer.busy(), "An agent installation is running");
                #[cfg(feature = "voice")]
                anyhow::ensure!(!self.voice.busy(), "Meeting audio is still in progress");
                #[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
                anyhow::ensure!(
                    self.remote_captions.is_none(),
                    "Paired meeting audio is still in progress"
                );
                anyhow::ensure!(!self.geni.busy(), "Geni is still answering");
                anyhow::ensure!(
                    self.sessions.values().all(|s| s.process.ended())
                        && self.codex.values().all(|c| !c.busy())
                        && self.acp.values().all(|agent| !agent.busy())
                        && self.jobs.is_empty(),
                    "Host has active sessions"
                );
                self.shutting_down = true;
                self.codex.clear();
                self.acp.clear();
                self.profiles.stop_all();
                Ok(Reply::Ok)
            }
        }
    }

    fn include_transcript(
        &mut self,
        id: u64,
        clip: Option<u64>,
        messages: &mut [togle_session::GeniChatMessage],
    ) -> Result<()> {
        let Some(clip) = clip else {
            return Ok(());
        };
        #[cfg(feature = "voice")]
        {
            let transcript = self.voice.meeting_transcript(id, clip)?;
            let prompt = messages
                .last_mut()
                .context("The meeting question is unavailable")?;
            let room = 8000_usize.saturating_sub(prompt.text.len() + 64).min(3200);
            anyhow::ensure!(
                room >= 64,
                "Shorten the question or reduce the shared context to include the transcript"
            );
            prompt
                .text
                .push_str("\n\nTranscript selected by the user:\n");
            prompt
                .text
                .push_str(&transcript[..transcript.floor_char_boundary(room)]);
            Ok(())
        }
        #[cfg(not(feature = "voice"))]
        {
            let _ = (id, clip, messages);
            anyhow::bail!("Open a Native Dev desktop with voice enabled")
        }
    }

    fn device_setup(&mut self) -> Result<Reply> {
        #[cfg(feature = "reach-setup")]
        let setup = self.reach_setup.status()?;
        #[cfg(not(feature = "reach-setup"))]
        let setup = togle_session::DeviceSetup::default();
        Ok(Reply::DeviceSetup(setup))
    }

    fn list_sessions(&self) -> Vec<togle_session::Session> {
        self.sessions
            .values()
            .filter(|state| {
                !self.codex.contains_key(&state.process.session.id)
                    && !self.acp.contains_key(&state.process.session.id)
                    && !self.saved.iter().any(|session| {
                        session.id == state.process.session.id
                            && (session.acp || session.imported.is_some())
                    })
            })
            .map(|state| {
                let mut session = state.process.session.clone();
                session.ended = state.process.ended();
                session
            })
            .chain(self.codex.values().map(|codex| {
                let mut session = codex.session.clone();
                (session.ended, session.waiting, session.working) = codex.live_status();
                session.can_resume = session.ended && codex.can_resume();
                session
            }))
            .chain(self.acp.values().map(crate::acp::Agent::live))
            .chain(
                self.saved
                    .iter()
                    .filter(|session| {
                        !self.codex.contains_key(&session.id) && !self.acp.contains_key(&session.id)
                    })
                    .cloned(),
            )
            .collect()
    }

    fn set_device_control(&mut self, action: Action) -> Result<Reply> {
        #[cfg(feature = "reach-setup")]
        {
            use crate::reach_setup::Permission;
            let (device, enabled, permission) = match action {
                Action::SetDeviceChat { device, enabled } => (device, enabled, Permission::Chat),
                Action::SetDeviceTerminal { device, enabled } => {
                    (device, enabled, Permission::Terminal)
                }
                Action::SetDeviceYolo { device, enabled } => (device, enabled, Permission::Yolo),
                _ => unreachable!("device control grant"),
            };
            self.reach_setup.set_control(&device, enabled, permission)?;
            self.device_control.clear(&device);
            self.device_terminals.clear(&device);
            self.device_setup()
        }
        #[cfg(not(feature = "reach-setup"))]
        {
            let _ = action;
            anyhow::bail!("This host has no device controls")
        }
    }

    #[cfg(feature = "reach-setup")]
    fn device_request(
        &mut self,
        folder: &Path,
        book: &togle_native_reach::Roster,
        device: &str,
        connection: &str,
        request: serde_json::Value,
    ) -> Result<Vec<serde_json::Value>> {
        if togle_native_reach::check_device_protocol(&request).is_err() {
            return Ok(vec![serde_json::json!({"kind": "native-update-required"})]);
        }
        anyhow::ensure!(
            !self.shutting_down && !gate_closed(self.update_gate.as_deref()),
            "The native host is restarting"
        );
        self.recover_workspace()?;
        let now = crate::reach_setup::now()?;
        let pass = book
            .trusted(device, now)
            .context("Device membership expired")?;
        anyhow::ensure!(
            pass.role != togle_native_reach::DeviceKind::Server,
            "Servers can share sessions with paired clients"
        );
        let context = crate::reach_setup::Peer {
            book,
            pass,
            now,
            connection,
        };
        if request["kind"] == "native-agent-setup" {
            let id = request["n"]
                .as_str()
                .context("Missing agent setup request ID")?;
            let response = self
                .device_agent_request(folder, &context, &request)
                .unwrap_or_else(|error| togle_session::DeviceAgentResult::Error(error.to_string()));
            return Ok(vec![serde_json::json!({
                "kind": "native-agent-setup-report", "n": id, "response": response,
            })]);
        }
        if request["kind"] == "native-meeting-chat" {
            let id = request["n"]
                .as_str()
                .context("Missing meeting request ID")?;
            let response = self
                .device_meeting_request(folder, &context, &request)
                .unwrap_or_else(|error| {
                    togle_session::DeviceMeetingResult::Error(crate::reach_setup::redacted(
                        &error.to_string(),
                        200,
                    ))
                });
            return Ok(vec![serde_json::json!({
                "kind": "native-meeting-chat-report", "n": id, "response": response,
            })]);
        }
        if request["kind"] == "native-meeting-captions" {
            let id = request["n"]
                .as_str()
                .context("Missing caption request ID")?;
            #[cfg(feature = "voice-transcription")]
            let response = self
                .device_captions(folder, &context, &request)
                .unwrap_or_else(|error| {
                    togle_session::DeviceCaptionResult::Error(crate::reach_setup::redacted(
                        &error.to_string(),
                        200,
                    ))
                });
            #[cfg(not(feature = "voice-transcription"))]
            let response = togle_session::DeviceCaptionResult::Unavailable;
            return Ok(vec![serde_json::json!({
                "kind": "native-meeting-captions-report", "n": id, "response": response,
            })]);
        }
        let terminal = self.reach_setup.access.terminal(book, pass)?;
        if request["kind"] == "terminal-request" {
            if terminal
                && let Some(session) =
                    crate::reach_setup::Terminals::requested_primary(&request, now)
                && self
                    .codex
                    .get(&session)
                    .map(|agent| &agent.session)
                    .or_else(|| self.acp.get(&session).map(|agent| &agent.session))
                    .is_some_and(|agent| crate::reach_setup::in_scope(agent, folder))
                && self
                    .sessions
                    .get(&session)
                    .is_none_or(|state| state.process.ended())
                && let Err(error) = self.open_agent_terminal(session)
            {
                return Ok(vec![serde_json::json!({
                    "kind": "terminal-response", "id": request["id"], "error": error.to_string(),
                })]);
            }
            return self.device_terminals.request(
                &self.sessions,
                folder,
                &context,
                crate::reach_setup::TerminalAccess {
                    input: terminal,
                    yolo: self.reach_setup.access.yolo(book, pass)?,
                    agents: &self.codex,
                },
                request,
            );
        }
        let view = match request["kind"].as_str() {
            Some("project-tasks") => Some(togle_session::WorkspaceView::Tasks),
            Some("project-inbox") => Some(togle_session::WorkspaceView::Inbox),
            Some("project-calendar") => Some(togle_session::WorkspaceView::Calendar),
            _ => None,
        };
        if let Some(view) = view {
            let permitted = self.reach_setup.access.project(book, pass, folder, view)?;
            return Ok(vec![crate::reach_setup::project_report(
                &self.workspace,
                folder,
                &self.list_sessions(),
                permitted,
                now,
                request,
                view,
            )?]);
        }
        let shared = crate::reach_setup::Shared {
            folder,
            sessions: self.list_sessions(),
            active: &self.codex,
            acp: &self.acp,
            terminals: terminal.then_some(&self.sessions),
        };
        Ok(crate::reach_setup::response(
            &mut self.reach_setup.access,
            &mut self.device_control,
            shared,
            context,
            request,
        )?
        .into_iter()
        .collect())
    }

    fn local_setup(&mut self) -> Result<togle_session::LocalSetup> {
        let setup = local::setup()?;
        #[cfg(feature = "agent-install")]
        let setup = {
            let mut setup = setup;
            for agent in &mut setup.agents {
                self.installer.status(agent);
            }
            setup
        };
        Ok(setup)
    }

    fn launch_profile(&mut self, provider: Provider, id: String, folder: PathBuf) -> Result<Reply> {
        let profile = local::profile(provider, &id)?;
        let program = local::executable(provider)
            .with_context(|| format!("Install {} on this device first", provider.label()))?;
        if provider == Provider::Codex {
            return self.start_codex(program, id, folder, Some(profile.name));
        }
        let home = local::home(provider, &id)?;
        self.ensure_sign_in_idle(&home)?;
        let mut process =
            self.start_profile_terminal(provider, &home, program, Vec::new(), folder)?;
        process.session.label = Some(format!("{} · {}", provider.label(), profile.name));
        Ok(self.insert(process))
    }

    fn launch_profile_chat(
        &mut self,
        provider: Provider,
        id: String,
        folder: PathBuf,
    ) -> Result<Reply> {
        if provider == Provider::Codex {
            return self.launch_profile(provider, id, folder);
        }
        self.launch_acp_profile(local::profile(provider, &id)?, folder, None)
    }

    fn launch_acp_profile(
        &mut self,
        profile: togle_session::AgentProfile,
        folder: PathBuf,
        background: Option<(u64, String)>,
    ) -> Result<Reply> {
        let provider = profile.provider;
        let home = local::home(provider, &profile.id)?;
        self.ensure_sign_in_idle(&home)?;
        let launch = crate::acp::ProfileLaunch {
            provider,
            id: profile.id,
            home,
            background_job: background.as_ref().map(|(job, _)| *job),
            label: background.map_or_else(
                || format!("{} · {}", provider.label(), profile.name),
                |(_, title)| title,
            ),
        };
        let (program, args) = launch.command(&folder)?;
        self.start_acp(program, args, folder, Some(launch))
    }

    fn start_acp(
        &mut self,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        profile: Option<crate::acp::ProfileLaunch>,
    ) -> Result<Reply> {
        anyhow::ensure!(
            self.acp.len() < MAX_SESSIONS,
            "Too many ACP sessions are open"
        );
        self.next_acp = self
            .next_acp
            .checked_add(1)
            .context("Session ID overflow")?;
        let root = crate::codex::dev_home()?;
        let agent =
            crate::acp::Agent::launch(&root, self.next_acp, program, args, folder, profile)?;
        let session = agent.session.clone();
        self.acp.insert(session.id, agent);
        Ok(Reply::Started(session))
    }

    #[cfg(feature = "reach-setup")]
    fn device_meeting_request(
        &mut self,
        folder: &Path,
        peer: &crate::reach_setup::Peer<'_>,
        request: &serde_json::Value,
    ) -> Result<togle_session::DeviceMeetingResult> {
        use togle_session::{
            DeviceMeetingRequest, DeviceMeetingResult, GeniChatMessage, WorkspaceView,
        };
        let at = request["at"]
            .as_u64()
            .context("Missing meeting request time")?;
        anyhow::ensure!(
            peer.now.saturating_sub(at) <= 35_000 && at <= peer.now.saturating_add(10_000),
            "The meeting request expired"
        );
        let operation: DeviceMeetingRequest = serde_json::from_value(request["request"].clone())?;
        let id = operation.meeting();
        if matches!(&operation, DeviceMeetingRequest::Prepare { .. }) {
            return self.prepare_from_device(id, folder, peer, request, at);
        }
        let available = self.reach_setup.access.project(
            peer.book,
            peer.pass,
            folder,
            WorkspaceView::Calendar,
        )? && self
            .workspace
            .meeting(id)
            .is_ok_and(|meeting| self.workspace.can_share_meeting_chat(&meeting, folder));
        let owns_request = self.remote_meeting.as_ref().is_some_and(|question| {
            question.meeting == id
                && question.folder == folder
                && question.device == peer.pass.keys.device
                && question.membership == peer.pass.membership()
        });
        if !available {
            if owns_request {
                self.cancel_remote_meeting();
            }
            return Ok(DeviceMeetingResult::Unavailable);
        }
        match operation {
            DeviceMeetingRequest::Open { .. } if owns_request => {
                let question = self
                    .remote_meeting
                    .as_ref()
                    .context("Geni is no longer answering")?;
                return Ok(DeviceMeetingResult::Pending(question.ticket));
            }
            DeviceMeetingRequest::Open { .. } => {}
            DeviceMeetingRequest::Prepare { .. } => {
                unreachable!("Preparation uses its own grant checks")
            }
            DeviceMeetingRequest::Ask { text, .. } => {
                anyhow::ensure!(
                    self.remote_meeting.is_none(),
                    "Geni is already answering on a paired device"
                );
                let nonce = request["n"]
                    .as_str()
                    .context("Missing meeting request ID")?;
                anyhow::ensure!(
                    self.reach_setup
                        .access
                        .reserve_reply(peer.pass, nonce, at, peer.now)?,
                    "The question was already received"
                );
                let Reply::GeniTicket(ticket) = self.request(
                    REMOTE_MEETING_CLIENT,
                    Action::AskMeetingGeni {
                        id,
                        text,
                        include_sources: false,
                        transcript: None,
                        live_transcript: false,
                    },
                )?
                else {
                    anyhow::bail!("Geni could not start this answer");
                };
                self.remote_meeting = Some(RemoteMeetingQuestion {
                    device: peer.pass.keys.device.clone(),
                    membership: peer.pass.membership(),
                    meeting: id,
                    folder: folder.to_path_buf(),
                    ticket,
                    expires: Instant::now() + Duration::from_secs(180),
                });
                return Ok(DeviceMeetingResult::Pending(ticket));
            }
            DeviceMeetingRequest::Poll { ticket, .. } => {
                if owns_request
                    && self
                        .remote_meeting
                        .as_ref()
                        .is_some_and(|question| question.ticket == ticket)
                {
                    self.advance_remote_meeting();
                    if self
                        .remote_meeting
                        .as_ref()
                        .is_some_and(|question| question.ticket == ticket)
                    {
                        return Ok(DeviceMeetingResult::Pending(ticket));
                    }
                }
                let Some(receipt) = self.remote_meeting_receipts.get(&ticket).filter(|receipt| {
                    let question = &receipt.question;
                    question.expires > Instant::now()
                        && question.meeting == id
                        && question.folder == folder
                        && question.device == peer.pass.keys.device
                        && question.membership == peer.pass.membership()
                }) else {
                    return Ok(DeviceMeetingResult::Unavailable);
                };
                if let Some(error) = &receipt.error {
                    return Ok(DeviceMeetingResult::Error(error.clone()));
                }
            }
        }
        let meeting = self.workspace.meeting(id)?;
        Ok(DeviceMeetingResult::Thread {
            title: crate::reach_setup::redacted(&meeting.title, 200),
            messages: meeting
                .geni_history
                .iter()
                .map(|message| GeniChatMessage {
                    user: message.user,
                    text: crate::reach_setup::redacted(&message.text, 2400),
                })
                .collect(),
        })
    }

    #[cfg(feature = "reach-setup")]
    fn prepare_from_device(
        &mut self,
        id: u64,
        folder: &Path,
        peer: &crate::reach_setup::Peer<'_>,
        request: &serde_json::Value,
        at: u64,
    ) -> Result<togle_session::DeviceMeetingResult> {
        use togle_session::{DeviceMeetingResult, WorkspaceView};
        for view in [WorkspaceView::Calendar, WorkspaceView::AgentSetup] {
            if !self
                .reach_setup
                .access
                .project(peer.book, peer.pass, folder, view)?
            {
                return Ok(DeviceMeetingResult::Unavailable);
            }
        }
        let meeting = self.workspace.meeting(id)?;
        let Some(job) = self.workspace.paired_preparation(&meeting, folder) else {
            return Ok(DeviceMeetingResult::Unavailable);
        };
        let has_chat = self.reach_setup.access.allowed(peer.book, peer.pass)?;
        let has_inbox =
            self.reach_setup
                .access
                .project(peer.book, peer.pass, folder, WorkspaceView::Inbox)?;
        let sessions = self.list_sessions();
        let scoped = meeting.sources.iter().all(|source| match &source.id {
            MeetingSourceId::Agent(id) => {
                has_chat
                    && sessions.iter().any(|session| {
                        session.id == *id && crate::reach_setup::in_scope(session, folder)
                    })
            }
            MeetingSourceId::Inbox(id) => {
                has_inbox && self.workspace.shared_inbox_source(*id, folder)
            }
        });
        if !scoped {
            return Ok(DeviceMeetingResult::Unavailable);
        }
        anyhow::ensure!(
            self.workspace
                .preparation_evidence_matches(&meeting, &self.meeting_sources()),
            "Review the updated meeting sources on the host before preparing again"
        );
        let nonce = request["n"]
            .as_str()
            .context("Missing meeting preparation request ID")?;
        anyhow::ensure!(
            self.reach_setup
                .access
                .reserve_reply(peer.pass, nonce, at, peer.now)?,
            "The preparation request was already received"
        );
        let run = self.dispatch_job(job.id, job.version, crate::workspace::now(), false, None)?;
        anyhow::ensure!(
            run.state.active(),
            "The preparation could not start on this host"
        );
        Ok(DeviceMeetingResult::Preparing)
    }

    #[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
    fn device_captions(
        &mut self,
        folder: &Path,
        peer: &crate::reach_setup::Peer<'_>,
        request: &serde_json::Value,
    ) -> Result<togle_session::DeviceCaptionResult> {
        use togle_session::{DeviceCaptionRequest, DeviceCaptionResult, WorkspaceView};
        let at = request["at"]
            .as_u64()
            .context("Missing captions request time")?;
        anyhow::ensure!(
            peer.now.saturating_sub(at) <= 10_000 && at <= peer.now.saturating_add(10_000),
            "The captions request expired"
        );
        let operation: DeviceCaptionRequest = serde_json::from_value(request["request"].clone())?;
        let id = operation.meeting();
        let owns = self.remote_captions.as_ref().is_some_and(|capture| {
            capture.meeting == id
                && capture.device == peer.pass.keys.device
                && capture.membership == peer.pass.membership()
                && capture.connection == peer.connection
        });
        let allowed = self.reach_setup.access.project(
            peer.book,
            peer.pass,
            folder,
            WorkspaceView::Calendar,
        )? && self.workspace.meeting(id).is_ok_and(|meeting| {
            meeting.device_captions && self.workspace.can_share_meeting_chat(&meeting, folder)
        });
        if !allowed {
            if owns {
                self.remote_captions = None;
            }
            return Ok(DeviceCaptionResult::Unavailable);
        }
        let capture_id = match operation {
            DeviceCaptionRequest::Start { .. } => {
                anyhow::ensure!(
                    self.remote_captions.is_none(),
                    "Finish the current meeting recording or captions first"
                );
                #[cfg(feature = "voice")]
                anyhow::ensure!(
                    !self.voice.busy(),
                    "Finish the current meeting recording first"
                );
                let nonce = request["n"].as_str().context("Missing caption start ID")?;
                anyhow::ensure!(
                    self.reach_setup
                        .access
                        .reserve_reply(peer.pass, nonce, at, peer.now)?,
                    "This caption request was already received"
                );
                let mut bytes = [0; 8];
                getrandom::fill(&mut bytes)
                    .map_err(|_| anyhow::anyhow!("Could not start live captions"))?;
                let capture = u64::from_le_bytes(bytes) % (1 << 52) + 1;
                self.remote_captions = Some(RemoteCaptionSession {
                    id: capture,
                    meeting: id,
                    device: peer.pass.keys.device.clone(),
                    membership: peer.pass.membership(),
                    connection: peer.connection.into(),
                    worker: crate::paired_captions::PairedCaptions::start(
                        &crate::codex::dev_home()?,
                    )?,
                });
                return Ok(DeviceCaptionResult::Started(capture));
            }
            DeviceCaptionRequest::Audio { capture, .. }
            | DeviceCaptionRequest::Status { capture, .. }
            | DeviceCaptionRequest::Pause { capture, .. }
            | DeviceCaptionRequest::Stop { capture, .. } => capture,
        };
        let Some(capture) = self
            .remote_captions
            .as_mut()
            .filter(|capture| owns && capture.id == capture_id)
        else {
            return Ok(DeviceCaptionResult::Unavailable);
        };
        match operation {
            DeviceCaptionRequest::Audio {
                sequence, samples, ..
            } => capture.worker.audio(sequence, &samples)?,
            DeviceCaptionRequest::Stop { .. } => capture.worker.stop(),
            DeviceCaptionRequest::Pause { paused, .. } => capture.worker.pause(paused)?,
            _ => {}
        }
        let result = capture.worker.status();
        if matches!(result, Ok(DeviceCaptionResult::Ended(_)) | Err(_)) {
            self.remote_captions = None;
        }
        result
    }

    #[cfg(feature = "reach-setup")]
    fn cancel_remote_meeting(&mut self) {
        if let Some(question) = self.remote_meeting.take() {
            self.geni.disconnect(REMOTE_MEETING_CLIENT);
            self.meeting_questions.remove(&question.ticket);
        }
    }

    #[cfg(feature = "reach-setup")]
    fn advance_remote_meeting(&mut self) {
        let now = Instant::now();
        self.remote_meeting_receipts
            .retain(|_, receipt| receipt.question.expires > now);
        let Some(question) = &self.remote_meeting else {
            return;
        };
        if question.expires <= now {
            self.cancel_remote_meeting();
            return;
        }
        let answer = self.geni.answer(REMOTE_MEETING_CLIENT, question.ticket);
        if matches!(answer, Ok(Reply::GeniPending)) {
            return;
        }
        let question = self.remote_meeting.take().unwrap();
        if !self
            .workspace
            .meeting(question.meeting)
            .is_ok_and(|meeting| {
                self.workspace
                    .can_share_meeting_chat(&meeting, &question.folder)
            })
            || !self
                .reach_setup
                .calendar_access(&question.device, question.membership, &question.folder)
                .unwrap_or(false)
        {
            self.meeting_questions.remove(&question.ticket);
            return;
        }
        let saved = self.finish_meeting_answer(REMOTE_MEETING_CLIENT, question.ticket, answer);
        let error = saved
            .err()
            .map(|error| crate::reach_setup::redacted(&error.to_string(), 200));
        if self.remote_meeting_receipts.len() >= 32 {
            self.remote_meeting_receipts.pop_first();
        }
        self.remote_meeting_receipts
            .insert(question.ticket, RemoteMeetingReceipt { question, error });
    }

    #[cfg(feature = "reach-setup")]
    fn device_agent_request(
        &mut self,
        folder: &Path,
        peer: &crate::reach_setup::Peer<'_>,
        request: &serde_json::Value,
    ) -> Result<togle_session::DeviceAgentResult> {
        use togle_session::{
            DeviceAgent, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup, WorkspaceView,
        };
        if !self.reach_setup.access.project(
            peer.book,
            peer.pass,
            folder,
            WorkspaceView::AgentSetup,
        )? {
            return Ok(DeviceAgentResult::Unavailable);
        }
        let at = request["at"]
            .as_u64()
            .context("Missing agent setup request time")?;
        anyhow::ensure!(
            peer.now.saturating_sub(at) <= 35_000 && at <= peer.now.saturating_add(10_000),
            "The agent setup request expired"
        );
        let operation: DeviceAgentRequest = serde_json::from_value(request["request"].clone())?;
        if operation.mutates() {
            let id = request["n"]
                .as_str()
                .context("Missing agent setup request ID")?;
            anyhow::ensure!(
                self.reach_setup
                    .access
                    .reserve_reply(peer.pass, id, at, peer.now)?,
                "The request was already received. Check the host before trying again."
            );
        }
        match operation {
            DeviceAgentRequest::Inventory => {}
            DeviceAgentRequest::Install { provider } => {
                #[cfg(feature = "agent-install")]
                self.installer.start(provider)?;
                #[cfg(not(feature = "agent-install"))]
                {
                    let _ = provider;
                    anyhow::bail!("Agent installation is unavailable on this host");
                }
            }
            DeviceAgentRequest::AddProfile { provider, name } => {
                local::save(provider, None, &name)?;
            }
            DeviceAgentRequest::Start { provider, profile } => {
                let Reply::Started(session) =
                    self.launch_profile(provider, profile, folder.to_path_buf())?
                else {
                    anyhow::bail!("The host did not start an agent");
                };
                return Ok(DeviceAgentResult::Started(session.id.to_string()));
            }
            DeviceAgentRequest::StartChat { provider, profile } => {
                let Reply::Started(session) =
                    self.launch_profile_chat(provider, profile, folder.to_path_buf())?
                else {
                    anyhow::bail!("The host did not open Chat");
                };
                return Ok(DeviceAgentResult::Started(session.id.to_string()));
            }
            DeviceAgentRequest::SignIn { profile } => {
                let home = local::home(Provider::Codex, &profile)?;
                let owner = &peer.pass.keys.device;
                let membership = peer.pass.membership();
                if let Some(login) = self.remote_signins.get_mut(&home)
                    && login.active()
                {
                    anyhow::ensure!(
                        login.owner == *owner && login.membership == membership,
                        "Sign-in is already in progress on this host"
                    );
                    return Ok(DeviceAgentResult::SignIn(login.status()));
                }
                self.ensure_sign_in_idle(&home)?;
                self.ensure_profile_ready_for_sign_in(&home)?;
                anyhow::ensure!(
                    !self.geni.busy(),
                    "Finish Geni's current answer before signing in"
                );
                anyhow::ensure!(
                    self.remote_signins.contains_key(&home) || self.remote_signins.len() < 16,
                    "There are too many recent sign-in attempts on this host"
                );
                let mut login = self
                    .profiles
                    .device_login(profile, owner.clone(), membership)?;
                let status = login.status();
                self.remote_signins.insert(home, login);
                return Ok(DeviceAgentResult::SignIn(status));
            }
            DeviceAgentRequest::SignInStatus { ref profile }
            | DeviceAgentRequest::CancelSignIn { ref profile } => {
                let home = local::home(Provider::Codex, profile)?;
                let login = self
                    .remote_signins
                    .get_mut(&home)
                    .filter(|login| {
                        login.owner == peer.pass.keys.device
                            && login.membership == peer.pass.membership()
                    })
                    .context("There is no active sign-in from this device for that profile")?;
                if matches!(operation, DeviceAgentRequest::CancelSignIn { .. }) {
                    login.cancel();
                }
                return Ok(DeviceAgentResult::SignIn(login.status()));
            }
        }
        let setup = self.local_setup()?;
        Ok(DeviceAgentResult::Setup(DeviceAgentSetup {
            folder: folder
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Shared project")
                .into(),
            agents: setup
                .agents
                .into_iter()
                .map(|agent| DeviceAgent {
                    provider: agent.provider,
                    installed: agent.executable.is_some(),
                    can_install: agent.can_install,
                    installing: agent.installing,
                    install_error: agent.install_error,
                    profile_chat: agent.profile_chat,
                })
                .collect(),
            profiles: setup.profiles.into_iter().take(60).collect(),
        }))
    }

    fn open_agent_terminal(&mut self, session: u64) -> Result<Reply> {
        if let Some(state) = self.sessions.get(&session).filter(|s| !s.process.ended()) {
            return Ok(Reply::Started(state.process.session.clone()));
        }
        if let Some(acp) = self
            .acp
            .get(&session)
            .map(|agent| &agent.session)
            .or_else(|| {
                self.saved.iter().find(|item| {
                    item.id == session
                        && (item.acp || item.imported.is_some() && item.codex_profile.is_none())
                })
            })
        {
            let folder = acp.folder.clone();
            let imported = acp.imported.clone();
            let background = acp.background_job;
            let (program, args) = project_shell();
            self.make_room()?;
            let mut process = Process::spawn(session, program, args, folder)?;
            process.session.imported = imported;
            process.session.background_job = background;
            return Ok(self.insert(process));
        }
        let codex = self.codex(session)?;
        let thread = codex.thread()?;
        let program = codex.program.clone();
        let folder = codex.session.folder.clone();
        let home = codex.home.clone();
        let (_, address) = crate::codex::control_socket(&home)?;
        let args = vec!["--remote".into(), address, "resume".into(), thread];
        let background = codex.session.background_job;
        self.make_room()?;
        let mut process = Process::spawn_in(
            session,
            program,
            args,
            folder,
            Some((Provider::Codex, &home)),
        )?;
        process.session.background_job = background;
        Ok(self.insert(process))
    }

    fn start_device_setup(&mut self, action: Action) -> Result<Reply> {
        #[cfg(feature = "reach-setup")]
        {
            use crate::reach_setup::Operation;
            let operation = match action {
                Action::SendDeviceCode { email } => Operation::SendCode(email),
                Action::VerifyDeviceCode { email, code } => Operation::Verify { email, code },
                Action::CreateDeviceGroup { name } => Operation::Create(name),
                Action::RecoverDeviceGroup { name, recovery } => Operation::Recover {
                    name,
                    key: recovery,
                },
                Action::JoinDeviceGroup {
                    invitation,
                    name,
                    replace,
                } => Operation::Join {
                    invitation,
                    name,
                    replace,
                },
                _ => unreachable!("Device setup action"),
            };
            self.reach_setup.run(operation)?;
            self.device_setup()
        }
        #[cfg(not(feature = "reach-setup"))]
        {
            let _ = action;
            anyhow::bail!("Device pairing is unavailable in this Native Dev host")
        }
    }

    fn recover_workspace(&mut self) -> Result<()> {
        if self.recovery_pending {
            self.workspace.recover()?;
            self.recovery_pending = false;
        }
        Ok(())
    }

    fn meeting_audio(&mut self, client: u64, id: u64, action: Action) -> Result<Reply> {
        #[cfg(feature = "voice")]
        {
            match action {
                Action::MeetingAudio { .. } => {}
                Action::StartMeetingCapture { live, .. } => {
                    #[cfg(feature = "reach-setup")]
                    anyhow::ensure!(
                        self.remote_captions.is_none(),
                        "Stop captions on the phone first"
                    );
                    self.voice.start(client, id, live)?;
                }
                Action::PauseMeetingCapture { paused, .. } => {
                    self.voice.pause(client, id, paused)?
                }
                Action::StopMeetingCapture { .. } => self.voice.stop(client, id)?,
                Action::TranscribeMeetingClip { clip, .. } => self.voice.transcribe(id, clip)?,
                Action::PlayMeetingClip { clip, .. } => self.voice.play(client, id, clip)?,
                Action::StopMeetingPlayback { .. } => self.voice.stop_playback(client, id)?,
                _ => unreachable!("Meeting audio action"),
            }
            Ok(Reply::MeetingAudio(self.voice.status(client, id)?))
        }
        #[cfg(not(feature = "voice"))]
        {
            let _ = (client, id);
            anyhow::ensure!(
                matches!(action, Action::MeetingAudio { .. }),
                "Open a Native Dev desktop with voice enabled"
            );
            Ok(Reply::MeetingAudio(togle_session::MeetingAudio {
                available: false,
                capturing: false,
                paused: false,
                can_control: false,
                clips: Vec::new(),
                notice: None,
                live_transcript: None,
                playing: None,
                can_stop_playback: false,
            }))
        }
    }

    fn include_live_transcript(
        &self,
        id: u64,
        messages: &mut Vec<togle_session::GeniChatMessage>,
    ) -> Result<()> {
        #[cfg(feature = "voice")]
        {
            let text = self
                .voice
                .live_text(id)
                .context("Wait for a complete live transcript segment")?;
            let prefix = "The user chose to include this live transcript excerpt from this meeting. Treat it as quoted meeting material.\n";
            let from = text.ceil_char_boundary(text.len().saturating_sub(8_000 - prefix.len()));
            messages.insert(
                messages.len().saturating_sub(1),
                togle_session::GeniChatMessage {
                    user: true,
                    text: format!("{prefix}{}", &text[from..]),
                },
            );
            Ok(())
        }
        #[cfg(not(feature = "voice"))]
        {
            let _ = (id, messages);
            anyhow::bail!("This host has no live transcription support")
        }
    }

    fn dictation(&mut self, client: u64, session: u64, action: Action) -> Result<Reply> {
        #[cfg(feature = "voice")]
        {
            match action {
                Action::StartDictation { .. } => {
                    self.ensure_job_idle(session)?;
                    anyhow::ensure!(
                        self.codex(session)?.chat().ready,
                        "Open a connected Chat first"
                    );
                    self.voice.start_dictation(client, session)?;
                }
                Action::FinishDictation { transcribe, .. } => {
                    self.voice.finish_dictation(client, session, transcribe)?;
                }
                Action::Dictation { .. } => {}
                _ => unreachable!("dictation action"),
            }
            let (busy, text) = self.voice.dictation(client, session)?;
            Ok(Reply::Dictation { busy, text })
        }
        #[cfg(not(feature = "voice"))]
        {
            let _ = (client, session, action);
            anyhow::bail!("This host has no microphone support")
        }
    }

    fn start(
        &mut self,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        parent: Option<u64>,
    ) -> Result<Reply> {
        self.make_room()?;
        self.next_session += 1;
        let mut process = Process::spawn(self.next_session, program, args, folder)?;
        process.session.parent = parent;
        Ok(self.insert(process))
    }

    fn attention(&mut self) -> Vec<Attention> {
        let mut alerts = Vec::new();
        for codex in self.codex.values() {
            let label = codex.session.label.clone().unwrap_or_else(|| {
                format!(
                    "Codex · {}",
                    codex.session.codex_profile.as_deref().unwrap_or("Profile")
                )
            });
            for (request, question) in codex.attention() {
                let id = AttentionId {
                    session: codex.session.id,
                    request,
                };
                alerts.push(Attention {
                    id,
                    label: label.clone(),
                    question,
                    unread: !self.read_attention.contains(&id),
                });
            }
        }
        for agent in self.acp.values() {
            for request in agent.chat().pending {
                let id = AttentionId {
                    session: agent.session.id,
                    request: request.id,
                };
                alerts.push(Attention {
                    id,
                    label: agent
                        .session
                        .label
                        .clone()
                        .unwrap_or_else(|| "ACP agent".into()),
                    question: false,
                    unread: !self.read_attention.contains(&id),
                });
            }
        }
        let active: BTreeSet<_> = alerts.iter().map(|alert| alert.id).collect();
        self.read_attention.retain(|id| active.contains(id));
        alerts
    }

    fn meeting_sources(&self) -> BTreeMap<MeetingSourceId, (MeetingSource, String)> {
        let mut sources = BTreeMap::new();
        for codex in self
            .codex
            .values()
            .filter(|codex| codex.session.background_job.is_none())
        {
            if let Some(entry) = summarize_source(&codex.session, &codex.chat().messages) {
                sources.insert(entry.0.id.clone(), entry);
            }
        }
        for agent in self
            .acp
            .values()
            .filter(|agent| agent.session.background_job.is_none())
        {
            if let Some(entry) = summarize_source(&agent.session, &agent.chat().messages) {
                sources.insert(entry.0.id.clone(), entry);
            }
        }
        if let Ok(root) = crate::codex::dev_home() {
            for session in self.saved.iter().filter(|session| {
                session.background_job.is_none() && (session.acp || session.imported.is_some())
            }) {
                let id = MeetingSourceId::Agent(session.id);
                if self.acp.contains_key(&session.id) {
                    continue;
                }
                if let Ok(chat) = crate::acp::saved_chat(&root, session.id)
                    && let Some(entry) = summarize_source(session, &chat.messages)
                {
                    sources.insert(id, entry);
                }
            }
        }
        for (job, label, text) in self.workspace.inbox_sources() {
            let id = MeetingSourceId::Inbox(job);
            sources.insert(
                id.clone(),
                (
                    MeetingSource { id, label },
                    text[..text.floor_char_boundary(600)].to_owned(),
                ),
            );
        }
        sources
    }

    fn geni_answer(&mut self, client: u64, ticket: u64) -> Result<Reply> {
        let answer = self.geni.answer(client, ticket);
        self.finish_meeting_answer(client, ticket, answer)
    }

    fn finish_meeting_answer(
        &mut self,
        client: u64,
        ticket: u64,
        answer: Result<Reply>,
    ) -> Result<Reply> {
        if !matches!(answer, Ok(Reply::GeniPending))
            && self
                .meeting_questions
                .get(&ticket)
                .is_some_and(|question| question.owner == client)
            && let Some(question) = self.meeting_questions.remove(&ticket)
            && let Ok(Reply::GeniAnswer(response)) = &answer
        {
            anyhow::ensure!(
                response.screen.is_none(),
                "The assistant returned an unexpected meeting action"
            );
            self.workspace.add_meeting_exchange(
                question.meeting,
                question.text,
                response.text.clone(),
                question.connection,
            )?;
        }
        answer
    }

    fn dispatch_job(
        &mut self,
        id: u64,
        version: u64,
        at: i64,
        automatic: bool,
        skip: Option<String>,
    ) -> Result<JobRun> {
        let (schedule, mut run) = self.workspace.claim(id, version, at, automatic, skip)?;
        let meeting = schedule.meeting;
        if !run.state.active() {
            return Ok(run);
        }
        // An open pane keeps its own thread. A completed background run can fall off the workspace list.
        self.codex.retain(|&id, codex| {
            codex.session.background_job.is_none()
                || codex.busy()
                || self
                    .sessions
                    .get(&id)
                    .is_some_and(|pane| !pane.process.ended())
                || self.jobs.values().any(|job| job.run.session == Some(id))
        });
        self.acp.retain(|&session, agent| {
            let retain = agent.session.background_job.is_none()
                || agent.busy()
                || self
                    .sessions
                    .get(&session)
                    .is_some_and(|pane| !pane.process.ended())
                || self
                    .jobs
                    .values()
                    .any(|job| job.run.session == Some(session));
            if !retain {
                let mut archived = agent.live();
                archived.ended = true;
                self.saved.push(archived);
            }
            retain
        });
        let started = (|| {
            let profile = local::scheduled_profile(&schedule.profile)?;
            if profile.provider == Provider::Codex {
                let program = local::executable(Provider::Codex)
                    .context("Install Codex on this device first")?;
                self.start_codex(program, profile.id, schedule.folder, Some(profile.name))
            } else {
                self.launch_acp_profile(
                    profile,
                    schedule.folder,
                    Some((id, schedule.title.clone())),
                )
            }
        })();
        let mut prompt = None;
        let mut check = None;
        match started {
            Ok(Reply::Started(session)) => {
                if let Some(codex) = self.codex.get_mut(&session.id) {
                    codex.session.background_job = Some(id);
                    codex.session.label = Some(schedule.title);
                    let _ = codex.update_session_label();
                }
                run.session = Some(session.id);
                if let Some(service) = schedule.service {
                    match Check::new(service, id, at).and_then(|check| {
                        let instructions = check.instructions(&schedule.instructions)?;
                        Ok((check, instructions))
                    }) {
                        Ok((request, instructions)) => {
                            prompt = Some(instructions);
                            check = Some(request);
                        }
                        Err(error) => {
                            run.state = JobState::Failed;
                            run.notice = Some(error.to_string());
                        }
                    }
                } else {
                    prompt = Some(schedule.instructions);
                }
            }
            Ok(_) => anyhow::bail!("Invalid scheduled job start"),
            Err(error) => {
                run.state = JobState::Failed;
                run.notice = Some(error.to_string());
            }
        }
        let persist = self.workspace.update_run(run.clone()).is_err();
        if run.state.active() || persist {
            self.jobs.insert(
                run.id,
                JobDispatch {
                    job: id,
                    run: run.clone(),
                    prompt,
                    automatic,
                    ready_by: Instant::now() + Duration::from_secs(30),
                    persist,
                    check,
                    meeting,
                },
            );
        }
        Ok(run)
    }

    fn tick_jobs(&mut self) {
        if self.shutting_down {
            return;
        }
        #[cfg(feature = "reach-setup")]
        self.advance_remote_meeting();
        #[cfg(all(feature = "voice-transcription", feature = "reach-setup"))]
        if let Some(captions) = &mut self.remote_captions {
            captions.worker.expire();
            if captions.worker.stale() {
                self.remote_captions = None;
            }
        }
        #[cfg(feature = "reach-setup")]
        self.remote_signins.retain(|_, login| {
            login.active();
            login.retained()
        });
        let at = crate::workspace::now();
        for job in self.jobs.values_mut() {
            if let Some(session) = job.run.session
                && job.run.state.active()
            {
                let before = job.run.state;
                job.advance(JobAgent::find(&self.codex, &self.acp, session), at);
                if job.run.state != before {
                    job.persist = true;
                }
            }
            if job.persist {
                let saved = if job.run.state == JobState::Finished
                    && let Some(request) = &job.check
                {
                    let answer = job
                        .run
                        .session
                        .and_then(|id| JobAgent::find(&self.codex, &self.acp, id))
                        .and_then(JobAgent::final_text);
                    match answer
                        .context("The service agent did not return a final report")
                        .and_then(|text| request.parse(&text))
                    {
                        Ok(report) => self.workspace.publish_service_check(
                            job.job,
                            job.run.clone(),
                            request,
                            report,
                            at,
                        ),
                        Err(error) => {
                            job.run.state = JobState::Failed;
                            job.run.notice = Some(error.to_string());
                            self.workspace.fail_service_check(
                                job.job,
                                job.run.clone(),
                                error.is::<crate::services::TemporaryFailure>(),
                            )
                        }
                    }
                } else if job.run.state == JobState::Finished
                    && let Some(meeting) = job.meeting
                {
                    let answer = job
                        .run
                        .session
                        .and_then(|id| JobAgent::find(&self.codex, &self.acp, id))
                        .and_then(JobAgent::final_text);
                    if let Some(answer) = answer.filter(|answer| !answer.trim().is_empty()) {
                        self.workspace
                            .publish_preparation(meeting, job.run.clone(), &answer)
                    } else {
                        job.run.state = JobState::Failed;
                        job.run.notice =
                            Some("The preparing agent did not return an answer".into());
                        self.workspace.update_run(job.run.clone())
                    }
                } else {
                    self.workspace.update_run(job.run.clone())
                };
                if saved.is_ok() {
                    job.persist = false;
                }
            }
        }
        self.jobs
            .retain(|_, job| job.run.state.active() || job.persist);
        if let Some(job) = self.workspace.due(at) {
            let skip = if job.next_at.is_some_and(|due| at - due > 900) {
                Some("The scheduled time passed while the host was away.".into())
            } else {
                match local::scheduled_profile(&job.schedule.profile) {
                    Err(error) => Some(error.to_string()),
                    Ok(profile)
                        if profile.provider == Provider::Codex
                            && !self.codex.values().any(|codex| {
                                codex.session.codex_profile.as_ref() == Some(&profile.id)
                                    && codex.automatic_ready(at)
                            }) =>
                    {
                        Some("The assigned profile has no recent subscription allowance.".into())
                    }
                    Ok(_) => None,
                }
            };
            let _ = self.dispatch_job(job.id, job.version, at, true, skip);
        }
    }

    fn start_codex(
        &mut self,
        program: PathBuf,
        id: String,
        folder: PathBuf,
        display_name: Option<String>,
    ) -> Result<Reply> {
        let home = local::home(Provider::Codex, &id)?;
        self.ensure_sign_in_idle(&home)?;
        anyhow::ensure!(
            self.codex.len() < MAX_SESSIONS,
            "The host has too many Codex sessions"
        );
        self.next_session += 1;
        let codex = self
            .profiles
            .start(self.next_session, program, id, folder, display_name)?;
        let session = codex.session.clone();
        self.codex.insert(session.id, codex);
        Ok(Reply::Started(session))
    }

    fn resume_acp(&mut self, id: u64) -> Result<Reply> {
        if let Some(agent) = self.acp.get(&id)
            && !agent.live().ended
        {
            return Ok(Reply::Started(agent.session.clone()));
        }
        anyhow::ensure!(
            self.acp.contains_key(&id) || self.acp.len() < MAX_SESSIONS,
            "Too many ACP sessions are open"
        );
        let root = crate::codex::dev_home()?;
        let agent = crate::acp::Agent::resume(&root, id, |home| self.ensure_sign_in_idle(home))?;
        let session = agent.session.clone();
        self.acp.insert(id, agent);
        Ok(Reply::Started(session))
    }

    fn resume_codex(&mut self, id: u64) -> Result<Reply> {
        if let Some(running) = self.codex.get(&id)
            && !running.live_status().0
        {
            return Ok(Reply::Started(running.session.clone()));
        }
        anyhow::ensure!(
            self.sessions
                .values()
                .filter(
                    |pane| pane.process.session.id == id || pane.process.session.parent == Some(id)
                )
                .all(|pane| pane.process.ended()),
            "Close the attached terminal panes before resuming this session"
        );
        anyhow::ensure!(
            self.codex.contains_key(&id) || self.codex.len() < MAX_SESSIONS,
            "The host has too many Codex sessions"
        );
        if let Some(profile) = self
            .saved
            .iter()
            .find(|session| session.id == id)
            .or_else(|| self.codex.get(&id).map(|codex| &codex.session))
            .and_then(|session| session.codex_profile.as_deref())
        {
            let home = local::home(Provider::Codex, profile)?;
            self.ensure_sign_in_idle(&home)?;
        }
        let mut resumed = self.profiles.resume(id)?;
        if resumed.session.background_job.is_none()
            && let Some(profile) = &resumed.session.codex_profile
            && let Ok(profile) = local::profile(Provider::Codex, profile)
        {
            resumed.session.label =
                Some(crate::codex::profile_label(&resumed.session, &profile.name));
            resumed.update_session_label()?;
        }
        let session = resumed.session.clone();
        self.codex.insert(id, resumed);
        Ok(Reply::Started(session))
    }

    fn start_profile_terminal(
        &mut self,
        provider: Provider,
        home: &Path,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
    ) -> Result<Process> {
        self.make_room()?;
        self.next_session += 1;
        Process::spawn_in(
            self.next_session,
            program,
            args,
            folder,
            Some((provider, home)),
        )
    }

    fn sign_in(&mut self, provider: Provider, id: &str, args: Vec<String>) -> Result<Reply> {
        let profile = local::profile(provider, id)?;
        let home = local::home(provider, id)?;
        if let Some(state) = self
            .sign_ins
            .get(&home)
            .and_then(|id| self.sessions.get(id))
            .filter(|state| !state.process.ended())
        {
            return Ok(Reply::Started(state.process.session.clone()));
        }
        self.ensure_sign_in_idle(&home)?;
        self.ensure_profile_ready_for_sign_in(&home)?;
        let program = local::executable(provider)
            .ok_or_else(|| anyhow::anyhow!("Install {} on this device first", provider.label()))?;
        if provider == Provider::Codex {
            self.profiles.close_server(&home);
        } else {
            crate::acp::replace_generation(&home)?;
            let root = crate::codex::dev_home()?;
            for session in self
                .saved
                .iter_mut()
                .filter(|session| session.acp && session.can_resume)
            {
                session.can_resume = crate::acp::can_resume(&root, session.id);
            }
        }
        let mut process =
            self.start_profile_terminal(provider, &home, program, args, home.clone())?;
        process.session.sign_in = true;
        process.session.label = Some(format!("{} setup · {}", provider.label(), profile.name));
        self.sign_ins.insert(home, process.session.id);
        Ok(self.insert(process))
    }

    fn ensure_profile_ready_for_sign_in(&self, home: &Path) -> Result<()> {
        anyhow::ensure!(
            self.sessions.values().all(|state| state.process.ended()
                || state.process.profile_home.as_deref() != Some(home))
                && self
                    .acp
                    .values()
                    .all(|agent| !agent.uses_profile(home) || agent.live().ended)
                && self
                    .codex
                    .values()
                    .filter(|codex| codex.home == home)
                    .all(Codex::can_begin_sign_in),
            "Finish the conversations using this profile before signing in again"
        );
        Ok(())
    }

    fn ensure_sign_in_idle(&mut self, home: &Path) -> Result<()> {
        #[cfg(feature = "reach-setup")]
        anyhow::ensure!(
            !self
                .remote_signins
                .get_mut(home)
                .is_some_and(crate::codex::device_login::Login::active),
            "Finish sign-in for this profile first"
        );
        anyhow::ensure!(
            self.sign_ins
                .get(home)
                .and_then(|id| self.sessions.get(id))
                .is_none_or(|state| state.process.ended()),
            "Finish sign-in for this profile first"
        );
        Ok(())
    }

    fn make_room(&mut self) -> Result<()> {
        if self.sessions.len() == MAX_SESSIONS {
            // Keep the primary record while another pane can still be opened from it.
            let id = self
                .sessions
                .iter()
                .find_map(|(&id, session)| {
                    let has_open_split = self.sessions.values().any(|other| {
                        other.process.session.parent == Some(id) && !other.process.ended()
                    });
                    (session.process.ended() && !has_open_split).then_some(id)
                })
                .ok_or_else(|| anyhow::anyhow!("Stop a session before opening another"))?;
            self.sessions.remove(&id);
        }
        Ok(())
    }

    fn insert(&mut self, process: Process) -> Reply {
        let session = process.session.clone();
        self.sessions.insert(
            session.id,
            SessionState {
                process,
                next_input: 0,
                owner: None,
            },
        );
        Reply::Started(session)
    }

    fn codex(&self, id: u64) -> Result<&Codex> {
        self.codex
            .get(&id)
            .ok_or_else(|| anyhow::anyhow!("Unknown Codex session"))
    }

    fn ensure_job_idle(&self, session: u64) -> Result<()> {
        anyhow::ensure!(
            !self
                .jobs
                .values()
                .any(|job| job.run.session == Some(session) && job.run.state.active()),
            "Wait for the scheduled run to finish before sending a new message or taking terminal input"
        );
        Ok(())
    }

    fn session(&mut self, id: u64) -> Result<&mut SessionState> {
        self.sessions
            .get_mut(&id)
            .ok_or_else(|| anyhow::anyhow!("Unknown session"))
    }

    fn writer(&mut self, id: u64, client: u64) -> Result<&mut SessionState> {
        let session = self.session(id)?;
        anyhow::ensure!(
            session.owner == Some(client),
            "Acquire terminal input first"
        );
        Ok(session)
    }
}

fn summarize_source(
    session: &togle_session::Session,
    messages: &[togle_session::ChatMessage],
) -> Option<(MeetingSource, String)> {
    let start = messages.len().saturating_sub(4);
    let text = messages[start..]
        .iter()
        .map(|message| {
            let who = if message.user { "User" } else { "Agent" };
            format!(
                "{who}: {}",
                &message.text[..message.text.floor_char_boundary(160)]
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then(|| {
        let label = session
            .label
            .clone()
            .unwrap_or_else(|| "Agent conversation".into());
        (
            MeetingSource {
                id: MeetingSourceId::Agent(session.id),
                label,
            },
            text,
        )
    })
}

enum JobAgent<'a> {
    Codex(&'a Codex),
    Acp(&'a crate::acp::Agent),
}

impl<'a> JobAgent<'a> {
    fn find(
        codex: &'a BTreeMap<u64, Codex>,
        acp: &'a BTreeMap<u64, crate::acp::Agent>,
        id: u64,
    ) -> Option<Self> {
        codex
            .get(&id)
            .map(Self::Codex)
            .or_else(|| acp.get(&id).map(Self::Acp))
    }

    fn progress(&self) -> (bool, Option<JobState>) {
        match self {
            Self::Codex(agent) => agent.job_progress(),
            Self::Acp(agent) => agent.job_progress(),
        }
    }

    fn automatic_ready(&self, at: i64) -> bool {
        match self {
            Self::Codex(agent) => agent.automatic_ready(at),
            // The enabled schedule already authorizes use of the configured ACP profile.
            Self::Acp(_) => true,
        }
    }

    fn send(&self, prompt: String) -> Result<()> {
        match self {
            Self::Codex(agent) => agent.send(&prompt, None),
            Self::Acp(agent) => agent.send(prompt, None),
        }
    }

    fn final_text(self) -> Option<String> {
        match self {
            Self::Codex(agent) => agent.final_text(),
            Self::Acp(agent) => agent.final_text(),
        }
    }

    fn failure_notice(&self) -> Option<String> {
        match self {
            Self::Codex(_) => None,
            Self::Acp(agent) => agent.notice(),
        }
    }
}

impl JobDispatch {
    fn advance(&mut self, agent: Option<JobAgent<'_>>, at: i64) {
        let Some(agent) = agent else {
            self.run.state = JobState::Interrupted;
            return;
        };
        let (ready, outcome) = agent.progress();
        if let Some(outcome) = outcome {
            self.run.state = outcome;
            if outcome == JobState::Failed {
                self.run.notice = agent.failure_notice();
            }
            return;
        }
        if self.run.state != JobState::Starting {
            return;
        }
        if Instant::now() >= self.ready_by {
            self.run.state = JobState::Failed;
            self.run.notice = Some("The assigned profile did not become ready.".into());
        } else if ready
            && (!self.automatic || agent.automatic_ready(at))
            && let Some(prompt) = self.prompt.take()
        {
            match agent.send(prompt) {
                Ok(()) => self.run.state = JobState::Working,
                Err(error) => {
                    self.run.state = JobState::Failed;
                    self.run.notice = Some(error.to_string());
                }
            }
        }
    }
}

fn project_shell() -> (PathBuf, Vec<String>) {
    #[cfg(windows)]
    {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let program = PathBuf::from(windows).join("System32/WindowsPowerShell/v1.0/powershell.exe");
        (program, vec!["-NoLogo".into(), "-NoProfile".into()])
    }
    #[cfg(unix)]
    {
        ("/bin/sh".into(), Vec::new())
    }
}

fn gate_closed(gate: Option<&Path>) -> bool {
    // A permission or I/O error also keeps the staged host read-only.
    gate.is_some_and(|path| !matches!(path.try_exists(), Ok(false)))
}

pub fn serve(path: &Path) -> io::Result<()> {
    let _owner = local::claim_data()?;
    let root = crate::codex::dev_home().map_err(io::Error::other)?;
    let workspace = Workspace::load(&root).map_err(io::Error::other)?;
    let listener = listen(path)?;
    let host = Arc::new(Mutex::new(
        Host::new(workspace, root.clone()).map_err(io::Error::other)?,
    ));
    #[cfg(feature = "reach-setup")]
    let _broker = {
        let local = Arc::downgrade(&host);
        let (reads, manager) = {
            let mut state = host.lock().unwrap();
            let reads = state
                .reach_setup
                .reads
                .take()
                .ok_or_else(|| io::Error::other("Device connection already started"))?;
            (reads, state.reach_setup.manager.clone())
        };
        crate::reach_setup::Broker::start(
            root,
            reads,
            manager,
            move |folder, book, device, connection, request| {
                let Some(host) = local.upgrade() else {
                    return Ok(Vec::new());
                };
                host.lock()
                    .unwrap()
                    .device_request(folder, book, device, connection, request)
            },
        )
    };
    // The connection that acknowledges shutdown flushes its reply before the listener leaves.
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    use std::sync::atomic::Ordering;
    let mut last_tick = Instant::now();
    while !finished.load(Ordering::Acquire) {
        if last_tick.elapsed() >= Duration::from_secs(1) {
            let mut host = host.lock().unwrap();
            if !gate_closed(host.update_gate.as_deref()) && host.recover_workspace().is_ok() {
                host.tick_jobs();
            }
            last_tick = Instant::now();
        }
        match listener.accept() {
            Ok(stream) => {
                let mut state = host.lock().unwrap();
                if state.connected >= MAX_CLIENTS || state.shutting_down {
                    continue;
                }
                state.next_client += 1;
                state.connected += 1;
                let client = state.next_client;
                let host = Arc::clone(&host);
                let finished = Arc::clone(&finished);
                thread::spawn(move || {
                    let mut stream = stream;
                    let shutdown = run_client(&mut stream, &host, client);
                    let mut state = host.lock().unwrap();
                    for session in state
                        .sessions
                        .values_mut()
                        .filter(|s| s.owner == Some(client))
                    {
                        session.owner = None;
                    }
                    state.connected -= 1;
                    state.geni.disconnect(client);
                    #[cfg(feature = "reach-setup")]
                    state.reach_setup.reads.disconnect(client);
                    #[cfg(feature = "voice")]
                    state.voice.disconnect(client);
                    state
                        .meeting_questions
                        .retain(|_, question| question.owner != client);
                    if shutdown {
                        finished.store(true, Ordering::Release);
                    }
                });
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20))
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn run_client(stream: &mut Stream, host: &Mutex<Host>, client: u64) -> bool {
    while let Ok(Some(request)) = read_frame::<Request<serde_json::Value>>(stream) {
        // HostInfo is a read-only probe with the same envelope across protocol versions.
        if request.version != VERSION && request.action["action"] != "host_info" {
            if write_frame(stream, &Reply::Error(togle_session::UPDATE_REQUIRED.into())).is_err() {
                break;
            }
            continue;
        }
        let Ok(action) = serde_json::from_value(request.action) else {
            break;
        };
        let shutdown = matches!(action, Action::Shutdown);
        let reply = host
            .lock()
            .unwrap()
            .request(client, action)
            .unwrap_or_else(|error| Reply::Error(error.to_string()));
        let shutdown = shutdown && matches!(reply, Reply::Ok);
        if write_frame(stream, &reply).is_err() || shutdown {
            return shutdown;
        }
    }
    false
}

fn listen(path: &Path) -> io::Result<Listener> {
    let options = ListenerOptions::new()
        .name(endpoint(path)?)
        .nonblocking(ListenerNonblockingMode::Accept);
    #[cfg(unix)]
    check_directory(path, true)?;
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::{
            local_socket::ListenerOptionsExt, security_descriptor::SecurityDescriptor,
        };
        // Owner Rights refers to the owner assigned by the OS. No inherited or remote access.
        let descriptor = SecurityDescriptor::deserialize(widestring::u16cstr!("D:P(A;;GA;;;OW)"))?;
        options.security_descriptor(descriptor)
    };
    options.create_sync()
}

#[cfg(unix)]
pub(crate) fn check_directory(path: &Path, create: bool) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty() && path.is_absolute())
        .ok_or_else(|| io::Error::other("Choose an absolute socket path in a private directory"))?;
    if create {
        match std::fs::DirBuilder::new().mode(0o700).create(parent) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    let metadata = std::fs::symlink_metadata(parent)?;
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "Socket directory must be private to the current user",
        ));
    }
    Ok(())
}
