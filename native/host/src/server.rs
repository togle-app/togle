use crate::process::{Process, ahead};
use crate::{codex::Profiles, endpoint, local, save, workspace::Workspace};
use anyhow::{Context, Result};
use interprocess::local_socket::{
    Listener, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use togle_session::{
    Action, Attention, AttentionId, MeetingSource, MeetingSourceId, Provider, Reply, TurnControl,
    UpdateBlocker, UpdateTerminal, VERSION, write_frame,
};

mod account_agents;
mod asked_by;
#[cfg(test)]
mod broken_start;
pub use asked_by::an_agent_may;
#[cfg(feature = "geni-api")]
mod calls;
#[cfg(feature = "geni-api")]
mod checks;
#[cfg(feature = "reach-setup")]
mod connected;
mod continuation;
mod conversations;
#[cfg(feature = "reach-setup")]
mod device_shell;
#[cfg(feature = "reach-setup")]
mod device_start;
#[cfg(feature = "reach-setup")]
mod device_work;
mod pictures;
mod recovery;
#[cfg(windows)]
pub(crate) use pictures::external_picture;
mod ended;
#[cfg(feature = "geni-api")]
mod geni_sessions;
#[cfg(feature = "geni-api")]
mod geni_work;
#[cfg(feature = "geni-api")]
mod geni_workspace;
mod groups;
mod inbox;
mod interactive;
mod jobs;
mod panes;
#[cfg(feature = "reach-setup")]
mod phone_todos;
#[cfg(feature = "geni-api")]
mod planner;
mod plans;
#[cfg(feature = "geni-api")]
mod previous_geni;
mod programs;
mod quick_task;
mod said;
#[cfg(feature = "geni-api")]
mod schedule_chat;
#[cfg(all(feature = "geni-api", feature = "reach-setup"))]
mod schedule_creation;
#[cfg(feature = "geni-api")]
mod schedule_offer;
#[cfg(feature = "reach-setup")]
mod schedules;
#[cfg(feature = "geni-api")]
mod service_agents;
mod session_ids;
#[cfg(feature = "geni-api")]
mod subjects;
mod table;
#[cfg(all(feature = "geni-api", feature = "reach-setup"))]
mod task_launch;
pub(crate) mod terminals;
mod turns;
mod unused;
mod window;

use table::{Mutex, doing, timed};

/// The notices that one request can mark as read.
const MAX_NOTICES: usize = 4096;
/// Each connection has a thread of its own.
const MAX_CLIENTS: usize = 1024;
const MAX_SPLITS: usize = togle_session::MAX_TERMINAL_PANES - 1;

pub(crate) struct SessionState {
    /// Drop the terminal index entry before stopping the process.
    pub(crate) entry: terminals::Entry,
    pub(crate) process: Process,
    #[cfg(feature = "reach-setup")]
    pub(crate) pane_key: Option<String>,
    /// A temporary account view may release its terminal when nobody uses it.
    /// An ordinary CLI is owned by its session, even after Continue.
    resumed_account: bool,
}

use jobs::JobDispatch;

#[cfg(feature = "geni-api")]
fn active_sessions(jobs: &BTreeMap<u64, JobDispatch>) -> BTreeSet<u64> {
    jobs.values()
        .filter(|job| job.run.state.active())
        .filter_map(|job| job.run.session)
        .collect()
}

struct MeetingQuestion {
    owner: u64,
    meeting: u64,
    text: String,
    connection: String,
    /// The meeting was over when the person asked.
    after: bool,
    /// So much of what was said had no room, of a hundred.
    left_out: Option<u8>,
    /// The recap of a long meeting takes several questions.
    steps: Option<said::Steps>,
    /// Asks for the brief of this version of the meeting. Otherwise the answer joins the private chat.
    #[cfg(feature = "geni-api")]
    brief: Option<u64>,
}

struct Host {
    /// The folder with everything that Togle keeps here.
    data: PathBuf,
    /// For work on its own thread that comes back to this host.
    #[cfg(feature = "geni-api")]
    me: std::sync::Weak<Mutex<Host>>,
    #[cfg(feature = "geni-api")]
    geni_work: geni_work::Work,
    /// Geni sessions that lead other agents.
    #[cfg(feature = "geni-api")]
    leading: geni_sessions::Desk,
    workspace: Workspace,
    checklist: crate::workspace::Checklist,
    instance: [u8; 16],
    update_gate: Option<PathBuf>,
    recovery_pending: bool,
    /// Saved files that this host started without.
    damage: crate::damaged::Damage,
    geni: crate::geni::Geni,
    control: crate::control::Choices,
    #[cfg(feature = "geni-api")]
    checks: checks::Runtime,
    #[cfg(feature = "geni-api")]
    schedule_reviews: schedule_chat::Pending,
    inbox: inbox::Inbox,
    #[cfg(feature = "geni-api")]
    calls: crate::calls::Desk,
    #[cfg(feature = "geni-api")]
    planning: planner::Planning,
    meeting_questions: BTreeMap<u64, MeetingQuestion>,
    #[cfg(feature = "reach-setup")]
    reach_setup: crate::reach_setup::Setup,
    #[cfg(feature = "reach-setup")]
    device_control: crate::reach_setup::Control,
    #[cfg(feature = "reach-setup")]
    task_starts: quick_task::paired::Starts,
    #[cfg(feature = "reach-setup")]
    device_terminals: crate::reach_setup::Terminals,
    #[cfg(feature = "reach-setup")]
    paired_geni: crate::reach_setup::PairedGeni,
    #[cfg(feature = "reach-setup")]
    remote_signins: BTreeMap<PathBuf, crate::codex::device_login::Login>,
    /// When it last looked for work of devices without access.
    #[cfg(feature = "reach-setup")]
    device_check: Instant,
    #[cfg(feature = "voice")]
    voice: crate::voice::Voice,
    #[cfg(feature = "agent-install")]
    installer: crate::install::Installer,
    jobs: BTreeMap<u64, JobDispatch>,
    read_attention: BTreeSet<AttentionId>,
    sessions: BTreeMap<u64, SessionState>,
    terminals: terminals::Terminals,
    saved: Vec<togle_session::Session>,
    /// Saved sessions that are still being read.
    older: ended::Older,
    /// The conversations of the saved sessions, as their agents name them.
    threads: BTreeMap<u64, crate::cli::found::Thread>,
    repairs: BTreeMap<u64, crate::cli::recovery::Proof>,
    cli: BTreeMap<u64, crate::cli::Journal>,
    profiles: Profiles,
    groups: groups::Groups,
    #[cfg(feature = "geni-api")]
    sorting: subjects::Sorting,
    turns: turns::Updates,
    plans: plans::Plans,
    meter: crate::usage::Meter,
    #[cfg(feature = "geni-api")]
    github: crate::github::Lookup,
    sign_ins: BTreeMap<PathBuf, u64>,
    next_session: u64,
    cli_ids: session_ids::CliIds,
    next_client: u64,
    connected: usize,
    windows: window::Windows,
    shutting_down: bool,
}

impl Host {
    fn new(mut workspace: Workspace, root: PathBuf) -> Result<Self> {
        let update_gate = update_gate();
        let recovery_pending = gate_closed(update_gate.as_deref());
        let mut damage = crate::damaged::Damage::open(&root, recovery_pending);
        let (next_session, codex) = crate::codex::saved_sessions(&mut damage)?;
        let mut saved: Vec<togle_session::Session> = Vec::new();
        let mut threads = BTreeMap::new();
        let mut known = BTreeSet::new();
        for (session, thread) in codex
            .into_iter()
            .chain(crate::cli::saved(&root, &mut damage)?)
        {
            if let Some(thread) = thread {
                threads.insert(session.id, thread);
            }
            if known.insert(session.id) {
                saved.push(session);
            }
        }
        // Each of these starts empty when its file is damaged.
        for (name, what) in [
            (groups::FILE, "Groups of agents"),
            (turns::FILE, "Unread sessions"),
            (plans::FILE, "Goals"),
        ] {
            damage.check(root.join(name), what);
        }
        let terminals = terminals::Terminals::new(update_gate.clone());
        if recovery_pending {
            let library = std::env::var_os("TOGLE_GHOSTTY_VT")
                .map(PathBuf::from)
                .context("The staged host needs its Ghostty library")?;
            crate::renderer::check_library(&library)?;
        } else {
            damage.settle();
            damage.also(crate::earlier_data::unread(&root));
            workspace.recover()?;
            damage.add(workspace.take_damaged());
        }
        let mut instance = [0; 16];
        getrandom::fill(&mut instance)
            .map_err(|_| anyhow::anyhow!("Could not identify this Native Dev host"))?;
        #[cfg(feature = "reach-setup")]
        let reach_setup = crate::reach_setup::Setup::new(root.clone());
        let mut host = Self {
            data: root.clone(),
            #[cfg(feature = "geni-api")]
            me: std::sync::Weak::new(),
            #[cfg(feature = "geni-api")]
            geni_work: geni_work::Work::default(),
            #[cfg(feature = "geni-api")]
            leading: geni_sessions::Desk::new(&root),
            workspace,
            checklist: crate::workspace::Checklist::open(&root),
            groups: groups::Groups::new(&root),
            #[cfg(feature = "geni-api")]
            sorting: subjects::Sorting::default(),
            turns: turns::Updates::open(&root),
            plans: plans::Plans::open(&root),
            cli_ids: session_ids::CliIds::new(&root, saved.iter().map(|session| session.id)),
            instance,
            #[cfg(feature = "reach-setup")]
            device_terminals: reach_setup.terminals(),
            #[cfg(feature = "reach-setup")]
            reach_setup,
            #[cfg(feature = "reach-setup")]
            device_control: crate::reach_setup::Control::default(),
            #[cfg(feature = "reach-setup")]
            task_starts: Default::default(),
            #[cfg(feature = "reach-setup")]
            paired_geni: crate::reach_setup::PairedGeni::default(),
            #[cfg(feature = "reach-setup")]
            remote_signins: BTreeMap::new(),
            #[cfg(feature = "reach-setup")]
            device_check: Instant::now(),
            update_gate,
            recovery_pending,
            damage,
            #[cfg(feature = "voice")]
            voice: crate::voice::Voice::new(root.clone()),
            #[cfg(feature = "geni-api")]
            calls: calls::desk(&root),
            #[cfg(feature = "geni-api")]
            planning: planner::Planning::new(&root),
            control: crate::control::Choices::open(&root),
            geni: crate::geni::Geni::new(root),
            #[cfg(feature = "geni-api")]
            checks: checks::Runtime::default(),
            #[cfg(feature = "geni-api")]
            schedule_reviews: Default::default(),
            inbox: inbox::Inbox::default(),
            meeting_questions: BTreeMap::new(),
            #[cfg(feature = "agent-install")]
            installer: crate::install::Installer::default(),
            jobs: BTreeMap::new(),
            read_attention: BTreeSet::new(),
            sessions: BTreeMap::new(),
            terminals,
            saved,
            repairs: BTreeMap::new(),
            older: ended::Older::read(),
            threads,
            cli: BTreeMap::new(),
            profiles: Profiles::default(),
            meter: crate::usage::Meter::default(),
            #[cfg(feature = "geni-api")]
            github: Default::default(),
            sign_ins: BTreeMap::new(),
            next_session,
            next_client: 0,
            connected: 0,
            windows: window::Windows::default(),
            shutting_down: false,
        };
        if !host.recovery_pending {
            host.find_tasks();
        }
        Ok(host)
    }

    #[cfg(feature = "geni-api")]
    fn assistant_phone_busy(&self) -> Result<bool> {
        #[cfg(feature = "reach-setup")]
        return Ok(self.paired_geni.busy(crate::reach_setup::now()?));
        #[cfg(not(feature = "reach-setup"))]
        Ok(false)
    }

    fn admit(&mut self, during_update: bool) -> Result<bool> {
        anyhow::ensure!(!self.shutting_down, "Host is stopping");
        let staged = gate_closed(self.update_gate.as_deref());
        anyhow::ensure!(
            !staged || during_update,
            "Togle is checking an update. Try again in a moment."
        );
        if !staged {
            self.recover_workspace()?;
        }
        Ok(staged)
    }

    fn request(&mut self, client: u64, action: Action) -> Result<Reply> {
        let staged = self.admit(matches!(
            action,
            Action::HostInfo | Action::List | Action::Shutdown
        ))?;
        match action {
            Action::HostInfo => Ok(Reply::HostInfo {
                revision: std::env::var("TOGLE_NATIVE_HOST_REVISION")
                    .unwrap_or_else(|_| "local".into()),
                protocol: VERSION,
                store: crate::workspace::FORMAT,
                earlier_data: crate::earlier_data::copy_of(&self.data),
                damaged: self.damage.news(),
                staged,
                update_review: true,
                task_removal: true,
                inbox_handling: true,
                inbox_discussion: true,
                inbox_notes: true,
                meeting_followups: true,
                letter_suggestions: true,
                paired_project_tasks: cfg!(feature = "reach-setup"),
                paired_services: cfg!(feature = "reach-setup"),
                paired_schedules: cfg!(feature = "reach-setup"),
                service_agents: cfg!(feature = "geni-api"),
                agent_usage: true,
                agent_states: true,
                agent_groups: true,
                linked_agent_tasks: true,
                hand_back: true,
                geni_cancel: cfg!(feature = "geni-api"),
                geni_skills: cfg!(feature = "geni-api"),
                geni_goals: cfg!(feature = "geni-api"),
                geni_checks: cfg!(feature = "geni-api"),
                automatic_tasks: cfg!(feature = "geni-api"),
                task_accounts: true,
                task_changes: true,
                weekly_schedules: true,
                geni_workspace: cfg!(feature = "geni-api"),
                geni_work: cfg!(feature = "geni-api"),
                geni_sessions: cfg!(feature = "geni-api"),
                geni_rooms: false,
                session_tools: cfg!(feature = "geni-api"),
                looks_only: false,
                geni_threads: cfg!(feature = "geni-api"),
                geni_setup: u8::from(cfg!(feature = "geni-api")),
                chat_quotes: true,
                agent_directory: true,
                shell_output: true,
                session_safe_updates: true,
                codex_async_questions: true,
                agent_start: true,
                plans: true,
                saved_calls: cfg!(feature = "geni-api"),
                meeting_planner: cfg!(feature = "geni-api"),
                meeting_reviews: cfg!(feature = "reach-setup"),
                meeting_requests: cfg!(feature = "geni-api"),
                meeting_results: cfg!(feature = "geni-api"),
                source_links: true,
                account_agents: true,
                voice: cfg!(feature = "voice"),
                take_over: true,
                profile_choices: true,
                // Plans and scheduled jobs also use local worker access.
                geni_control: true,
                sign_out: cfg!(feature = "reach-setup"),
                device_names: cfg!(feature = "reach-setup"),
                account_plan: cfg!(feature = "reach-setup"),
            }),
            Action::ReviewHostUpdate => {
                let (_, blockers) = self.update_blockers(client);
                Ok(Reply::HostUpdateReview {
                    host: self.instance,
                    blockers,
                })
            }
            Action::StopUpdateTerminal { host, target } => {
                anyhow::ensure!(
                    host == self.instance,
                    "The host changed. Review the update again."
                );
                let state = self
                    .sessions
                    .get(&target.session)
                    .context("Unknown terminal")?;
                anyhow::ensure!(
                    !state.process.ended() && state.process.session.pid == target.pid,
                    "This terminal is no longer open"
                );
                self.check_update_terminal(state, client)?;
                self.stop_terminal(target.session)
            }
            Action::SeenDamage => {
                self.damage.seen()?;
                Ok(Reply::Ok)
            }
            Action::DeviceSetup => self.device_setup(),
            Action::PairingDevices => {
                #[cfg(feature = "reach-setup")]
                {
                    Ok(Reply::DeviceSetup(self.reach_setup.setup_for_picker(true)?))
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    self.device_setup()
                }
            }
            Action::ReviewServerAssistant { request } => {
                #[cfg(all(feature = "geni-api", feature = "reach-setup"))]
                {
                    let (review, device) =
                        self.reach_setup.server_assistant(request, &self.geni)?;
                    if let Some(phone) = device {
                        self.paired_geni.revoke(&phone);
                        self.geni.revoke_goals(&phone);
                        self.device_access_changed(&phone);
                    }
                    Ok(Reply::ServerAssistant(review))
                }
                #[cfg(not(all(feature = "geni-api", feature = "reach-setup")))]
                {
                    let _ = request;
                    anyhow::bail!("Ask Geni is unavailable")
                }
            }
            Action::ReviewServerSharing { request } => {
                #[cfg(feature = "reach-setup")]
                {
                    let (review, device, revoked) = self.reach_setup.server_sharing(request)?;
                    for view in revoked {
                        self.workspace.pause_from_device(&device, view)?;
                    }
                    self.device_access_changed(&device);
                    Ok(Reply::ServerSharing(review))
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = request;
                    anyhow::bail!("Device connections are unavailable")
                }
            }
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
                    let removed = match &request {
                        togle_session::ManageDevices::Remove { device } => Some(device.clone()),
                        _ => None,
                    };
                    self.reach_setup.manage(request)?;
                    if let Some(device) = removed {
                        self.device_removed(&device);
                    }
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
                    if !enabled {
                        self.workspace.pause_phone_jobs(&device)?;
                    }
                    self.device_access_changed(&device);
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, enabled);
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            Action::SetDeviceChecks { device, enabled } => {
                #[cfg(feature = "reach-setup")]
                {
                    self.reach_setup.set_checks(&device, enabled)?;
                    self.device_access_changed(&device);
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, enabled);
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            Action::SetDeviceGeniHistory { device, enabled } => {
                #[cfg(feature = "reach-setup")]
                {
                    self.reach_setup.set_geni_history(&device, enabled)?;
                    self.paired_geni.revoke(&device);
                    #[cfg(feature = "geni-api")]
                    self.geni.revoke_goals(&device);
                    self.device_access_changed(&device);
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, enabled);
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            Action::SetDeviceGeni { device, enabled } => {
                #[cfg(feature = "reach-setup")]
                {
                    self.reach_setup.set_geni(&device, enabled)?;
                    if !enabled {
                        self.paired_geni.revoke(&device);
                        #[cfg(feature = "geni-api")]
                        self.geni.revoke_goals(&device);
                    }
                    self.device_access_changed(&device);
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, enabled);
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
                    if !enabled {
                        self.workspace.pause_from_device(&device, view)?;
                    }
                    self.device_access_changed(&device);
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = (device, view, enabled);
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            action @ (Action::StartDeviceRead { .. }
            | Action::StartDeviceHistory { .. }
            | Action::StartEarlierPairedChat { .. }
            | Action::StartDeviceChatAction { .. }
            | Action::StartPairedMessage { .. }
            | Action::StartPairedTaskChange { .. }
            | Action::StartPairedPlans { .. }
            | Action::StartPairedAgentUsage { .. }
            | Action::StartPairedService { .. }
            | Action::StartPairedProjectTasks { .. }
            | Action::StartDeviceAgentRequest { .. }
            | Action::EditPairedChatDraft { .. }
            | Action::DeviceRead { .. }
            | Action::OpenPairedTerminal { .. }
            | Action::PairedTerminal { .. }) => {
                #[cfg(feature = "reach-setup")]
                {
                    self.reach_setup.links.ask(client, action)
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = action;
                    anyhow::bail!("Device connections are unavailable")
                }
            }
            action @ (Action::SetProjectSharing { .. } | Action::SetDeviceSharing { .. }) => {
                #[cfg(feature = "reach-setup")]
                {
                    let (device, sharing) = match action {
                        Action::SetDeviceSharing { device, sharing } => (Some(device), sharing),
                        Action::SetProjectSharing { sharing } => (None, sharing),
                        _ => unreachable!(),
                    };
                    let changed = self.reach_setup.set_sharing(device.as_deref(), sharing)?;
                    for device in changed {
                        self.device_control.clear(&device);
                        self.device_terminals.clear(&device);
                        self.clear_paired_grids(&device);
                        self.paired_geni.revoke(&device);
                        #[cfg(feature = "geni-api")]
                        self.geni.revoke_goals(&device);
                    }
                    self.check_device_work();
                    self.device_setup()
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = action;
                    anyhow::bail!("This host has no device controls")
                }
            }
            action @ (Action::SetDeviceChat { .. }
            | Action::SetDeviceTerminal { .. }
            | Action::SetDeviceYolo { .. }) => self.set_device_control(action),
            action @ (Action::SendDeviceCode { .. }
            | Action::VerifyDeviceCode { .. }
            | Action::SignOutDevices
            | Action::JoinDeviceGroup { .. }
            | Action::CreateDeviceGroup { .. }
            | Action::RecoverDeviceGroup { .. }) => self.start_device_setup(action),
            Action::AccountPlan { request } => {
                #[cfg(feature = "reach-setup")]
                {
                    Ok(Reply::AccountPlan(self.reach_setup.plan(request)?))
                }
                #[cfg(not(feature = "reach-setup"))]
                {
                    let _ = request;
                    anyhow::bail!("This host has no Togle account")
                }
            }
            Action::GeniConnection => Ok(Reply::GeniConnection(self.geni.connection()?)),
            Action::GeniConnections { command } => {
                #[cfg(feature = "geni-api")]
                {
                    #[cfg(feature = "voice")]
                    let removes = matches!(
                        command,
                        togle_session::geni_connections::Command::Remove { .. }
                    );
                    #[cfg(feature = "voice")]
                    anyhow::ensure!(
                        !removes || !self.voice.captions_run(),
                        "Stop the live captions before you remove an account."
                    );
                    let phone_busy = self.assistant_phone_busy()?;
                    let codex = crate::local::read_profiles(Provider::Codex)?;
                    let profiles = &mut self.profiles;
                    let view = self
                        .geni
                        .connections(command, phone_busy, &codex, profiles)?;
                    #[cfg(feature = "voice")]
                    if removes {
                        self.voice.account_removed();
                    }
                    Ok(Reply::GeniConnections(view))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = command;
                    anyhow::bail!("AI connections are unavailable on this host.")
                }
            }
            Action::GeniManage { command } => {
                #[cfg(feature = "geni-api")]
                let changes_access = {
                    use togle_session::geni_manage::Command::{Enable, Pause, Workers};
                    matches!(command, Enable { .. } | Pause { .. } | Workers { .. })
                };
                let view = self.control.run(command, crate::workspace::now())?;
                #[cfg(feature = "geni-api")]
                if changes_access {
                    self.settle_letters()?;
                }
                Ok(Reply::GeniManage(Box::new(view)))
            }
            Action::UseGeniProfile { profile } => {
                Ok(Reply::GeniConnection(self.geni.use_profile(profile)?))
            }
            Action::SaveGeniConnection { model, key } => {
                Ok(Reply::GeniConnection(self.geni.save(model, key)?))
            }
            Action::GeniSkills { command } => Ok(Reply::GeniSkills(self.geni.skills(command)?)),
            Action::RenameAssistant { context, change } => {
                #[cfg(feature = "geni-api")]
                {
                    self.geni
                        .rename_assistant(&context, change, self.assistant_phone_busy()?)?;
                    Ok(Reply::GeniConnection(self.geni.connection()?))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, change);
                    anyhow::bail!("Assistant settings are unavailable on this host.")
                }
            }
            Action::PreviousGeniHistory { .. } => {
                anyhow::bail!("Use the local Togle Native Dev conversation transfer.")
            }
            Action::GeniHistory { context, command } => {
                #[cfg(feature = "geni-api")]
                {
                    Ok(Reply::GeniHistory(self.geni.history(&context, command)?))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, command);
                    anyhow::bail!(togle_session::geni_history::UNAVAILABLE)
                }
            }
            Action::GeniThreads { context, command } => {
                #[cfg(feature = "geni-api")]
                {
                    let jobs = self.workspace.assignments();
                    Ok(Reply::GeniThreads(
                        self.geni.threads(&context, command, &jobs)?,
                    ))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, command);
                    anyhow::bail!(togle_session::geni_history::UNAVAILABLE)
                }
            }
            Action::GeniMemory { context, command } => {
                #[cfg(feature = "geni-api")]
                {
                    Ok(Reply::GeniMemory(self.geni.memory(&context, command)?))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, command);
                    anyhow::bail!("Assistant memory is unavailable on this host.")
                }
            }
            Action::GeniModels { context, command } => {
                #[cfg(feature = "geni-api")]
                {
                    let phone_busy = self.assistant_phone_busy()?;
                    Ok(Reply::GeniModels(self.geni.models(
                        &context,
                        command,
                        phone_busy,
                        &mut self.profiles,
                    )?))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, command);
                    anyhow::bail!("Model selection is unavailable on this host.")
                }
            }
            Action::AskGeniWorkspace { .. }
            | Action::AskGeniSkill { .. }
            | Action::AskGeni { .. }
            | Action::AskMeetingGeni { .. }
                if self.control.rests().is_some() =>
            {
                anyhow::bail!(self.control.rests().unwrap_or_default())
            }
            Action::AskGeniWorkspace {
                context,
                folder,
                prompt,
            } => {
                #[cfg(feature = "geni-api")]
                {
                    self.workspace_question(client, context, folder, prompt)
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, folder, prompt);
                    anyhow::bail!("Connect an AI model on the desktop to use Ask Geni.")
                }
            }
            Action::GeniWork {
                context,
                folder,
                request,
            } => {
                #[cfg(feature = "geni-api")]
                {
                    Ok(Reply::GeniWork(
                        self.geni_work(client, context, folder, request)?,
                    ))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, folder, request);
                    anyhow::bail!("Connect an AI model on the desktop to use Ask Geni.")
                }
            }
            Action::GeniSessions { request } => {
                #[cfg(feature = "geni-api")]
                {
                    Ok(Reply::GeniSessions(self.geni_sessions(request)))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = request;
                    anyhow::bail!("Geni sessions are unavailable on this host.")
                }
            }
            Action::GeniRoom { request } => {
                let _ = request;
                anyhow::bail!("Rooms are unavailable on this host.")
            }
            Action::SessionTool { ask } => {
                #[cfg(feature = "geni-api")]
                {
                    Ok(Reply::SessionTool(
                        self.session_tool(&ask.key, ask.call, ask.hints),
                    ))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = ask;
                    anyhow::bail!("Sessions cannot work together on this host.")
                }
            }
            Action::SessionPartners { request } => {
                #[cfg(feature = "geni-api")]
                {
                    Ok(Reply::SessionPartners(self.session_partners(request)))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = request;
                    anyhow::bail!("Sessions cannot work together on this host.")
                }
            }
            Action::StartDeviceGeniSessions { device, request } => {
                #[cfg(all(feature = "geni-api", feature = "reach-setup"))]
                {
                    Ok(Reply::GeniSessions(
                        self.geni_sessions_far(&device, request),
                    ))
                }
                #[cfg(not(all(feature = "geni-api", feature = "reach-setup")))]
                {
                    let _ = (device, request);
                    anyhow::bail!("Geni sessions of a paired computer are unavailable here.")
                }
            }
            Action::GeniChecks {
                context,
                folder,
                command,
            } => {
                #[cfg(feature = "geni-api")]
                {
                    Ok(Reply::GeniChecks(
                        self.task_checks(&context, folder, None, command)?,
                    ))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, folder, command);
                    anyhow::bail!("Automatic tasks are unavailable.")
                }
            }
            Action::GeniGoal { context, command } => {
                #[cfg(feature = "geni-api")]
                {
                    if matches!(command, togle_session::goals::GoalCommand::Send { .. }) {
                        self.lets_agents_work()?;
                    }
                    Ok(Reply::GeniGoal(self.geni.goal(
                        crate::geni::goals::Audience::Desktop(client),
                        context.as_deref(),
                        command,
                        crate::geni::goals::Sessions {
                            journals: &self.cli,
                            groups: self.groups.read()?,
                            active_jobs: active_sessions(&self.jobs),
                        },
                        #[cfg(feature = "reach-setup")]
                        crate::geni::goals::remote::Pairing {
                            setup: &self.reach_setup,
                            origin: None,
                        },
                        &mut self.profiles,
                    )?))
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (context, command);
                    anyhow::bail!("Goals are unavailable on this host.")
                }
            }
            Action::AskGeniSkill {
                at,
                messages,
                context,
                history,
            } => Ok(Reply::GeniTicket(self.geni.ask(
                client,
                crate::geni::ChatOptions::new(history, Some(at)),
                messages,
                crate::geni::AskMode::Desktop,
                Some(&context),
                &mut self.profiles,
            )?)),
            Action::AskGeni {
                mut messages,
                history,
                context,
            } => {
                if context.is_none() && messages.len() > 1 {
                    messages.drain(..messages.len() - 1);
                }
                Ok(Reply::GeniTicket(self.geni.ask(
                    client,
                    crate::geni::ChatOptions::new(history, None),
                    messages,
                    crate::geni::AskMode::Desktop,
                    context.as_deref(),
                    &mut self.profiles,
                )?))
            }
            Action::GeniAnswer { ticket } => self.geni_answer(client, ticket),
            Action::GeniCancel { ticket } => {
                let step = self.step_of(client, ticket);
                self.meeting_questions
                    .retain(|id, question| *id != ticket || question.owner != client);
                self.geni.cancel(client, step);
                Ok(Reply::Ok)
            }
            Action::Attention => Ok(Reply::Attention(self.attention())),
            Action::ReadAttention { ids } => {
                anyhow::ensure!(ids.len() <= MAX_NOTICES, "Too many notices");
                let active: BTreeSet<_> =
                    self.attention().into_iter().map(|item| item.id).collect();
                self.read_attention
                    .extend(ids.into_iter().filter(|id| active.contains(id)));
                Ok(Reply::Ok)
            }
            Action::Tasks => Ok(Reply::Tasks(self.workspace.whole_tasks())),
            Action::TaskChanges { since } => {
                Ok(Reply::TaskChanges(self.workspace.task_changes(since)))
            }
            Action::EarlierRuns { job, before } => Ok(Reply::EarlierRuns(
                self.workspace.earlier_runs(job, before)?,
            )),
            Action::AddRunTask { run } => Ok(Reply::Task(
                self.workspace.add_run_task(run, local::profile_account)?,
            )),
            Action::ForgetSchedule { id } => {
                self.workspace.forget_schedule(id)?;
                Ok(Reply::Ok)
            }
            Action::TaskSuggestions => {
                Ok(Reply::TaskSuggestions(self.workspace.task_suggestions()))
            }
            Action::ResolveTaskSuggestion { id, add } => Ok(Reply::TaskSuggestionResolved {
                task: self.workspace.resolve_task_suggestion(id, add)?,
            }),
            Action::LetterSuggestions => Ok(Reply::LetterSuggestions(
                self.workspace.letter_suggestions(),
            )),
            Action::ResolveLetterSuggestion { id, add } => Ok(Reply::TaskSuggestionResolved {
                task: self.workspace.resolve_letter_suggestion(&id, add)?,
            }),
            Action::ImportMarkdownTasks { source, apply } => {
                self.workspace.import_markdown_tasks(&source, apply)
            }
            Action::PreviousTasks { review } => self.previous_tasks(review.as_deref()),
            Action::StartAgentTask { start } => self.start_agent_task(*start, None),
            Action::Plans { command } => Ok(Reply::Plans(self.plans(command)?)),
            Action::AskWindow { request, program } => {
                let now = Instant::now();
                let open = match request {
                    Some(request) => self.windows.ask(request, program, now),
                    None => self.windows.is_open(now),
                };
                let waits = self.windows.waits();
                Ok(Reply::WindowAsked { open, waits })
            }
            Action::TakeWindowRequest { program } => Ok(Reply::WindowRequest(self.windows.take(
                client,
                program,
                Instant::now(),
            ))),
            Action::SaveTask {
                id,
                version,
                title,
                notes,
                done,
                account,
            } => {
                let task = id.and_then(|id| self.workspace.task(id));
                if let Some(task) = task.filter(|task| task.done != done) {
                    anyhow::ensure!(!self.plans.keep(task.id), togle_session::plans::KEEPS);
                }
                Ok(Reply::Task(
                    self.workspace
                        .save_task_for(id, version, title, notes, done, account)?,
                ))
            }
            Action::RemoveTask {
                id,
                version,
                links_version,
            } => {
                self.workspace.remove_task(id, version, links_version)?;
                Ok(Reply::Ok)
            }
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
                        .find(|item| item.id == session && item.agent_item())
                        .context("Choose a saved agent session")?;
                    if selected.terminal_history() || selected.imported.is_some() {
                        crate::cli::saved_chat(&crate::codex::dev_home()?, session)?;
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
            Action::ScheduledJobs => Ok(Reply::ScheduledJobs(self.listed_jobs())),
            Action::ServiceReports { job } => {
                Ok(Reply::ServiceReports(self.workspace.service_report(job)))
            }
            Action::Inbox { target, command } => Ok(Reply::InboxDiscussion(self.inbox.handle(
                &mut self.workspace,
                &mut self.profiles,
                target,
                command,
            )?)),
            Action::InboxUnread => Ok(Reply::InboxUnread(self.workspace.inbox_unread())),
            Action::SetInboxHandled { update, handled } => {
                let report = self.workspace.set_inbox_handled(update, handled)?;
                Ok(Reply::InboxHandled {
                    report,
                    unread: self.workspace.inbox_unread(),
                })
            }
            Action::Meetings => {
                #[cfg_attr(not(feature = "geni-api"), allow(unused_mut))]
                let mut meetings = self.workspace.meetings();
                #[cfg(feature = "geni-api")]
                self.note_outdated(&mut meetings, false);
                Ok(Reply::Meetings(meetings))
            }
            Action::Meeting { id } => {
                #[cfg_attr(not(feature = "geni-api"), allow(unused_mut))]
                let mut meeting = self.workspace.meeting(id)?;
                #[cfg(feature = "geni-api")]
                self.note_outdated(std::slice::from_mut(&mut meeting), true);
                Ok(Reply::Meeting(meeting))
            }
            Action::Planner { command } => {
                #[cfg(feature = "geni-api")]
                {
                    self.plan(client, command)
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = command;
                    anyhow::bail!("Meetings are planned on the desktop")
                }
            }
            Action::SaveMeetingRecap {
                id,
                version,
                text,
                follow_ups,
            } => {
                self.workspace.meeting(id)?;
                anyhow::ensure!(
                    self.can_review_recap(client, id)?,
                    "Review a finished recording before saving the recap"
                );
                Ok(Reply::Meeting(self.workspace.save_meeting_recap(
                    id,
                    version,
                    text,
                    follow_ups,
                    crate::workspace::now(),
                )?))
            }
            Action::ReleaseMicrophone => {
                #[cfg(feature = "voice")]
                self.voice.release(client);
                Ok(Reply::Ok)
            }
            action @ (Action::MeetingAudio { id }
            | Action::StartMeetingCapture { id, .. }
            | Action::PauseMeetingCapture { id, .. }
            | Action::StopMeetingCapture { id }
            | Action::TranscribeMeetingClip { id, .. }
            | Action::TranscribeMeetingClipLocally { id, .. }
            | Action::MeetingTranscript { id, .. }
            | Action::PlayMeetingClip { id, .. }
            | Action::MeetingTranscriptPage { id, .. }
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
                result,
                apart,
                said_after,
            } => {
                anyhow::ensure!(
                    !self
                        .meeting_questions
                        .values()
                        .any(|question| question.meeting == id),
                    "Geni is already answering in this meeting"
                );
                #[cfg(feature = "geni-api")]
                if include_sources {
                    let meeting = self.workspace.meeting(id)?;
                    self.check_sources(&meeting)?;
                }
                let connection = self.geni.meeting_context()?;
                #[cfg(feature = "geni-api")]
                let closing = self.closing_words(id)?;
                #[cfg(not(feature = "geni-api"))]
                let closing = Vec::new();
                let after = !closing.is_empty();
                let mut messages = self.workspace.meeting_question(
                    id,
                    text.clone(),
                    include_sources,
                    (!apart).then_some(connection.as_str()),
                    closing,
                )?;
                if let Some(source) = result {
                    #[cfg(feature = "geni-api")]
                    self.include_result(id, &source, &mut messages)?;
                    #[cfg(not(feature = "geni-api"))]
                    anyhow::bail!("This host can’t share the result of {source:?}");
                }
                let said = self.said(id, transcript, said_after, live_transcript)?;
                let (left_out, mut steps) = Self::include_said(&said, apart, &mut messages)?;
                let ticket = self.geni.ask(
                    client,
                    crate::geni::ChatOptions::default(),
                    messages,
                    crate::geni::AskMode::Meeting,
                    Some(&connection),
                    &mut self.profiles,
                )?;
                if let Some(steps) = &mut steps {
                    steps.ticket = ticket;
                }
                self.meeting_questions.insert(
                    ticket,
                    MeetingQuestion {
                        owner: client,
                        meeting: id,
                        text,
                        connection,
                        after,
                        left_out,
                        steps,
                        #[cfg(feature = "geni-api")]
                        brief: None,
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
                Ok(Reply::Meeting(meeting))
            }
            Action::Calls { command } => {
                #[cfg(feature = "geni-api")]
                {
                    self.saved_calls(command)
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = command;
                    anyhow::bail!("Saved calls are available on the desktop")
                }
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
                #[cfg(feature = "geni-api")]
                {
                    let mut meeting = self.workspace.meeting(id)?;
                    meeting.sources = sources
                        .iter()
                        .filter_map(|id| available.get(id).map(|(source, _)| source.clone()))
                        .collect();
                    self.check_sources(&meeting)?;
                }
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
                #[cfg(feature = "geni-api")]
                {
                    let meeting = self.workspace.meeting(id)?;
                    self.check_sources(&meeting)?;
                }
                let job = self
                    .workspace
                    .prepare_meeting(id, version, profile, folder)?;
                let now = crate::workspace::now();
                let run = self.dispatch_job(job.id, job.version, now, false, None)?;
                if run.state.active() {
                    self.workspace.withdraw_preparation(id)?;
                }
                Ok(Reply::JobRun(run))
            }
            Action::ShareMeetingPreparation {
                id,
                version,
                share,
                text,
            } => {
                #[cfg(feature = "geni-api")]
                {
                    let mut asked = self.meeting_questions.values();
                    anyhow::ensure!(
                        !share || !asked.any(|one| one.meeting == id && one.brief.is_some()),
                        crate::workspace::BRIEF_COMES
                    );
                }
                Ok(Reply::Meeting(
                    self.workspace.share_preparation(id, version, share, text)?,
                ))
            }
            Action::ShareMeetingChat { .. } | Action::AllowDeviceCaptions { .. } => {
                anyhow::bail!("Live meeting support is available on desktop")
            }
            Action::AllowDevicePreparation { id, version, allow } => {
                let review = if allow {
                    let job = self.workspace.preparation_job(id).context(
                        "Prepare this calendar meeting before allowing a paired request",
                    )?;
                    Some(jobs::preparation_key(job)?)
                } else {
                    None
                };
                Ok(Reply::Meeting(
                    self.workspace
                        .allow_device_preparation(id, version, review)?,
                ))
            }
            Action::ServiceAgent { folder, request } => {
                #[cfg(feature = "geni-api")]
                {
                    self.local_service_agent(folder, request)
                }
                #[cfg(not(feature = "geni-api"))]
                {
                    let _ = (folder, request);
                    Ok(Reply::ServiceAgent(
                        togle_session::service_agents::Response::Unavailable,
                    ))
                }
            }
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
            Action::DisconnectCalendar { connection } => {
                #[cfg(feature = "voice")]
                let recording = self.voice.recording_meeting();
                #[cfg(not(feature = "voice"))]
                let recording = None;
                self.workspace.disconnect_calendar(connection, |id| {
                    recording == Some(id)
                        || self.jobs.values().any(|job| job.meeting == Some(id))
                        || self
                            .meeting_questions
                            .values()
                            .any(|question| question.meeting == id)
                })?;
                Ok(Reply::Ok)
            }
            Action::SaveScheduledJob {
                id,
                version,
                schedule,
            } => {
                anyhow::ensure!(schedule.meeting.is_none(), "Prepare the job from Calendar");
                local::scheduled_profile(&schedule.profile)?;
                // It would only skip each of its times.
                anyhow::ensure!(
                    schedule.service.is_some()
                        || togle_session::AgentProfile::supports_recurring_checks(
                            &schedule.profile
                        ),
                    togle_session::schedules::NEEDS_READING
                );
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
            } => Ok(Reply::ScheduledJob(self.enable_schedule(
                id,
                version,
                enabled,
                crate::workspace::now(),
            )?)),
            Action::RemoveScheduledJob { id, version } => {
                self.workspace.remove_job(id, version)?;
                Ok(Reply::Ok)
            }
            Action::OpenAccountAgent { job, again } => {
                let held = self.account_view(job)?.map(account_agents::Held::ask);
                self.open_account_agent(job, again, held)
            }
            Action::AccountAgents => Ok(Reply::AccountAgents(self.account_agent_rows())),
            Action::ChooseSourceLink {
                job,
                version,
                offer,
                key,
            } => self.choose_source_link(job, version, &offer, &key),
            Action::EndChecks { id, version } => {
                self.workspace.end_checks(id, version)?;
                Ok(Reply::Ok)
            }
            Action::RunScheduledJob { id, version } => {
                self.workspace.check_manual_job(id)?;
                Ok(Reply::JobRun(self.dispatch_job(
                    id,
                    version,
                    crate::workspace::now(),
                    false,
                    None,
                )?))
            }
            Action::AgentTurnSeen {
                session,
                pid,
                version,
            } => {
                if self
                    .cli
                    .get(&session)
                    .is_some_and(|journal| journal.session.pid == pid)
                {
                    self.turns.seen(session, version);
                }
                Ok(Reply::Ok)
            }
            Action::AgentGroups { known } => {
                let groups = self.groups.read()?;
                Ok(if Some(groups.version) == known {
                    Reply::Ok
                } else {
                    Reply::AgentGroups(groups.clone())
                })
            }
            Action::ChangeAgentGroups { version, change } => {
                if let togle_session::GroupChange::SortSubjects {
                    context: Some(context),
                } = &change
                {
                    anyhow::ensure!(
                        !context.is_empty()
                            && self.geni.connection()?.context.as_ref() == Some(context),
                        "The AI connection changed. Check it under Settings → Account & plan before turning on sorting."
                    );
                }
                let sessions = self.list_sessions();
                #[cfg(feature = "geni-api")]
                let reset = matches!(change, togle_session::GroupChange::SortSubjects { .. });
                let updated = self.groups.change(version, change, &sessions)?;
                #[cfg(feature = "geni-api")]
                if reset {
                    self.sorting.clear();
                }
                Ok(Reply::AgentGroups(updated))
            }
            Action::AgentUsage => Ok(Reply::AgentUsage(self.meter.look())),
            Action::LocalSetup => Ok(Reply::LocalSetup(self.local_setup()?)),
            action @ (Action::AgentDirectory
            | Action::SaveAgentProgram { .. }
            | Action::ListAgent { .. }
            | Action::StartAgentProgram { .. }
            | Action::TypeAgentTask { .. }) => self.agent_programs(action),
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
                Ok(Reply::Profile(self.save_profile(provider, id, &name)?))
            }
            Action::DeleteProfile { profile } => {
                let home = local::home(profile.provider, &profile.id)?;
                self.ensure_sign_in_idle(&home)?;
                let key = profile.schedule_key();
                let jobs = self.workspace.scheduled_jobs(crate::workspace::now());
                anyhow::ensure!(
                    !jobs.jobs.iter().any(|job| job.schedule.profile == key),
                    "Move scheduled jobs to another profile before deleting this one."
                );
                // Last, because it ends the resting account terminals.
                self.ensure_profile_idle(&home)?;
                local::delete_profile(&self.data, &profile)?;
                self.workspace
                    .forget_account_agents(profile.provider, &profile.id)?;
                Ok(Reply::LocalSetup(self.local_setup()?))
            }
            Action::ChooseProfile {
                provider,
                id,
                choice,
            } => {
                local::offers::choose(provider, &id, choice)?;
                Ok(Reply::LocalSetup(self.local_setup()?))
            }
            Action::LaunchProfile {
                provider,
                id,
                folder,
            } => self.launch_profile(provider, id, folder),
            Action::SignInCodex { id, device_code } => {
                let mut args = vec!["login".to_owned()];
                if device_code {
                    args.push("--device-auth".into());
                }
                self.sign_in(Provider::Codex, &id, args)
            }
            Action::SignInProfile { provider, id } => {
                let args: &[&str] = match provider {
                    Provider::Codex | Provider::Grok | Provider::Antigravity => &["login"],
                    Provider::Claude => &["auth", "login"],
                    Provider::Hermes => &["setup"],
                };
                self.sign_in(
                    provider,
                    &id,
                    args.iter().map(|arg| (*arg).to_owned()).collect(),
                )
            }
            Action::StartProjectShell { folder, title } => {
                self.start_shell(folder, title.as_deref().unwrap_or_default())
            }
            Action::Start {
                program,
                args,
                folder,
            } => self.start(program, args, folder, None, None),
            Action::OpenShell { parent } => self.open_shell(parent),
            Action::StartCodex {
                program,
                profile,
                folder,
            } => {
                // The command-line diagnostic accepts an unlisted home created
                // by codex-login. Never overwrite an existing profile record.
                let account = local::account(Provider::Codex, &profile)?;
                let id = profile.to_ascii_lowercase();
                let profile = if account.notes.join("togle-profile.json").try_exists()? {
                    local::profile(Provider::Codex, &id)?
                } else {
                    account.prepare()?;
                    togle_session::AgentProfile {
                        provider: Provider::Codex,
                        id,
                        name: profile,
                    }
                };
                self.launch_cli(profile, program, folder)
            }
            Action::ResumeCli { session } => self.resume_cli(session, Vec::new()),
            #[cfg(windows)]
            Action::LocalConsole { .. } => unreachable!("resolved outside the host lock"),
            Action::ResumeCodex { .. } | Action::TakeOver { .. } | Action::ChatPicture { .. } => {
                anyhow::bail!("Continue the saved conversation from this computer")
            }
            Action::CodexChat { session } => {
                let mut chat = if let Some(agent) = self.cli.get(&session) {
                    agent.chat()
                } else if let Some(batch) = self.jobs.values().find_map(|job| {
                    job.batch
                        .as_ref()
                        .filter(|batch| batch.archived() && batch.session().id == session)
                }) {
                    batch.chat()
                } else if self.saved.iter().any(|item| {
                    item.id == session
                        && (item.terminal_history()
                            || item.imported.is_some() && item.codex_profile.is_none())
                }) || self.outside(session)?
                {
                    crate::cli::saved_chat(&crate::codex::dev_home()?, session)?
                } else {
                    crate::codex::saved_chat(session)?
                };
                if chat.disconnected {
                    self.task_history(session, &mut chat);
                }
                if let Some(account) = self.account_of(session) {
                    self.meter.complete(&mut chat.usage, &account);
                }
                Ok(Reply::Chat(chat))
            }
            Action::EarlierChat { session, before } => {
                let page = if let Some(agent) = self.cli.get(&session) {
                    agent.earlier(&before)?
                } else if self.saved.iter().any(|item| {
                    item.id == session && (item.terminal_history() || item.imported.is_some())
                }) || self.outside(session)?
                {
                    crate::cli::earlier_saved_chat(&crate::codex::dev_home()?, session, &before)?
                } else {
                    anyhow::bail!("Open the saved conversation to load its history");
                };
                Ok(Reply::EarlierChat(page))
            }
            Action::CodexSend {
                session,
                text,
                quote,
                draft_version,
            } => {
                self.ensure_job_idle(session)?;
                self.journal(session)?
                    .send_or_wait(text, draft_version, quote, false)?;
                Ok(Reply::Queued)
            }
            Action::InterruptAndSend {
                session,
                text,
                quote,
                draft_version,
            } => {
                self.ensure_job_idle(session)?;
                self.journal(session)?
                    .send_or_wait(text, draft_version, quote, true)?;
                Ok(Reply::Queued)
            }
            Action::ControlTurn { session, control } => {
                self.ensure_job_idle(session)?;
                Ok(match self.journal(session)?.control(control)? {
                    Some(draft) => Reply::Draft(draft),
                    None => Reply::Ok,
                })
            }
            Action::SendChatImage { .. }
            | Action::QueueAgentTask { .. }
            | Action::CodexAnswer { .. }
            | Action::FinishAgent { .. } => {
                anyhow::bail!("This request waits beside the session table.")
            }
            Action::CodexDraft {
                session,
                text,
                quote,
                version,
            } => {
                let draft = self.journal(session)?.draft(text, quote, version)?;
                Ok(Reply::Draft(draft))
            }
            action @ (Action::StartDictation { session }
            | Action::FinishDictation { session, .. }
            | Action::Dictation { session }) => self.dictation(client, session, action),
            Action::Voice(command) => self.voice(client, command),
            Action::AddCodexImage {
                session,
                source,
                version,
            } => {
                let draft = self.journal(session)?.attach_image(&source, version)?;
                Ok(Reply::Draft(draft))
            }
            Action::SaveCopiedImage {
                session,
                image,
                destination,
            } => {
                crate::cli::save_copied_image(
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
                let draft = self.journal(session)?.remove_image(image, version)?;
                Ok(Reply::Draft(draft))
            }
            Action::RemoveCodexMessage { session, message } => {
                self.journal(session)?.remove(message)?;
                Ok(Reply::Ok)
            }
            Action::CodexDecide {
                session,
                request,
                allow,
                always,
                mark,
            } => {
                self.journal(session)?
                    .decide_seen(request, mark.as_deref(), allow, always)?;
                Ok(Reply::Ok)
            }
            Action::SetCodexYolo {
                session,
                enabled,
                version,
                seen,
            } => {
                let journal = self.journal(session)?;
                match seen.filter(|_| enabled) {
                    Some(seen) => journal.enable_yolo(version, &seen)?,
                    None => journal.set_yolo(enabled, version)?,
                }
                Ok(Reply::Ok)
            }
            Action::CodexInterrupt { session } => {
                self.journal(session)?
                    .control(togle_session::TurnControl::Stop)?;
                Ok(Reply::Ok)
            }
            Action::OpenCodexTerminal { session } => self.open_agent_terminal(session),
            Action::List => {
                let mut rows = self.list_sessions();
                for row in &mut rows {
                    self.turns.mark(row);
                }
                Ok(Reply::Sessions(ended::fitting(rows)))
            }
            Action::Read { session, after } => {
                Ok(Reply::Output(self.session(session)?.process.read(after)?))
            }
            Action::Screen {
                session,
                revision,
                history_rows,
                packed,
                ..
            } => {
                let screen = self
                    .session(session)?
                    .process
                    .screen(revision, history_rows)?;
                Ok(match screen {
                    Some(screen) => Reply::Screen(screen.sent(packed)),
                    None => Reply::ScreenUnavailable,
                })
            }
            request @ (Action::ShellOutput { .. }
            | Action::PortConflict { .. }
            | Action::TypeFreePort { .. }) => self.terminals.shell_request(client, request),
            Action::HandBackAgent { session, pid } => {
                let program = std::env::current_exe()?;
                anyhow::ensure!(
                    program.is_absolute() && program.is_file(),
                    "The host executable is unavailable"
                );
                let state = self.claimable(session, client, Some(pid))?;
                let _ = state.entry.hold().release(client);
                Ok(Reply::AttachProgram(program))
            }
            Action::AttachAgent { session, pid } => self.acquire(session, client, Some(pid)),
            Action::Acquire { session } => self.acquire(session, client, None),
            Action::Release { session } => {
                self.session(session)?.entry.hold().release(client)?;
                Ok(Reply::Ok)
            }
            Action::Input {
                session,
                sequence,
                bytes,
            } => {
                if bytes.contains(&b'\r')
                    && let Some(agent) = self.cli.get(&session)
                {
                    agent.person_acts();
                }
                let state = self.session(session)?;
                let send = |bytes| state.process.send(bytes);
                let mut hold = state.entry.hold();
                state.process.types_on(hold.local_grid(client, None));
                hold.send(client, sequence, bytes, send)
            }
            Action::Resize {
                session,
                cols,
                rows,
                ..
            } => {
                terminals::check_size(cols, rows)?;
                let state = self.writer(session, client)?;
                let now = Instant::now();
                let ((cols, rows), others) = {
                    let mut hold = state.entry.hold();
                    (
                        hold.set_local_grid_at(client, (cols, rows), now),
                        hold.other_sizes_at(now),
                    )
                };
                state.process.set_other_sizes(others);
                state.process.resize(cols, rows)?;
                Ok(Reply::Ok)
            }
            Action::ClearGrid { session } => {
                if let Some(state) = self.sessions.get(&session)
                    && !state.process.ended()
                {
                    let now = Instant::now();
                    let others = {
                        let mut hold = state.entry.hold();
                        hold.leave_local_grid_at(client, now);
                        hold.other_sizes_at(now)
                    };
                    state.process.set_other_sizes(others);
                }
                Ok(Reply::Ok)
            }
            Action::Stop { session } => {
                self.writer(session, client)?;
                self.stop_terminal(session)
            }
            Action::EndCommands { session } => {
                let agent = self.cli.get(&session);
                let agent = agent.context("This session has no attached agent")?;
                Ok(Reply::CommandsEnded(agent.end_commands()?))
            }
            Action::Shutdown => {
                // Nobody types between this check and the end.
                self.terminals.close(true);
                if let (Some(reason), _) = self.update_blockers(client) {
                    self.terminals.close(false);
                    anyhow::bail!("{reason}");
                }
                self.shutting_down = true;
                // An older version reads one file only.
                let _ = self.workspace.settle();
                self.cli.clear();
                self.profiles.stop_all();
                Ok(Reply::Ok)
            }
        }
    }

    pub(super) fn settle_terminal_sizes(&mut self) {
        let now = Instant::now();
        for (&id, state) in &self.sessions {
            if state.process.ended() {
                continue;
            }
            let (target, others) = {
                let mut hold = state.entry.hold();
                #[cfg(feature = "reach-setup")]
                hold.reconcile_paired(&self.device_terminals.active_devices(id), now);
                #[cfg(not(feature = "reach-setup"))]
                let _ = id;
                let pruned = hold.prune_at(now);
                let target = pruned.then(|| hold.target_size_at(now)).flatten();
                (target, hold.other_sizes_at(now))
            };
            state.process.set_other_sizes(others);
            if let Some((cols, rows)) = target {
                let _ = state.process.resize_changed(cols, rows);
            }
        }
    }

    fn stop_terminal(&mut self, session: u64) -> Result<Reply> {
        let state = self.session(session)?;
        state.process.stop()?;
        state.entry.hold().clear_all();
        Ok(Reply::Ok)
    }

    fn check_update_terminal(&self, state: &SessionState, client: u64) -> Result<()> {
        let session = state.process.session.id;
        self.ensure_job_idle(session)?;
        anyhow::ensure!(
            !state.entry.hold().has_other_local_viewer(client),
            "Another window holds terminal input"
        );
        #[cfg(feature = "reach-setup")]
        anyhow::ensure!(
            !self
                .device_terminals
                .has_live_lease(session, crate::reach_setup::now()?),
            "A paired device is using this terminal"
        );
        let prompt = self
            .cli
            .get(&session)
            .map(|journal| journal.check_update_idle())
            .transpose()?;
        anyhow::ensure!(
            state.process.idle_for_update(prompt),
            "This terminal still has an active agent or unfinished input"
        );
        Ok(())
    }

    fn update_blockers(&mut self, client: u64) -> (Option<&'static str>, Vec<UpdateBlocker>) {
        let mut reason = None;
        let mut blockers = Vec::new();
        let mut add =
            |message: &'static str, title, folder, review: Option<Result<UpdateTerminal>>| {
                reason.get_or_insert(message);
                let (terminal, reason) = match review {
                    Some(Ok(target)) => (Some(target), None),
                    Some(Err(error)) => (None, Some(error.to_string())),
                    None => (None, Some(message.to_owned())),
                };
                blockers.push(UpdateBlocker {
                    title,
                    folder,
                    terminal,
                    reason,
                });
            };
        #[cfg(feature = "reach-setup")]
        if self.reach_setup.busy() || self.reach_setup.inviting() {
            let message = "Device pairing is still in progress";
            add(message, "Device pairing".into(), None, None);
        }
        #[cfg(feature = "reach-setup")]
        if self
            .remote_signins
            .values_mut()
            .any(crate::codex::device_login::Login::active)
        {
            let message = "Codex sign-in is still in progress";
            add(message, "Codex sign-in".into(), None, None);
        }
        #[cfg(feature = "agent-install")]
        if self.installer.busy() {
            let message = "An agent installation is running";
            add(message, "Agent installation".into(), None, None);
        }
        #[cfg(feature = "voice")]
        if self.voice.busy() {
            let message = "Meeting audio is still in progress";
            add(message, "Meeting audio".into(), None, None);
        }
        #[cfg(feature = "geni-api")]
        if self.calls.store.running().is_some() {
            add(
                "A call is being written down",
                "Call notes".into(),
                None,
                None,
            );
        } else if self.calls.busy() {
            add(
                "Meeting notes are being written",
                "Meeting notes".into(),
                None,
                None,
            );
        }
        #[cfg(feature = "geni-api")]
        if self.planning.calendars.busy() {
            add("A calendar is being changed", "Calendar".into(), None, None);
        }
        if self.inbox.busy() {
            add(
                "An Inbox agent is still answering",
                "Inbox reply".into(),
                None,
                None,
            );
        }
        if self.geni.busy() {
            let message = "Geni is still answering";
            add(message, "Geni reply".into(), None, None);
        }

        let active_sessions = "Host has active sessions";
        // A resting account terminal opens again after the update.
        let resting: BTreeSet<_> = self
            .sessions
            .iter()
            .filter(|(_, state)| state.process.session.account_agent)
            .map(|(&id, _)| id)
            .filter(|&id| self.rests_for_good(id, true))
            .collect();
        for state in self
            .sessions
            .values()
            .filter(|state| !state.process.ended())
            .filter(|state| !resting.contains(&state.process.session.id))
        {
            let session = &state.process.session;
            let terminal = self
                .check_update_terminal(state, client)
                .map(|()| UpdateTerminal {
                    session: session.id,
                    pid: session.pid,
                });
            // Keep siblings identifiable even when two agents have the same
            // profile and working directory. The stop target is still the
            // individual process above, never the entire group.
            let mut title = match session.parent {
                Some(parent) => format!("Session {parent}"),
                None => format!("Terminal {}", session.id),
            };
            if let Some(label) = &session.label {
                title.push_str(" · ");
                title.push_str(label);
            }
            add(
                active_sessions,
                title,
                Some(session.folder.clone()),
                Some(terminal),
            );
        }
        if !self.jobs.is_empty() {
            let schedules = self.workspace.scheduled_jobs(crate::workspace::now());
            for job in self.jobs.values() {
                let scheduled = schedules
                    .jobs
                    .iter()
                    .find(|schedule| schedule.id == job.job);
                let title = scheduled
                    .map_or_else(|| "Scheduled run".into(), |job| job.schedule.title.clone());
                let folder = scheduled.map(|job| job.schedule.folder.clone());
                add(active_sessions, title, folder, None);
            }
        }
        (reason, blockers)
    }

    fn device_setup(&mut self) -> Result<Reply> {
        #[cfg(feature = "reach-setup")]
        let setup = self.reach_setup.status()?;
        #[cfg(not(feature = "reach-setup"))]
        let setup = togle_session::DeviceSetup {
            name: crate::computer::name(),
            ..Default::default()
        };
        Ok(Reply::DeviceSetup(setup))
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
            #[cfg(feature = "geni-api")]
            if !enabled {
                self.geni.revoke_goals(&device);
            }
            self.device_control.clear(&device);
            self.device_terminals.clear(&device);
            self.clear_paired_grids(&device);
            self.device_access_changed(&device);
            self.device_setup()
        }
        #[cfg(not(feature = "reach-setup"))]
        {
            let _ = action;
            anyhow::bail!("This host has no device controls")
        }
    }

    /// Limit phone review links and read receipts to the same live roots
    /// as the shared Agents list. A shell, a job or a similarly named item
    /// in another project cannot stand in for the master.
    #[cfg(feature = "reach-setup")]
    fn device_notices(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        sessions: &[togle_session::Session],
    ) -> BTreeMap<u64, togle_session::DeviceNotice> {
        let waiting: BTreeSet<_> = sessions
            .iter()
            .filter(|session| {
                session.waiting > 0
                    && !session.ended
                    && session.agent_item()
                    && crate::reach_setup::in_scope(session, folder)
            })
            .map(|session| session.id)
            .collect();
        let mut notices = BTreeMap::new();
        if !waiting.is_empty() {
            for alert in self.attention() {
                if waiting.contains(&alert.id.session) {
                    notices
                        .entry(alert.id.session)
                        .or_insert(togle_session::DeviceNotice {
                            id: alert.id,
                            question: alert.question,
                            unread: alert.unread,
                        });
                }
            }
        }
        notices
    }

    #[cfg(feature = "reach-setup")]
    fn device_request(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        book: &togle_native_reach::Roster,
        device: &str,
        connection: &str,
        request: serde_json::Value,
    ) -> Result<crate::reach_setup::Unsent> {
        if togle_native_reach::check_device_protocol(&request).is_err() {
            return Ok(serde_json::json!({"kind": "native-update-required"}).into());
        }
        anyhow::ensure!(
            !self.shutting_down && !gate_closed(self.update_gate.as_deref()),
            "The native host is restarting"
        );
        self.recover_workspace()?;
        let now = crate::reach_setup::now()?;
        let pass = book
            .trusted(device, now)
            .context("This device’s access has ended")?;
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
        if request["kind"] == "terminal-request" {
            let terminal = self.reach_setup.access.terminal(book, pass)?;
            let yolo = self.reach_setup.access.yolo(book, pass)?;
            let agent_usage = self
                .reach_setup
                .access
                .project(book, pass, folder, togle_session::WorkspaceView::AgentUsage)
                .unwrap_or(false);
            return self.paired_terminal(folder, &context, request, terminal, yolo, agent_usage);
        }
        self.device_answer(folder, context, request).map(Into::into)
    }

    /// The answer to all that is not about the screen of a terminal.
    #[cfg(feature = "reach-setup")]
    fn device_answer(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        context: crate::reach_setup::Peer<'_>,
        request: serde_json::Value,
    ) -> Result<Vec<serde_json::Value>> {
        let crate::reach_setup::Peer {
            book, pass, now, ..
        } = context;
        #[cfg(feature = "geni-api")]
        if request["kind"] == "native-goal-sources" {
            let id = request["n"]
                .as_str()
                .filter(|s| s.len() == 24)
                .context("Missing goal request ID")?;
            let response = self
                .goal_request(folder, &context, &request)
                .unwrap_or(crate::geni::goals::peer::Report::Denied);
            return Ok(vec![
                serde_json::json!({"kind":"native-goal-sources-report","n":id,"response":response}),
            ]);
        }
        if request["kind"] == "native-geni" {
            let id = request["n"]
                .as_str()
                .context("Missing Ask Geni request ID")?;
            let request_of = &request["request"];
            let sends = request_of["operation"] == "goal" && request_of["command"]["op"] == "send";
            let held = self.control.read_only().filter(|_| sends);
            if let Some(why) = self.control.rests().or(held) {
                let response = togle_session::DeviceGeniResult::Error {
                    message: why.into(),
                };
                return Ok(vec![serde_json::json!({
                    "kind": "native-geni-report", "n": id, "response": response,
                })]);
            }
            #[cfg(feature = "geni-api")]
            if request["request"]["operation"] == "checks" {
                let result = self.device_checks(folder, &context, &request);
                let response =
                    result.unwrap_or_else(|error| togle_session::DeviceGeniResult::Error {
                        message: crate::reach_setup::redacted(&error.to_string(), 200),
                    });
                return Ok(vec![serde_json::json!({
                    "kind": "native-geni-report", "n": id, "response": response,
                })]);
            }
            #[cfg(feature = "geni-api")]
            if request["request"]["operation"] == "work" {
                let result = self.device_work(folder, &context, &request);
                let response =
                    result.unwrap_or_else(|error| togle_session::DeviceGeniResult::Error {
                        message: crate::reach_setup::redacted(&error.to_string(), 200),
                    });
                return Ok(vec![serde_json::json!({
                    "kind": "native-geni-report", "n": id, "response": response,
                })]);
            }
            #[cfg(feature = "geni-api")]
            if request["request"]["operation"] == "team" {
                let result = self.device_team(folder, &context, &request);
                let response =
                    result.unwrap_or_else(|error| togle_session::DeviceGeniResult::Error {
                        message: crate::reach_setup::redacted(&error.to_string(), 200),
                    });
                return Ok(vec![serde_json::json!({
                    "kind": "native-geni-report", "n": id, "response": response,
                })]);
            }
            let reading = request["request"]["operation"] == "read_attention";
            #[cfg(feature = "geni-api")]
            let plan = self
                .paired_geni
                .workspace_plan(&context, &request["request"]);
            #[cfg(feature = "geni-api")]
            let mut work = None;
            #[cfg(feature = "geni-api")]
            let question = if request["request"]["operation"] == "workspace" {
                let prompt = serde_json::from_value::<togle_session::geni_workspace::Prompt>(
                    request["request"]["prompt"].clone(),
                )
                .ok()
                .filter(|prompt| prompt.text.len() <= 8000);
                let question = prompt
                    .as_ref()
                    .and_then(|prompt| self.phone_purpose(&context.pass.keys.device, prompt));
                if let Some(prompt) = prompt.filter(|prompt| prompt.work && question.is_none()) {
                    work = self.device_work_job(folder, &context, &prompt.text)?;
                }
                question
            } else {
                None
            };
            #[cfg(feature = "geni-api")]
            let activity = question
                .as_ref()
                .is_some_and(|q| matches!(q.purpose, crate::geni::workspace::Purpose::Activity));
            #[cfg(not(feature = "geni-api"))]
            let activity = false;
            let sessions = if reading || request["request"]["operation"] == "activity" || activity {
                self.list_sessions()
            } else {
                Vec::new()
            };
            let notices = if reading {
                self.device_notices(folder, &sessions)
            } else {
                BTreeMap::new()
            };
            #[cfg(feature = "geni-api")]
            let checking_schedule = plan.as_ref().is_some_and(|(scope, plan)| {
                self.checking_phone_schedule(folder, &context, scope, plan)
            });
            let response = self.paired_geni.reply(
                &mut self.reach_setup,
                folder,
                &context,
                crate::reach_setup::Assistant {
                    #[cfg(feature = "geni-api")]
                    checking_schedule,
                    #[cfg(feature = "geni-api")]
                    question,
                    #[cfg(feature = "geni-api")]
                    work,
                    geni: &mut self.geni,
                    #[cfg(feature = "geni-api")]
                    goal_sessions: if request["request"]["operation"] == "goal" {
                        self.groups
                            .read()
                            .ok()
                            .map(|groups| crate::geni::goals::Sessions {
                                journals: &self.cli,
                                groups,
                                active_jobs: active_sessions(&self.jobs),
                            })
                    } else {
                        None
                    },
                    profiles: &mut self.profiles,
                    workspace: &self.workspace,
                    sessions,
                    notices,
                    read: &mut self.read_attention,
                },
                &request,
            );
            #[cfg(feature = "geni-api")]
            let response = match (response, plan) {
                (Ok(togle_session::DeviceGeniResult::Answer { text, .. }), Some((_, plan))) => {
                    self.phone_workspace_answer(folder, &context, plan, text)
                }
                (other, _) => other,
            };
            let response =
                response.unwrap_or_else(|error| togle_session::DeviceGeniResult::Error {
                    message: crate::reach_setup::redacted(&error.to_string(), 200),
                });
            return Ok(vec![serde_json::json!({
                "kind": "native-geni-report", "n": id, "response": response,
            })]);
        }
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
        #[cfg(feature = "geni-api")]
        if request["kind"] == "native-meeting-change" {
            let id = request["n"]
                .as_str()
                .context("Missing meeting request ID")?;
            let response = self
                .device_meeting_change(folder, &context, &request)
                .unwrap_or_else(|error| {
                    togle_session::planner::phone::DeviceMeetingChanged::Refused(
                        crate::reach_setup::redacted(&error.to_string(), 200),
                    )
                });
            return Ok(vec![serde_json::json!({
                "kind": "native-meeting-change-report", "n": id, "response": response,
            })]);
        }
        if request["kind"] == "native-meeting-captions" {
            let id = request["n"]
                .as_str()
                .context("Missing caption request ID")?;
            return Ok(vec![serde_json::json!({
                "kind": "native-meeting-captions-report", "n": id, "response": { "result": "unavailable" },
            })]);
        }
        let terminal = self.reach_setup.access.terminal(book, pass)?;
        if request["kind"] == "act"
            && matches!(
                request["act"]["what"].as_str(),
                Some("continue-cli" | "take-over-cli")
            )
        {
            return Ok(vec![
                self.continue_from_device(folder, &context, &request, terminal),
            ]);
        }
        #[cfg(feature = "geni-api")]
        if request["kind"] == "native-service-agent" {
            return Ok(vec![self.paired_service_agent(folder, &context, &request)?]);
        }
        if request["kind"] == "native-inbox" {
            return Ok(vec![self.paired_inbox(folder, &context, &request)?]);
        }
        if request["kind"] == "native-plans" {
            return Ok(vec![self.paired_plans(folder, &context, &request)?]);
        }
        #[cfg(feature = "geni-api")]
        if request["kind"] == "native-start-task" {
            return Ok(vec![self.start_phone_task(folder, &context, &request)?]);
        }
        #[cfg(feature = "geni-api")]
        if request["kind"] == "native-manage-schedule" {
            return Ok(vec![self.manage_schedule(folder, &context, &request)?]);
        }
        #[cfg(feature = "geni-api")]
        if request["kind"] == "native-create-schedule" {
            return Ok(vec![self.create_schedule(folder, &context, &request)?]);
        }
        if request["kind"] == "native-schedule-change" {
            return Ok(vec![self.paired_schedule(folder, &context, &request)?]);
        }
        if request["kind"] == "native-schedule-runs" {
            return Ok(vec![self.paired_schedule_runs(folder, &context, &request)?]);
        }
        if request["kind"] == "native-add-task" {
            return Ok(vec![self.add_phone_task(folder, &context, &request)?]);
        }
        if request["kind"] == "native-task-change" {
            let epoch = self.reach_setup.access.task_epoch(book, pass, folder)?;
            let sessions = self.list_sessions();
            return Ok(vec![crate::reach_setup::change_task(
                &mut self.workspace,
                &sessions,
                folder,
                epoch.as_deref(),
                |task| self.plans.keep(task),
                now,
                &request,
            )?]);
        }
        let view = match request["kind"].as_str() {
            Some("project-tasks") => Some(togle_session::WorkspaceView::Tasks),
            Some("project-inbox") => Some(togle_session::WorkspaceView::Inbox),
            Some("project-calendar") => Some(togle_session::WorkspaceView::Calendar),
            _ => None,
        };
        if let Some(view) = view {
            let permitted = self.reach_setup.access.project(book, pass, folder, view)?;
            let edit_epoch = match view {
                togle_session::WorkspaceView::Tasks if permitted => {
                    self.reach_setup.access.task_epoch(book, pass, folder)?
                }
                togle_session::WorkspaceView::Inbox if permitted => {
                    self.reach_setup.access.inbox_epoch(book, pass, folder)?
                }
                _ => None,
            };
            // The permission for calendar changes also shows the connected
            // calendars, and what a letter asks for.
            let changes = match view {
                togle_session::WorkspaceView::Inbox | togle_session::WorkspaceView::Calendar
                    if permitted =>
                {
                    self.reach_setup.access.calendar_epoch(book, pass, folder)?
                }
                _ => None,
            };
            let requested_schedules = request["nativeSchedules"] == true;
            #[cfg(feature = "geni-api")]
            let review = request["nativeScheduleReview"].as_str().map(str::to_owned);
            let mut report = crate::reach_setup::project_report(
                &self.workspace,
                folder,
                &self.list_sessions(),
                crate::reach_setup::ViewGrant {
                    terminal,
                    allowed: permitted,
                    edit_epoch,
                    meetings: view == togle_session::WorkspaceView::Inbox && changes.is_some(),
                    schedule_epoch: if permitted && view == togle_session::WorkspaceView::Tasks {
                        self.reach_setup.access.schedule_epoch(book, pass, folder)?
                    } else {
                        None
                    },
                },
                now,
                request,
                view,
            )?;
            if permitted && view == togle_session::WorkspaceView::Calendar {
                let grant = self
                    .reach_setup
                    .access
                    .preparation_epoch(book, pass, folder)?;
                report["canPrepare"] = serde_json::json!(grant.is_some());
                if let Some(items) = report["items"].as_array_mut() {
                    for item in items {
                        if grant.is_none() {
                            item["prepare"] = serde_json::Value::Null;
                        } else if let Some(preparation) = item["prepare"].as_object_mut() {
                            preparation.insert("grant".into(), serde_json::json!(grant));
                        }
                    }
                }
            }
            #[cfg(feature = "geni-api")]
            if view == togle_session::WorkspaceView::Calendar
                && let Some(grant) = changes
            {
                self.add_phone_calendars(&mut report, grant);
            }
            #[cfg(feature = "voice")]
            if permitted
                && view == togle_session::WorkspaceView::Calendar
                && let Some(id) = self.voice.recording_meeting()
                && let Ok(meeting) = self.workspace.meeting(id)
            {
                crate::reach_setup::mark_live(&mut report, &meeting);
            }
            if view == togle_session::WorkspaceView::Tasks {
                use togle_native_reach::DeviceKind;
                if permitted {
                    report["plans"] = serde_json::json!(self.shared_plans(folder, &context)?);
                }
                if permitted && let Some(offer) = self.phone_task_offer(folder, &context)? {
                    report["task_add"] = serde_json::json!(offer);
                }
                let phone = pass.role == DeviceKind::Phone;
                let paired_schedules = pass.role == DeviceKind::Computer
                    && permitted
                    && requested_schedules
                    && self.reach_setup.access.project(
                        book,
                        pass,
                        folder,
                        togle_session::WorkspaceView::ScheduleControl,
                    )?;
                // Old desktop task lists and computers without a schedule
                // grant cannot see schedule names, dates or agent choices.
                if !phone
                    && !paired_schedules
                    && let Some(report) = report.as_object_mut()
                {
                    report.remove("scheduled");
                }
                #[cfg(feature = "geni-api")]
                if permitted && (phone || paired_schedules) {
                    self.include_schedule_setup(folder, &context, &mut report, review.as_deref());
                    if phone {
                        self.include_task_profiles(folder, &context, &mut report);
                    }
                }
            }
            return Ok(vec![report]);
        }
        let sessions = self.list_sessions();
        let mut notices = BTreeMap::new();
        if terminal
            && request["kind"] == "want"
            && request["nativeBadges"] == true
            && pass.role == togle_native_reach::DeviceKind::Phone
        {
            notices = self.device_notices(folder, &sessions);
            // Missing or inaccessible Geni credentials must never break Agents.
            if !notices.is_empty()
                && (self
                    .reach_setup
                    .geni_epoch(folder, &context)
                    .ok()
                    .flatten()
                    .is_none()
                    || self
                        .geni
                        .connection()
                        .ok()
                        .and_then(|provider| provider.context)
                        .is_none())
            {
                notices.clear();
            }
        }
        let link = match self.paired_task_request(folder, &context, &request) {
            Ok(pending) => pending,
            Err(_) => {
                return Ok(vec![
                    serde_json::json!({"kind":"acted","n":request["n"],"at":now,"ok":false,
                "message":"The task or its permissions changed. Check Sessions before sending again."}),
                ]);
            }
        };
        let shared = crate::reach_setup::Shared {
            folder,
            workspace: &self.workspace,
            sessions,
            // Only labels and report-scoped member references for visible
            // groups cross the device boundary. Local keys remain private.
            groups: self.groups.read().ok(),
            meter: &mut self.meter,
            cli: &self.cli,
            notices,
            terminals: terminal.then_some(&self.sessions),
        };
        // An older phone skips them. Without them a phone says that it can't
        // tell, so an unreadable grant never costs it the list.
        let rights = (request["kind"] == "want"
            && pass.role == togle_native_reach::DeviceKind::Phone)
            .then(|| self.reach_setup.phone_rights(folder, &context).ok())
            .flatten();
        let mut response = crate::reach_setup::response(
            &mut self.reach_setup.access,
            &mut self.device_control,
            shared,
            context,
            request,
        )?;
        self.finish_paired_task(link, &mut response);
        if let (Some(rights), Some(list)) = (rights, &mut response) {
            list["nativeAccess"] = serde_json::to_value(rights)?;
        }
        Ok(response.into_iter().collect())
    }

    /// Open sessions of the profile show its new name.
    fn save_profile(
        &mut self,
        provider: Provider,
        id: Option<String>,
        name: &str,
    ) -> Result<togle_session::AgentProfile> {
        let profile = local::save(provider, id, name)?;
        for state in self.sessions.values_mut() {
            let session = &mut state.process.session;
            if session
                .cli
                .as_ref()
                .is_some_and(|cli| cli.provider == provider && cli.id == profile.id)
                && !session.scheduled_run()
            {
                session.label = Some(format!("{} · {}", provider.label(), profile.name));
                session.cli = Some(profile.clone());
                if let Some(journal) = self.cli.get_mut(&session.id) {
                    journal.rename(&profile)?;
                }
            }
        }
        Ok(profile)
    }

    fn local_setup(&mut self) -> Result<togle_session::LocalSetup> {
        programs::setup().map(|setup| self.with_installs(setup))
    }

    fn with_installs(
        &mut self,
        #[cfg_attr(not(feature = "agent-install"), allow(unused_mut))]
        mut setup: togle_session::LocalSetup,
    ) -> togle_session::LocalSetup {
        #[cfg(feature = "agent-install")]
        for agent in &mut setup.agents {
            self.installer.status(agent);
        }
        setup
    }

    fn launch_profile(&mut self, provider: Provider, id: String, folder: PathBuf) -> Result<Reply> {
        let profile = local::profile(provider, &id)?;
        let program = local::executable(provider)
            .with_context(|| format!("Install {} on this device first", provider.label()))?;
        self.launch_cli(profile, program, folder)
    }

    fn launch_cli(
        &mut self,
        profile: togle_session::AgentProfile,
        program: PathBuf,
        folder: PathBuf,
    ) -> Result<Reply> {
        self.launch_agent(profile, program, folder, false)
    }

    /// With `asks` the agent asks before commands and edits, whatever its own
    /// settings say.
    fn launch_agent(
        &mut self,
        profile: togle_session::AgentProfile,
        program: PathBuf,
        folder: PathBuf,
        asks: bool,
    ) -> Result<Reply> {
        let home = local::home(profile.provider, &profile.id)?;
        self.ensure_sign_in_idle(&home)?;
        self.forget_ended();
        let session = self.cli_ids.reserve()?;
        let (process, journal) = crate::cli::Journal::launch(
            self.cli_ids.root()?,
            session,
            profile,
            program,
            folder,
            asks,
        )?;
        self.keep_journal(session, journal);
        self.insert(process)
    }

    #[cfg(feature = "reach-setup")]
    fn device_meeting_request(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &crate::reach_setup::Peer<'_>,
        request: &serde_json::Value,
    ) -> Result<togle_session::DeviceMeetingResult> {
        use togle_session::DeviceMeetingResult;
        if request["request"]["operation"] != "prepare" {
            return Ok(DeviceMeetingResult::Unavailable);
        }
        let at = request["at"]
            .as_u64()
            .context("Missing meeting request time")?;
        anyhow::ensure!(
            peer.now.saturating_sub(at) <= 35_000 && at <= peer.now.saturating_add(10_000),
            "The meeting request expired"
        );
        let target: togle_session::group_reports::Preparation =
            serde_json::from_value(request["request"].clone())
                .context("Refresh this meeting before requesting preparation.")?;
        self.prepare_from_device(target, folder, peer, request, at)
    }

    #[cfg(feature = "reach-setup")]
    fn prepare_from_device(
        &mut self,
        target: togle_session::group_reports::Preparation,
        folder: &crate::reach_setup::SharedFolder,
        peer: &crate::reach_setup::Peer<'_>,
        request: &serde_json::Value,
        at: u64,
    ) -> Result<togle_session::DeviceMeetingResult> {
        use togle_session::{DeviceMeetingResult, WorkspaceView};
        if !target.valid()
            || self
                .reach_setup
                .access
                .preparation_epoch(peer.book, peer.pass, folder)?
                .as_ref()
                != Some(&target.grant)
        {
            return Ok(DeviceMeetingResult::Unavailable);
        }
        let meeting = self.workspace.meeting(target.meeting)?;
        anyhow::ensure!(
            meeting.version == target.version,
            "The meeting changed. Review the current brief first."
        );
        let Some((job, review)) = self.workspace.paired_preparation(&meeting, folder) else {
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
        if !jobs::preparation_key(job).is_ok_and(|current| current == review) {
            self.workspace
                .allow_device_preparation(meeting.id, meeting.version, None)?;
            anyhow::bail!("The preparation setup changed. Review it again on the host.");
        }
        let (id, version) = (job.id, job.version);
        let nonce = request["n"]
            .as_str()
            .context("Missing meeting preparation request ID")?;
        anyhow::ensure!(
            self.reach_setup
                .access
                .reserve_reply(peer.pass, nonce, at, peer.now)?,
            "The preparation request was already received"
        );
        let run = self.dispatch_job(id, version, crate::workspace::now(), false, None)?;
        anyhow::ensure!(
            run.state.active(),
            "The preparation could not start on this host"
        );
        self.workspace.withdraw_preparation(meeting.id)?;
        Ok(DeviceMeetingResult::Preparing)
    }

    #[cfg(feature = "reach-setup")]
    fn device_agent_request(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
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
            DeviceAgentRequest::Organize { revision, change } => {
                use crate::reach_setup::{GroupDecision, authorize_group, scope_sessions};
                let terminal = self.reach_setup.access.terminal(peer.book, peer.pass)?;
                let mut rows = self.list_sessions();
                scope_sessions(&mut rows, folder, terminal.then_some(&self.sessions));
                rows.truncate(60);
                let groups = self.groups.read()?;
                let version = groups.version;
                let decision = authorize_group(
                    &mut self.reach_setup.access,
                    peer,
                    folder,
                    groups,
                    &rows,
                    &revision,
                    change,
                )?;
                match decision {
                    GroupDecision::Edit(edit) => {
                        self.groups.change(version, edit, &rows).map_err(|_| {
                            anyhow::anyhow!("Could not change this group. Refresh Sessions.")
                        })?;
                        return Ok(DeviceAgentResult::Arranged);
                    }
                    GroupDecision::Launch {
                        provider,
                        profile,
                        folder: destination,
                    } => {
                        let Reply::Started(session) = self
                            .launch_profile(provider, profile, destination)
                            .map_err(|_| {
                                anyhow::anyhow!(
                                    "Could not open this project with the chosen agent."
                                )
                            })?
                        else {
                            anyhow::bail!("The host did not start an agent");
                        };
                        self.remember_start(
                            folder,
                            peer,
                            &session,
                            quick_task::paired::Origin::Group,
                        );
                        return Ok(DeviceAgentResult::Started(session.id.to_string()));
                    }
                }
            }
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
            DeviceAgentRequest::RenameProfile { provider, id, name } => {
                self.save_profile(provider, Some(id), &name)?;
            }
            DeviceAgentRequest::ChooseProfile {
                provider,
                id,
                choice,
            } => local::offers::choose(provider, &id, choice)?,
            DeviceAgentRequest::Folders {
                folder: shown,
                offset,
            } => {
                let folders = crate::reach_setup::folders::list(folder, &shown, offset)?;
                return Ok(DeviceAgentResult::Folders(folders));
            }
            DeviceAgentRequest::CreateFolder { parent, name } => {
                let created = crate::reach_setup::folders::create(folder, &parent, &name)?;
                return Ok(DeviceAgentResult::FolderCreated(created));
            }
            DeviceAgentRequest::Start {
                provider,
                profile,
                folder: chosen,
                title,
            } => {
                let agent = Some((provider, profile));
                return self.start_for_device(folder, peer, agent, &chosen, &title);
            }
            DeviceAgentRequest::StartShell {
                folder: chosen,
                title,
            } => return self.start_for_device(folder, peer, None, &chosen, &title),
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
                self.ensure_profile_idle(&home)?;
                anyhow::ensure!(
                    !self.geni.busy(),
                    "Finish Geni's current answer before signing in"
                );
                anyhow::ensure!(
                    self.remote_signins.contains_key(&home) || self.remote_signins.len() < 16,
                    "There are too many recent sign-in attempts on this host"
                );
                let mut login = self.profiles.device_login(
                    profile,
                    peer.sender(),
                    self.reach_setup.signs_in(peer.sender()),
                )?;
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
            browse_folders: true,
            plans: self.may_plan(folder, peer)?,
            create_tasks: self
                .reach_setup
                .access
                .task_access(peer.book, peer.pass, folder, false)?
                .is_some(),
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
                    install_progress: agent.install_progress,
                    install_error: agent.install_error,
                })
                .collect(),
            profiles: setup.profiles.into_iter().take(500).collect(),
            hidden: setup.hidden.into_iter().take(500).collect(),
            profile_choices: true,
            defaults: setup.defaults,
            terminals: Some(self.reach_setup.access.terminal(peer.book, peer.pass)?),
        }))
    }

    // Opening Terminal is a lookup. A shell, a report or a saved thread
    // can never create a replacement master.
    fn open_agent_terminal(&self, session: u64) -> Result<Reply> {
        let journal = self
            .cli
            .get(&session)
            .context("Choose the main terminal of an agent session")?;
        let process = &self
            .sessions
            .get(&session)
            .context("This terminal has ended. Continue the original CLI or start a new session.")?
            .process;
        anyhow::ensure!(
            !process.ended()
                && process.session.agent_item()
                && process.session.cli.is_some()
                && journal.session.pid == process.session.pid,
            "This terminal has ended. Continue the original CLI or start a new session."
        );
        Ok(Reply::Started(process.session.clone()))
    }

    /// The worker access setting also applies to local plans without a Geni connection.
    fn workers_read_only(&self) -> bool {
        self.control.read_only().is_some()
    }

    /// Geni gives agents no instructions while a person lets them only read.
    fn lets_agents_work(&self) -> Result<()> {
        self.control
            .read_only()
            .map_or(Ok(()), |why| Err(anyhow::anyhow!(why)))
    }

    /// Why Geni starts no task by itself now: someone turned it off, paused it
    /// or lets agents only read.
    #[cfg(feature = "geni-api")]
    fn starts_nothing(&self) -> Option<&'static str> {
        self.control.rests().or(self.control.read_only())
    }

    fn start_device_setup(&mut self, action: Action) -> Result<Reply> {
        #[cfg(feature = "reach-setup")]
        {
            use crate::reach_setup::Operation;
            let operation = match action {
                Action::SendDeviceCode { email } => Operation::SendCode(email),
                Action::VerifyDeviceCode { email, code } => Operation::Verify { email, code },
                Action::SignOutDevices => Operation::SignOut,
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
            self.check_device_work();
            self.device_setup()
        }
        #[cfg(not(feature = "reach-setup"))]
        {
            let _ = action;
            anyhow::bail!("This build of Togle can’t connect devices")
        }
    }

    fn recover_workspace(&mut self) -> Result<()> {
        if self.recovery_pending {
            crate::earlier_data::settle(&self.data)?;
            self.damage.settle();
            self.damage.also(crate::earlier_data::unread(&self.data));
            self.workspace.recover()?;
            self.damage.add(self.workspace.take_damaged());
            // These read their file when the host could not change it yet.
            self.checklist = crate::workspace::Checklist::open(&self.data);
            self.turns = turns::Updates::open(&self.data);
            self.plans = plans::Plans::open(&self.data);
            self.recovery_pending = false;
            self.find_tasks();
        }
        Ok(())
    }

    /// A meeting has something to recap once a call or a recording of it is finished.
    fn can_review_recap(&mut self, client: u64, id: u64) -> Result<bool> {
        #[cfg(feature = "geni-api")]
        if self.calls.store.rows()?.iter().any(|row| {
            row.meeting == Some(id) && row.status != togle_session::calls::CallStatus::Live
        }) {
            return Ok(true);
        }
        let Reply::MeetingAudio(audio) =
            self.meeting_audio(client, id, Action::MeetingAudio { id })?
        else {
            anyhow::bail!("The meeting recording is unavailable");
        };
        Ok(audio.can_review_recap())
    }

    fn meeting_audio(&mut self, client: u64, id: u64, action: Action) -> Result<Reply> {
        #[cfg(feature = "voice")]
        {
            match action {
                Action::MeetingAudio { .. } => {}
                Action::StartMeetingCapture { live, review, .. } => {
                    self.voice.start(client, id, live, review.as_ref())?
                }
                Action::PauseMeetingCapture { paused, .. } => {
                    self.voice.pause(client, id, paused)?
                }
                Action::StopMeetingCapture { .. } => self.voice.stop(client, id)?,
                Action::TranscribeMeetingClip { clip, .. } => {
                    self.voice.transcribe(id, clip, false)?
                }
                Action::TranscribeMeetingClipLocally { clip, .. } => {
                    self.voice.transcribe(id, clip, true)?
                }
                Action::MeetingTranscript { command, .. } => {
                    self.voice.meeting_transcripts(id, command)?
                }
                Action::PlayMeetingClip { clip, from, .. } => {
                    self.voice.play(client, id, clip, from)?
                }
                Action::MeetingTranscriptPage { clip, page, .. } => {
                    return Ok(Reply::MeetingTranscriptPage(
                        self.voice.transcript_page(id, clip, page)?,
                    ));
                }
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
                "This build of Togle can’t use a microphone"
            );
            Ok(Reply::MeetingAudio(togle_session::MeetingAudio::default()))
        }
    }

    fn dictation(&mut self, client: u64, session: u64, action: Action) -> Result<Reply> {
        #[cfg(feature = "voice")]
        {
            match action {
                Action::StartDictation { .. } => {
                    self.ensure_job_idle(session)?;
                    let chat = self.journal(session)?.chat();
                    anyhow::ensure!(
                        chat.queue.accepts && !chat.disconnected,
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

    fn voice(&mut self, client: u64, command: togle_session::voice::VoiceCommand) -> Result<Reply> {
        #[cfg(feature = "voice")]
        {
            let editor = self.geni.editor_name();
            let started = self.voice.command(client, command, editor)?;
            if let Some(cleanup) = started.cleanup {
                // The microphone is open by now. A connection that fails
                // leaves the words as they were heard.
                let editor = self.geni.editor(cleanup.spellings, &mut self.profiles);
                let _ = cleanup.editor.send(editor.ok().flatten());
            }
            Ok(Reply::Voice(Box::new(started.reply)))
        }
        #[cfg(not(feature = "voice"))]
        {
            let _ = (client, command);
            anyhow::bail!("This host has no microphone support")
        }
    }

    fn start(
        &mut self,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        parent: Option<u64>,
        label: Option<String>,
    ) -> Result<Reply> {
        self.forget_ended();
        self.next_session += 1;
        let mut process = Process::spawn(self.next_session, program, args, folder)?;
        process.session.parent = parent;
        process.session.label = label;
        self.insert(process)
    }

    fn attention(&mut self) -> Vec<Attention> {
        let mut alerts = Vec::new();
        // An account agent asks for nothing, and its words stay its own.
        let agents = self.cli.values().filter(|cli| !cli.session.account_agent);
        for cli in agents {
            if let Some((request, question)) = cli.attention() {
                let id = AttentionId {
                    session: cli.session.id,
                    request,
                };
                alerts.push(Attention {
                    id,
                    label: cli
                        .session
                        .label
                        .clone()
                        .unwrap_or_else(|| "Terminal".into()),
                    provider: cli.session.cli.as_ref().map(|agent| agent.provider),
                    question,
                    unread: !self.read_attention.contains(&id),
                });
            }
        }
        if !alerts.is_empty()
            && let Ok(groups) = self.groups.read()
        {
            // Someone put these away.
            alerts.retain(|alert| !groups.archived.contains(&alert.id.session));
            for alert in &mut alerts {
                if let Some(title) = groups.titles.get(&alert.id.session) {
                    alert.label.clone_from(title);
                }
            }
        }
        let active: BTreeSet<_> = alerts.iter().map(|alert| alert.id).collect();
        self.read_attention.retain(|id| active.contains(id));
        alerts
    }

    /// Visits the conversations of the agents, those that said something last first.
    fn recent_chats(
        &self,
        most: usize,
        visit: &mut dyn FnMut(&togle_session::Session, &[togle_session::ChatMessage]),
    ) {
        let live = self
            .cli
            .values()
            .filter(|agent| agent.session.background_job.is_none())
            .map(|agent| (agent.live(), Some(agent)));
        let saved = self
            .saved
            .iter()
            .filter(|session| {
                session.background_job.is_none()
                    && (session.terminal_history() || session.imported.is_some())
                    && !self.cli.contains_key(&session.id)
            })
            .map(|session| (session.clone(), None));
        let mut rows: Vec<_> = live.chain(saved).collect();
        rows.sort_by_key(|(session, _)| std::cmp::Reverse(session.updated_at));
        rows.truncate(most);
        let root = crate::codex::dev_home();
        for (session, agent) in rows {
            if let Some(agent) = agent {
                visit(&session, &agent.chat().messages);
            } else if let Ok(root) = &root
                && let Ok(chat) = crate::cli::saved_chat(root, session.id)
            {
                visit(&session, &chat.messages);
            }
        }
    }

    fn meeting_sources(&self) -> BTreeMap<MeetingSourceId, (MeetingSource, String)> {
        let mut sources = BTreeMap::new();
        self.recent_chats(usize::MAX, &mut |session, messages| {
            if let Some(entry) = summarize_source(session, messages) {
                sources.insert(entry.0.id.clone(), entry);
            }
        });
        for source in self.workspace.inbox_sources() {
            let id = MeetingSourceId::Inbox(source.job);
            sources.insert(
                id.clone(),
                (
                    MeetingSource {
                        id,
                        label: source.label,
                    },
                    source.text,
                ),
            );
        }
        sources
    }

    fn geni_answer(&mut self, client: u64, ticket: u64) -> Result<Reply> {
        #[cfg(feature = "geni-api")]
        let workspace = self.geni.workspace_plan(client, ticket);
        #[cfg(feature = "geni-api")]
        if self.checking_schedule(workspace.as_ref()) {
            return Ok(Reply::GeniPending);
        }
        let step = self.step_of(client, ticket);
        let answer = self.geni.answer(client, step);
        #[cfg(feature = "geni-api")]
        let answer = match (answer, workspace) {
            (Ok(Reply::GeniAnswer(response)), Some(plan)) => {
                anyhow::ensure!(response.screen.is_none(), "Unexpected workspace action");
                return self.workspace_answer(client, plan, response.text);
            }
            (response, _) => response,
        };
        if let Some(pending) = self.next_step(client, ticket, &answer)? {
            return Ok(pending);
        }
        self.finish_meeting_answer(client, ticket, answer)
    }

    fn finish_meeting_answer(
        &mut self,
        client: u64,
        ticket: u64,
        mut answer: Result<Reply>,
    ) -> Result<Reply> {
        if !matches!(answer, Ok(Reply::GeniPending))
            && self
                .meeting_questions
                .get(&ticket)
                .is_some_and(|question| question.owner == client)
            && let Some(question) = self.meeting_questions.remove(&ticket)
            && let Ok(Reply::GeniAnswer(response)) = &mut answer
        {
            anyhow::ensure!(
                response.screen.is_none(),
                "The assistant returned an unexpected meeting action"
            );
            #[cfg(feature = "geni-api")]
            if let Some(version) = question.brief {
                self.workspace
                    .save_brief(question.meeting, version, &response.text)?;
                return answer;
            }
            if let Some(left_out) = question.left_out {
                response.text = said::above(left_out, &response.text);
            }
            if question.steps.is_some_and(|steps| steps.short) {
                response.text = said::above_short(&response.text);
            }
            self.workspace.add_meeting_exchange(
                question.meeting,
                question.text,
                response.text.clone(),
                question.connection,
                question.after,
            )?;
        }
        answer
    }

    /// `flags` replace the ones that its agent was started with before.
    fn resume_cli(&mut self, id: u64, flags: Vec<String>) -> Result<Reply> {
        self.check_owner(id)?;
        if self
            .sessions
            .get(&id)
            .is_some_and(|state| !state.process.ended())
        {
            return self.open_agent_terminal(id);
        }
        if let Some(journal) = self.cli.get(&id) {
            // A direct Resume request can arrive before the next List or Chat
            // poll. Record the CLI's verified exit hint before reading it back.
            journal.live();
        }
        if !self.sessions.contains_key(&id) {
            self.forget_ended();
        }
        let root = crate::codex::dev_home()?;
        let (process, journal) = if self.repairs.contains_key(&id) {
            anyhow::ensure!(flags.is_empty(), "The session changed");
            self.recovered_start(id)?
        } else {
            crate::cli::Journal::resume(&root, id, flags, |home, profile, thread| match thread {
                Some(thread) => self.ensure_thread_free(home, profile, thread),
                None => {
                    // Another window may have archived this session since
                    // the click. Recheck before starting an empty Codex CLI.
                    if profile.provider == Provider::Codex {
                        anyhow::ensure!(
                            !self.groups.read()?.archived.contains(&id),
                            "Restore the archived session before continuing."
                        );
                    }
                    self.ensure_sign_in_idle(home)
                }
            })?
        };
        self.keep_journal(id, journal);
        self.insert(process)
    }

    fn start_profile_terminal(
        &mut self,
        provider: Provider,
        home: &Path,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
    ) -> Result<Process> {
        self.forget_ended();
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
        let account = local::account(provider, id)?;
        account.prepare()?;
        let home = account.home.clone();
        if let Some(state) = self
            .sign_ins
            .get(&home)
            .and_then(|id| self.sessions.get(id))
            .filter(|state| !state.process.ended())
        {
            return Ok(Reply::Started(state.process.session.clone()));
        }
        self.ensure_sign_in_idle(&home)?;
        self.ensure_profile_idle(&home)?;
        let program = local::executable(provider)
            .ok_or_else(|| anyhow::anyhow!("Install {} on this device first", provider.label()))?;
        if provider == Provider::Codex {
            self.profiles.close_server(&home);
        }
        {
            crate::cli::replace_generation(&account)?;
            let root = crate::codex::dev_home()?;
            for session in self
                .saved
                .iter_mut()
                .filter(|session| session.terminal_history() && session.can_resume)
            {
                session.can_resume = crate::cli::can_resume(&root, session.id);
                session.queued_start &= session.can_resume;
            }
        }
        let mut process =
            self.start_profile_terminal(provider, &home, program, args, account.notes)?;
        process.session.sign_in = true;
        process.session.label = Some(format!("{} setup · {}", provider.label(), profile.name));
        self.sign_ins.insert(home, process.session.id);
        self.insert(process)
    }

    fn ensure_profile_idle(&mut self, home: &Path) -> Result<()> {
        anyhow::ensure!(
            self.sessions.values().all(|state| state.process.ended()
                || state.process.session.account_agent
                || state.process.profile_home.as_deref() != Some(home))
                && self.jobs.values().all(|job| !job
                    .batch
                    .as_ref()
                    .is_some_and(|batch| batch.uses_home(home))),
            "Finish the sessions and jobs using this profile first."
        );
        self.end_account_terminals(home)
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

    fn keep_journal(&mut self, id: u64, journal: crate::cli::Journal) {
        #[cfg(feature = "reach-setup")]
        journal.asks_first(self.reach_setup.senders());
        self.cli.insert(id, journal);
    }

    fn insert(&mut self, process: Process) -> Result<Reply> {
        let session = process.session.clone();
        // An explicit continuation may reuse an agent's logical ID. Never
        // apply outstanding remote input to a different process.
        #[cfg(feature = "reach-setup")]
        if session.parent.is_none() {
            self.device_control.forget_continuation(session.id);
            self.device_terminals.forget_master(session.id);
        }
        #[cfg(feature = "reach-setup")]
        let pane_key = session
            .parent
            .map(|_| crate::reach_setup::pane_key())
            .transpose()?;
        let entry = self.terminals.enter(&process, self.cli.get(&session.id));
        self.sessions.insert(
            session.id,
            SessionState {
                #[cfg(feature = "reach-setup")]
                pane_key,
                entry,
                process,
                resumed_account: false,
            },
        );
        Ok(Reply::Started(session))
    }

    fn journal(&self, id: u64) -> Result<&crate::cli::Journal> {
        self.cli
            .get(&id)
            .context("Open the original agent terminal before editing or sending")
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
        session.entry.hold().check(client)?;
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

fn update_gate() -> Option<PathBuf> {
    std::env::var_os("TOGLE_NATIVE_UPDATE_GATE").map(PathBuf::from)
}

/// An update still checks this host, so it may not change anything.
pub(crate) fn staged() -> bool {
    gate_closed(update_gate().as_deref())
}

fn gate_closed(gate: Option<&Path>) -> bool {
    // A permission or I/O error also keeps the staged host read-only.
    gate.is_some_and(|path| !matches!(path.try_exists(), Ok(false)))
}

pub fn serve(path: &Path) -> io::Result<()> {
    let _owner = local::claim_data()?;
    let root = crate::codex::dev_home().map_err(io::Error::other)?;
    #[cfg(feature = "reach-setup")]
    crate::reach_setup::sharing::load(&root);
    local::programs::prepare();
    let _ = local::accounts::refresh(&root);
    let workspace = Workspace::start(&root).map_err(io::Error::other)?;
    let listener = listen(path)?;
    // A command that cannot be written is no reason to stop the host.
    let _ = crate::togle::install(&root, path);
    #[cfg(feature = "geni-api")]
    let _ = crate::cli::tools::offer(&root, path);
    let host = Arc::new(Mutex::new(
        Host::new(workspace, root.clone()).map_err(io::Error::other)?,
    ));
    #[cfg(feature = "geni-api")]
    {
        host.lock().unwrap().me = Arc::downgrade(&host);
    }
    #[cfg(feature = "reach-setup")]
    let _broker = {
        let service = connected::Paired::new(&host);
        let mut state = host.lock().unwrap();
        crate::reach_setup::Broker::start(root, &mut state.reach_setup, service)
            .map_err(io::Error::other)?
    };
    // The connection that acknowledges shutdown flushes its reply before the listener leaves.
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    use std::sync::atomic::Ordering;
    let mut last_tick = Instant::now();
    let terminals = host.lock().unwrap().terminals.clone();
    while !finished.load(Ordering::Acquire) {
        if last_tick.elapsed() >= Duration::from_secs(1) {
            let _doing = doing("tick");
            // Nobody waits for the saves of the clock.
            let _saves = save::Scope::open();
            terminals.look_ahead(None);
            let mut host = host.lock().unwrap();
            if !gate_closed(host.update_gate.as_deref()) && host.recover_workspace().is_ok() {
                timed("tick_jobs", || ahead::only(|| host.tick_jobs()));
                timed("tick_plans", || host.tick_plans());
                timed("end_unused", || ahead::only(|| host.end_unused()));
                timed("settle_sizes", || host.settle_terminal_sizes());
                timed("take_older", || host.take_older());
                let Host {
                    checklist,
                    workspace,
                    ..
                } = &mut *host;
                // A file that is in use is written a second later.
                let _ = timed("checklist", || checklist.sync(workspace));
                #[cfg(feature = "voice")]
                if !host.shutting_down {
                    timed("voice", || host.voice.advance());
                }
                #[cfg(feature = "geni-api")]
                if !host.shutting_down {
                    timed("tick_checks", || host.tick_checks());
                    timed("tick_subjects", || ahead::only(|| host.tick_subjects()));
                    timed("tick_work", || host.tick_work());
                    timed("tick_partners", || host.tick_partners());
                    timed("tick_calls", || host.tick_calls());
                    timed("tick_planning", || host.tick_planning());
                    timed("seal_older_files", || host.geni.seal_older_files());
                    timed("expire_habits", || host.geni.expire_habits());
                }
            }
            last_tick = Instant::now();
        }
        match listener.accept() {
            Ok(stream) => {
                // On Darwin an accepted socket can inherit the listener's nonblocking
                // flag. A worker must wait for the first complete request.
                #[cfg(unix)]
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let _doing = doing("accept");
                let mut state = host.lock().unwrap();
                if state.connected >= MAX_CLIENTS || state.shutting_down {
                    continue;
                }
                state.next_client += 1;
                state.connected += 1;
                let client = state.next_client;
                let terminals = state.terminals.clone();
                let host = Arc::clone(&host);
                let finished = Arc::clone(&finished);
                thread::spawn(move || {
                    let mut stream = stream;
                    let shutdown = run_client(&mut stream, &host, &terminals, client);
                    let _doing = doing("disconnect");
                    let _saves = save::Scope::open();
                    let mut state = host.lock().unwrap();
                    let now = Instant::now();
                    for session in state.sessions.values() {
                        let others = {
                            let mut hold = session.entry.hold();
                            hold.disconnect_local(client, now);
                            hold.other_sizes_at(now)
                        };
                        session.process.set_other_sizes(others);
                    }
                    state.connected -= 1;
                    state.windows.disconnect(client);
                    state.geni.disconnect(client);
                    #[cfg(feature = "geni-api")]
                    state.geni_work.close(client);
                    #[cfg(feature = "reach-setup")]
                    state.reach_setup.reads().disconnect(client);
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
    save::finish(Duration::from_secs(30));
    Ok(())
}

fn send_reply(stream: &mut Stream, reply: &Reply) -> io::Result<()> {
    match write_frame(stream, reply) {
        // Nothing went out yet, and the next request can still be answered.
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            let error = "This is too large to show at once.";
            write_frame(stream, &Reply::Error(error.into()))
        }
        sent => sent,
    }
}

/// Every answer to a program on this computer starts here, with or without the
/// session table. It takes only a request that passed the check.
fn answer(
    host: &Mutex<Host>,
    terminals: &terminals::Terminals,
    #[cfg(feature = "reach-setup")] links: &crate::reach_setup::Links,
    client: u64,
    request: asked_by::Checked,
) -> Reply {
    #[cfg_attr(not(feature = "reach-setup"), expect(unused_mut))]
    let mut action = request.into_action();
    // Other devices answer without this host's own table, too.
    #[cfg(feature = "reach-setup")]
    if terminals.open()
        && let Some(reply) = links.answer(client, &mut action)
    {
        return reply.unwrap_or_else(|error| Reply::Error(error.to_string()));
    }
    let saves = save::Scope::open();
    let reply = match action {
        request @ (Action::Screen { .. }
        | Action::Read { .. }
        | Action::Acquire { .. }
        | Action::Release { .. }
        | Action::Input { .. }
        | Action::Resize { .. }
        | Action::ClearGrid { .. }) => terminals.request(host, client, request),
        request @ (Action::ShellOutput { .. }
        | Action::PortConflict { .. }
        | Action::TypeFreePort { .. }) => terminals.shell_request(client, request),
        Action::CodexSend {
            session,
            text,
            quote,
            draft_version,
        } => interactive::send(host, session, text, draft_version, quote, false),
        Action::InterruptAndSend {
            session,
            text,
            quote,
            draft_version,
        } => interactive::send(host, session, text, draft_version, quote, true),
        Action::CodexInterrupt { session } => {
            interactive::control(host, session, TurnControl::Stop)
        }
        Action::ControlTurn {
            session,
            control: control @ (TurnControl::Stop | TurnControl::StopAndSend | TurnControl::Send),
        } => interactive::control(host, session, control),
        Action::SendChatImage {
            session,
            text,
            source,
        } => interactive::send_picture(host, session, text, &source),
        Action::CodexAnswer {
            session,
            request,
            answers,
        } => interactive::answer(host, session, request, &answers),
        Action::FinishAgent {
            session,
            sequence,
            pid,
        } => interactive::finish(host, client, session, sequence, pid),
        Action::QueueAgentTask {
            session,
            pid,
            text,
            image,
        } => quick_task::queue(host, session, pid, text, image),
        #[cfg(feature = "geni-api")]
        Action::PreviousGeniHistory { request } => previous_geni::read(host, request),
        Action::ResumeCodex { session } => continuation::resume(host, session),
        Action::OpenAccountAgent { job, again } => account_agents::open(host, job, again),
        Action::TakeOver { session } => conversations::take_over(host, session),
        #[cfg(windows)]
        Action::LocalConsole { session } => crate::codex::dev_home().and_then(|root| {
            let (pid, created) = crate::cli::found::console_for_input(&root, session, true)
                .context("No single live terminal could be verified for this session.")?;
            Ok(Reply::LocalConsole { pid, created })
        }),
        Action::ChatPicture {
            session,
            message,
            image,
            large,
        } => pictures::load(host, session, &message, image, large),
        // Both look through folders, and a new account is noted on the
        // disk. Nobody else waits for that.
        Action::AgentDirectory => programs::list(),
        Action::LocalSetup => programs::setup()
            .map(|setup| Reply::LocalSetup(host.lock().unwrap().with_installs(setup))),
        action @ (Action::List | Action::Attention | Action::CodexChat { .. }) => {
            conversations::prepare(host, &action);
            interactive::states(host, terminals, client, action)
        }
        action => {
            conversations::prepare(host, &action);
            let table = match &action {
                Action::EarlierChat { session, .. } | Action::CodexDraft { session, .. } => {
                    interactive::after_send(host, *session)
                }
                #[cfg(feature = "geni-api")]
                Action::SessionTool { ask } => interactive::after_message(host, &ask.key),
                _ => Ok(host.lock().unwrap()),
            };
            table.and_then(|mut table| table.request(client, action))
        }
    };
    // The table is free again. A change answers once it is on the disk.
    let saved = saves.wait();
    reply
        .and_then(|reply| saved.map(|()| reply))
        .unwrap_or_else(|error| Reply::Error(error.to_string()))
}

fn run_client(
    stream: &mut Stream,
    host: &Mutex<Host>,
    terminals: &terminals::Terminals,
    client: u64,
) -> bool {
    #[cfg(feature = "reach-setup")]
    let links = host.lock().unwrap().reach_setup.links.clone();
    let mut line = asked_by::Line::default();
    while let Some((request, _doing)) = line.next(host, terminals, stream) {
        let shutdown = matches!(request.action(), Action::Shutdown);
        let mut reply = answer(
            host,
            terminals,
            #[cfg(feature = "reach-setup")]
            &links,
            client,
            request,
        );
        line.tell(host, stream, &mut reply);
        let shutdown = shutdown && matches!(reply, Reply::Ok);
        if send_reply(stream, &reply).is_err() || shutdown {
            return shutdown;
        }
        line.looked(host, terminals, stream, &reply);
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
