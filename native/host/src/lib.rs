mod archive;
#[cfg(unix)]
pub mod bundle_update;
#[cfg(feature = "geni-api")]
mod calendars;
#[cfg(feature = "geni-api")]
mod calls;
mod chat_history;
mod codex;
mod commands;
mod computer;
mod control;
mod credentials;
mod damaged;
mod earlier_data;
#[cfg(windows)]
mod earlier_geni;
mod geni;
#[cfg_attr(not(feature = "geni-api"), allow(dead_code))]
mod github;
#[cfg(feature = "agent-install")]
mod install;
mod local;
#[cfg(any(feature = "agent-install", feature = "geni-api"))]
mod network;
#[cfg(windows)]
mod pending_desktop;
mod process;
#[cfg(feature = "reach-setup")]
mod reach_setup;
#[cfg(feature = "voice")]
#[path = "voice/realtime.rs"]
mod realtime_captions;
mod release;
mod renderer;
mod save;
mod server;
mod services;
mod shell;
mod terminal_ansi;
#[cfg(any(feature = "geni-api", feature = "reach-setup"))]
mod vault;
pub use terminal_ansi::ansi as terminal_ansi;
pub mod togle;
mod usage;
#[cfg(feature = "voice")]
mod voice;
mod workspace;

#[cfg(unix)]
use interprocess::local_socket::GenericFilePath;
#[cfg(windows)]
use interprocess::local_socket::GenericNamespaced;
use interprocess::local_socket::{Name, Stream, prelude::*};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use togle_session::{
    Action, DamagedFile, Reply, Request, UPDATE_REQUIRED, VERSION, read_frame, write_frame,
};

pub use codex::{dev_home, profile_home};
pub use earlier_data::copies_data;
#[cfg(windows)]
pub use earlier_geni::{archive_from_stdin, earlier_geni};
#[cfg(feature = "reach-setup")]
pub use reach_setup::shared_calendar_event_key;
pub use release::verify_update;
pub use server::{an_agent_may, serve};
pub use workspace::FORMAT as STORE_FORMAT;
pub use workspace::zone as time_zone;

/// When a running program began, in milliseconds since 1970. Zero when the
/// system does not tell, and nothing when no program with this number runs.
pub fn program_began(pid: u32) -> Option<u64> {
    cli::found::alive(pid)
}

/// The hidden arguments that turn this program into a speech engine.
pub fn speech_worker(
    action: &std::ffi::OsStr,
    args: impl Iterator<Item = std::ffi::OsString>,
) -> Option<anyhow::Result<()>> {
    #[cfg(feature = "voice")]
    if action == voice::speech::worker::ACTION {
        return Some(voice::speech::worker::run(args));
    }
    let _ = (action, args);
    None
}

pub fn copy_workspace(path: &Path, restore: Option<bool>) -> anyhow::Result<String> {
    let report = if restore == Some(false) {
        workspace::Workspace::preview_copy(path)?
    } else {
        let _owner = local::claim_data()?;
        let workspace = workspace::Workspace::load(&codex::dev_home()?)?;
        if restore.is_some() {
            workspace.restore_copy(path)?
        } else {
            workspace.export_copy(path)?
        }
    };
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn prepare_task_rollback(
    workspace_copy: &Path,
    original: &Path,
    current: &Path,
    candidate: &Path,
) -> anyhow::Result<String> {
    let _owner = local::claim_data()?;
    let workspace = workspace::Workspace::load(&codex::dev_home()?)?;
    let report = workspace.prepare_task_rollback(workspace_copy, original, current, candidate)?;
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn prepare_checklist_copy(source: &Path, output: &Path) -> anyhow::Result<String> {
    let report = workspace::Workspace::prepare_checklist_copy(source, output)?;
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn copy_agent_profiles(path: &Path, apply: bool) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    Ok(serde_json::to_string_pretty(&local::import_profiles(
        path, apply,
    )?)?)
}

pub fn copy_legacy_schedules(path: &Path, apply: bool) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    let mut workspace = workspace::Workspace::load(&codex::dev_home()?)?;
    Ok(serde_json::to_string_pretty(
        &workspace.import_legacy_schedules(path, apply)?,
    )?)
}

pub fn copy_legacy_conversation(path: &Path, apply: bool) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    let root = codex::dev_home()?;
    let report = cli::import_conversation(&root, path, apply)?;
    if apply {
        workspace::Workspace::load(&root)?.link_copied_chats([(report.session, &report.source)])?;
    }
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn stage_legacy_codex(
    session: u64,
    owner: &Path,
    rollout: &Path,
    apply: bool,
) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    let report = codex::legacy::stage(&codex::dev_home()?, session, owner, rollout, apply)?;
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn stage_legacy_claude(
    session: u64,
    owner: &Path,
    transcript: &Path,
    apply: bool,
) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    let report = cli::stage_legacy_claude(&codex::dev_home()?, session, owner, transcript, apply)?;
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn codex_login(
    program: &Path,
    profile: &str,
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        program.is_absolute() && program.is_file(),
        "Choose an absolute Codex executable"
    );
    let _owner = local::claim_data()?;
    let account = local::account(togle_session::Provider::Codex, profile)?;
    account.prepare()?;
    let mut command = std::process::Command::new(program);
    command.arg("login").args(args);
    for name in local::ambient_credentials() {
        command.env_remove(name);
    }
    // The isolated home is authoritative even when the parent exported CODEX_HOME.
    command.env("CODEX_HOME", account.home);
    let status = command.status()?;
    anyhow::ensure!(status.success(), "Codex sign-in ended with {status}");
    Ok(())
}

fn endpoint(path: &Path) -> io::Result<Name<'_>> {
    #[cfg(windows)]
    {
        // Use a pipe component only. The transport cannot be pointed at a remote machine.
        let label = path.to_str().unwrap_or_default();
        if label.is_empty()
            || !label
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(io::Error::other(
                "Use a pipe name with letters, digits and hyphens",
            ));
        }
        label.to_ns_name::<GenericNamespaced>()
    }
    #[cfg(unix)]
    {
        path.as_os_str().to_fs_name::<GenericFilePath>()
    }
}

pub struct Client {
    endpoint: PathBuf,
    stream: Option<Stream>,
    generation: u64,
    changes: AtomicU64,
    compatible: bool,
    update_required: bool,
    #[cfg(windows)]
    pending_desktop: Option<PathBuf>,
    damaged: Vec<DamagedFile>,
    /// An update still checks the host, so it can say more later.
    staged: bool,
    task_removal: bool,
    inbox_handling: bool,
    inbox_discussion: bool,
    inbox_notes: bool,
    meeting_followups: bool,
    letter_suggestions: bool,
    paired_project_tasks: bool,
    paired_services: bool,
    paired_schedules: bool,
    service_agents: bool,
    agent_usage: bool,
    agent_states: bool,
    agent_groups: bool,
    linked_agent_tasks: bool,
    hand_back: bool,
    geni_cancel: bool,
    geni_skills: bool,
    geni_goals: bool,
    geni_checks: bool,
    automatic_tasks: bool,
    task_accounts: bool,
    task_changes: bool,
    weekly_schedules: bool,
    geni_workspace: bool,
    geni_work: bool,
    geni_sessions: bool,
    geni_rooms: bool,
    session_tools: bool,
    looks_only: bool,
    geni_threads: bool,
    geni_setup: u8,
    chat_quotes: bool,
    agent_directory: bool,
    shell_output: bool,
    session_safe_updates: bool,
    codex_async_questions: bool,
    agent_start: bool,
    plans: bool,
    saved_calls: bool,
    meeting_planner: bool,
    meeting_reviews: bool,
    meeting_requests: bool,
    meeting_results: bool,
    source_links: bool,
    account_agents: bool,
    voice: bool,
    take_over: bool,
    profile_choices: bool,
    geni_control: bool,
    sign_out: bool,
    device_names: bool,
    account_plan: bool,
}

impl Client {
    pub fn connect(path: &Path) -> io::Result<Self> {
        Ok(Self {
            endpoint: path.to_path_buf(),
            stream: Some(connect_stream(path)?),
            generation: 0,
            changes: AtomicU64::new(0),
            compatible: false,
            update_required: false,
            #[cfg(windows)]
            pending_desktop: None,
            damaged: Vec::new(),
            staged: false,
            task_removal: false,
            inbox_handling: false,
            inbox_discussion: false,
            inbox_notes: false,
            meeting_followups: false,
            letter_suggestions: false,
            paired_project_tasks: false,
            paired_services: false,
            paired_schedules: false,
            service_agents: false,
            agent_usage: false,
            agent_states: false,
            agent_groups: false,
            linked_agent_tasks: false,
            hand_back: false,
            geni_cancel: false,
            geni_skills: false,
            geni_goals: false,
            geni_checks: false,
            automatic_tasks: false,
            task_accounts: false,
            task_changes: false,
            weekly_schedules: false,
            geni_workspace: false,
            geni_work: false,
            geni_sessions: false,
            geni_rooms: false,
            session_tools: false,
            looks_only: false,
            geni_threads: false,
            geni_setup: 0,
            chat_quotes: false,
            agent_directory: false,
            shell_output: false,
            session_safe_updates: false,
            codex_async_questions: false,
            agent_start: false,
            plans: false,
            saved_calls: false,
            meeting_planner: false,
            meeting_reviews: false,
            meeting_requests: false,
            meeting_results: false,
            source_links: false,
            account_agents: false,
            voice: false,
            take_over: false,
            profile_choices: false,
            geni_control: false,
            sign_out: false,
            device_names: false,
            account_plan: false,
        })
    }

    /// Clone this address to connect on a worker without opening a pipe on the UI thread.
    pub fn endpoint(&self) -> &Path {
        &self.endpoint
    }

    /// A second connection to the same host, for a request that takes long.
    pub fn another(&self) -> io::Result<Self> {
        Self::connect(&self.endpoint)
    }

    /// The preview contains only decoded pixels of a particular message.
    pub fn chat_picture(
        &mut self,
        session: u64,
        message: String,
        image: u64,
        large: bool,
    ) -> io::Result<([usize; 2], Vec<u8>)> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        if let Reply::ChatPicture {
            width,
            height,
            rgba,
        } = self.call(Action::ChatPicture {
            session,
            message,
            image,
            large,
        })? && (1..=1024).contains(&width)
            && (1..=720).contains(&height)
            && let Ok(data) = STANDARD.decode(rgba)
            && data.len() == (width * height * 4) as usize
        {
            return Ok(([width as usize, height as usize], data));
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Image unavailable",
        ))
    }

    pub fn call(&mut self, action: Action) -> io::Result<Reply> {
        if matches!(action, Action::HostInfo) {
            return self.host_info();
        }
        if !action.only_looks() {
            self.changed();
        }
        if !self.compatible {
            if self.update_required && self.stream.is_some() {
                return Err(io::Error::new(io::ErrorKind::Unsupported, UPDATE_REQUIRED));
            }
            let info = self.host_info()?;
            if self.update_required {
                return Err(io::Error::new(io::ErrorKind::Unsupported, UPDATE_REQUIRED));
            }
            if !self.compatible {
                return Ok(info);
            }
        }
        // Earlier hosts unconditionally stop every matching terminal on
        // edit, even if the command only changed for future launches.
        if matches!(&action, Action::SaveAgentProgram { id: Some(_), .. })
            && !self.supports_session_safe_updates()
        {
            return Ok(Reply::Error(
                "Let the Togle update finish before changing a command. Your terminals are still running.".into(),
            ));
        }
        #[cfg(windows)]
        if let Some(root) = &self.pending_desktop
            && let Some(reply) = pending_desktop::read(root, &action)
        {
            return Ok(reply.unwrap_or_else(|error| Reply::Error(error.to_string())));
        }
        #[cfg(windows)]
        let conversation = match &action {
            Action::CodexChat { session } => Some(*session),
            Action::CodexAnswer {
                session,
                request,
                answers,
            } if self.pending_desktop.is_some()
                && !self.codex_async_questions
                && cli::pending_questions::ours(*request, answers) =>
            {
                return pending_desktop::answer(self, *session, *request, answers);
            }
            _ => None,
        };
        let reply = self.exchange(action)?;
        #[cfg(windows)]
        let reply = match &self.pending_desktop {
            Some(root) => {
                pending_desktop::display(root, conversation, reply, !self.codex_async_questions)
            }
            None => reply,
        };
        self.check_version_error(reply)
    }

    pub fn update_required(&self) -> bool {
        self.update_required
    }

    pub fn supports_task_removal(&self) -> bool {
        self.compatible && self.task_removal
    }

    pub fn supports_inbox_handling(&self) -> bool {
        self.compatible && self.inbox_handling
    }

    pub fn supports_inbox_discussion(&self) -> bool {
        self.compatible && self.inbox_discussion
    }

    /// Whether it keeps a reply, a later time and what someone opened with
    /// each letter.
    pub fn supports_inbox_notes(&self) -> bool {
        self.compatible && self.inbox_notes
    }

    pub fn supports_task_suggestions(&self) -> bool {
        self.compatible && self.meeting_followups
    }

    /// Whether it suggests the next steps of letters as tasks.
    pub fn supports_letter_suggestions(&self) -> bool {
        self.compatible && self.letter_suggestions
    }

    pub fn supports_service_agents(&self) -> bool {
        self.compatible && self.service_agents
    }

    pub fn supports_paired_schedules(&self) -> bool {
        self.compatible && self.paired_schedules
    }
    pub fn supports_paired_services(&self) -> bool {
        self.compatible && self.paired_services
    }

    pub fn supports_paired_project_tasks(&self) -> bool {
        self.compatible && self.paired_project_tasks
    }

    pub fn supports_hand_back(&self) -> bool {
        self.compatible && self.hand_back
    }

    pub fn supports_chat_quotes(&self) -> bool {
        self.compatible && self.chat_quotes
    }

    /// Whether the host knows agents that run in a terminal, YOLO, commands
    /// and the other controls that came with them.
    pub fn supports_agent_directory(&self) -> bool {
        self.compatible && self.agent_directory
    }

    /// Whether the host reads the last output of a shell and knows when a
    /// command found its port taken.
    pub fn supports_shell_output(&self) -> bool {
        self.compatible && self.shell_output
    }

    /// Whether the host keeps a default profile for each agent and hides others.
    pub fn supports_profile_choices(&self) -> bool {
        self.compatible && self.profile_choices
    }

    /// Whether the person can leave the Togle account here.
    pub fn supports_sign_out(&self) -> bool {
        self.compatible && self.sign_out
    }

    /// Whether devices can get other names.
    pub fn supports_device_names(&self) -> bool {
        self.compatible && self.device_names
    }

    /// Whether the host asks the account service for the plan and the waitlist.
    pub fn supports_account_plan(&self) -> bool {
        self.compatible && self.account_plan
    }

    /// It keeps a reserve, and Geni can be turned off.
    pub fn supports_geni_control(&self) -> bool {
        self.compatible && self.geni_control
    }

    pub fn supports_session_safe_updates(&self) -> bool {
        self.compatible && self.session_safe_updates
    }

    /// The host opens an agent together with its first words, and passes
    /// requests to the open window.
    pub fn supports_agent_start(&self) -> bool {
        self.compatible && self.agent_start
    }

    /// The host keeps goals that two agents work on, and starts the second.
    pub fn supports_plans(&self) -> bool {
        self.compatible && self.plans
    }

    pub fn supports_voice(&self) -> bool {
        self.compatible && self.voice
    }

    /// Whether the host can move a conversation here from a terminal.
    pub fn supports_take_over(&self) -> bool {
        self.compatible && self.take_over
    }

    pub fn supports_geni_workspace(&self) -> bool {
        self.compatible && self.geni_workspace
    }
    /// Answers about agent work, with reviews and pages.
    pub fn supports_geni_work(&self) -> bool {
        self.compatible && self.geni_work
    }

    /// Sessions can work together through tools.
    pub fn supports_geni_rooms(&self) -> bool {
        self.compatible && self.geni_rooms
    }

    pub fn supports_session_tools(&self) -> bool {
        self.compatible && self.session_tools
    }

    /// The saved files that the host started without, until someone has read
    /// about them.
    pub fn damaged(&self) -> &[DamagedFile] {
        &self.damaged
    }

    pub fn seen_damage(&mut self) -> io::Result<()> {
        match self.call(Action::SeenDamage)? {
            Reply::Ok => {
                self.damaged.clear();
                Ok(())
            }
            Reply::Error(error) => Err(io::Error::other(error)),
            _ => Err(io::Error::other("The host gave another answer")),
        }
    }

    /// The host does not change anything yet. Ask for its `HostInfo` again.
    pub fn waits(&self) -> bool {
        self.staged
    }

    /// Takes what this host said over another connection since an update
    /// checks it. The rest of its `HostInfo` stays the same.
    pub fn hear(&mut self, info: &Reply) {
        if let Reply::HostInfo {
            protocol: VERSION,
            damaged,
            staged,
            ..
        } = info
            && self.staged
        {
            self.damaged.clone_from(damaged);
            self.staged = *staged;
        }
    }

    /// An agent opened this program, so the host refuses its changes.
    pub fn looks_only(&self) -> bool {
        self.looks_only
    }

    /// An agent session can lead others.
    pub fn supports_geni_sessions(&self) -> bool {
        self.compatible && self.geni_sessions
    }

    /// Letters and events have saved conversations of their own.
    pub fn supports_geni_threads(&self) -> bool {
        self.compatible && self.geni_threads
    }

    pub fn supports_geni_connections(&self) -> bool {
        self.compatible && self.geni_setup >= 1
    }

    pub fn supports_geni_checks(&self) -> bool {
        self.compatible && self.geni_checks
    }

    /// Geni works through the to-dos there, one task after each reply.
    pub fn supports_automatic_tasks(&self) -> bool {
        self.compatible && self.automatic_tasks
    }

    /// Tasks there are for work or private, and Geni takes one account only.
    pub fn supports_task_accounts(&self) -> bool {
        self.compatible && self.task_accounts
    }

    pub fn supports_task_changes(&self) -> bool {
        self.compatible && self.task_changes
    }

    /// Reads the tasks into this list. The second time only what changed goes
    /// over. Returns whether anything is different.
    pub fn read_tasks(
        &mut self,
        mark: &mut Option<togle_session::TaskMark>,
        tasks: &mut Vec<togle_session::Task>,
    ) -> io::Result<Result<bool, String>> {
        let unexpected = || Ok(Err("Could not read Tasks.".into()));
        if !self.supports_task_changes() {
            return match self.call(Action::Tasks)? {
                Reply::Tasks(read) => {
                    *mark = None;
                    let changed = *tasks != read;
                    *tasks = read;
                    Ok(Ok(changed))
                }
                Reply::Error(error) => Ok(Err(error)),
                _ => unexpected(),
            };
        }
        let mut changed = false;
        loop {
            match self.call(Action::TaskChanges { since: *mark })? {
                Reply::TaskChanges(part) => {
                    let more = part.more;
                    changed |= part.apply(mark, tasks);
                    if !more {
                        return Ok(Ok(changed));
                    }
                }
                Reply::Error(error) => return Ok(Err(error)),
                _ => return unexpected(),
            }
        }
    }

    /// Every task, also when they don't fit into one message.
    pub fn all_tasks(&mut self) -> Result<Vec<togle_session::Task>, String> {
        let mut tasks = Vec::new();
        match self.read_tasks(&mut None, &mut tasks) {
            Ok(read) => read.map(|_| tasks),
            Err(_) => Err("Could not read Tasks.".into()),
        }
    }

    /// Schedules there can repeat on one day of each week.
    pub fn supports_weekly_schedules(&self) -> bool {
        self.compatible && self.weekly_schedules
    }

    pub fn supports_geni_goals(&self) -> bool {
        self.compatible && self.geni_goals
    }

    /// The host keeps what was said on calls and has their notes written.
    pub fn supports_saved_calls(&self) -> bool {
        self.compatible && self.saved_calls
    }

    pub fn supports_meeting_planner(&self) -> bool {
        self.compatible && self.meeting_planner
    }

    /// Paired devices read the reviewed text of a brief, and a follow-up can go to a task that is there already. An older
    /// host shares the start of the whole brief.
    pub fn supports_meeting_reviews(&self) -> bool {
        self.compatible && self.meeting_reviews
    }

    /// The inbox check finds meeting requests, and a meeting keeps an agenda.
    pub fn supports_meeting_requests(&self) -> bool {
        self.compatible && self.meeting_requests
    }

    /// A question about a meeting can take the latest result of a coding session along.
    pub fn supports_meeting_results(&self) -> bool {
        self.compatible && self.meeting_results
    }

    /// Each account has one agent whose terminal can be opened.
    pub fn supports_account_agents(&self) -> bool {
        self.compatible && self.account_agents
    }

    /// A check can read one linked account that the person picks.
    pub fn supports_source_links(&self) -> bool {
        self.compatible && self.source_links
    }

    pub fn supports_geni_cancel(&self) -> bool {
        self.compatible && self.geni_cancel
    }

    pub fn supports_geni_skills(&self) -> bool {
        self.compatible && self.geni_skills
    }

    pub fn supports_linked_agent_tasks(&self) -> bool {
        self.compatible && self.linked_agent_tasks
    }

    pub fn supports_agent_groups(&self) -> bool {
        self.compatible && self.agent_groups
    }

    pub fn supports_agent_usage(&self) -> bool {
        self.compatible && self.agent_usage
    }

    /// Whether agents say themselves what they do. An older host takes that
    /// from their screens, where it flickers.
    pub fn knows_agent_states(&self) -> bool {
        self.compatible && self.agent_states
    }

    fn host_info(&mut self) -> io::Result<Reply> {
        self.compatible = false;
        let reply = self.exchange(Action::HostInfo)?;
        let reply = self.check_version_error(reply)?;
        match &reply {
            Reply::HostInfo {
                protocol,
                damaged,
                staged,
                task_removal,
                inbox_handling,
                inbox_discussion,
                inbox_notes,
                meeting_followups,
                letter_suggestions,
                paired_project_tasks,
                paired_services,
                paired_schedules,
                service_agents,
                agent_usage,
                agent_states,
                agent_groups,
                linked_agent_tasks,
                hand_back,
                geni_cancel,
                geni_skills,
                geni_goals,
                geni_checks,
                automatic_tasks,
                task_accounts,
                task_changes,
                weekly_schedules,
                geni_workspace,
                geni_work,
                geni_sessions,
                geni_rooms,
                session_tools,
                looks_only,
                geni_threads,
                geni_setup,
                chat_quotes,
                agent_directory,
                shell_output,
                session_safe_updates,
                codex_async_questions,
                agent_start,
                plans,
                saved_calls,
                meeting_planner,
                meeting_reviews,
                meeting_requests,
                meeting_results,
                source_links,
                account_agents,
                voice,
                take_over,
                profile_choices,
                geni_control,
                sign_out,
                device_names,
                account_plan,
                ..
            } => {
                self.compatible = *protocol == VERSION;
                self.update_required = !self.compatible;
                self.damaged.clone_from(damaged);
                self.staged = *staged;
                self.task_removal = *task_removal;
                self.inbox_handling = *inbox_handling;
                self.inbox_discussion = *inbox_discussion;
                self.inbox_notes = *inbox_notes;
                self.meeting_followups = *meeting_followups;
                self.letter_suggestions = *letter_suggestions;
                self.paired_project_tasks = *paired_project_tasks;
                self.paired_services = *paired_services;
                self.paired_schedules = *paired_schedules;
                self.service_agents = *service_agents;
                self.agent_usage = *agent_usage;
                self.agent_states = *agent_states;
                self.agent_groups = *agent_groups;
                self.linked_agent_tasks = *linked_agent_tasks;
                self.hand_back = *hand_back;
                self.geni_cancel = *geni_cancel;
                self.geni_skills = *geni_skills;
                self.geni_goals = *geni_goals;
                self.geni_checks = *geni_checks;
                self.automatic_tasks = *automatic_tasks;
                self.task_accounts = *task_accounts;
                self.task_changes = *task_changes;
                self.weekly_schedules = *weekly_schedules;
                self.geni_workspace = *geni_workspace;
                self.geni_work = *geni_work;
                self.geni_sessions = *geni_sessions;
                self.geni_rooms = *geni_rooms;
                self.session_tools = *session_tools;
                self.looks_only = *looks_only;
                self.geni_threads = *geni_threads;
                self.geni_setup = *geni_setup;
                self.chat_quotes = *chat_quotes;
                self.agent_directory = *agent_directory;
                self.shell_output = *shell_output;
                self.session_safe_updates = *session_safe_updates;
                self.codex_async_questions = *codex_async_questions;
                self.agent_start = *agent_start;
                self.plans = *plans;
                self.saved_calls = *saved_calls;
                self.meeting_planner = *meeting_planner;
                self.meeting_reviews = *meeting_reviews;
                self.meeting_requests = *meeting_requests;
                self.meeting_results = *meeting_results;
                self.source_links = *source_links;
                self.account_agents = *account_agents;
                self.voice = *voice;
                self.take_over = *take_over;
                self.profile_choices = *profile_choices;
                self.geni_control = *geni_control;
                self.sign_out = *sign_out;
                self.device_names = *device_names;
                self.account_plan = *account_plan;
                #[cfg(windows)]
                {
                    self.pending_desktop = pending_desktop::root(&self.endpoint, &reply);
                }
            }
            Reply::Error(_) => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The host did not report its session protocol",
                ));
            }
        }
        Ok(reply)
    }

    fn check_version_error(&mut self, reply: Reply) -> io::Result<Reply> {
        if matches!(&reply, Reply::Error(message) if message == UPDATE_REQUIRED
            || message == "Incompatible session protocol. Update Togle Native Dev.")
        {
            self.compatible = false;
            self.update_required = true;
            Err(io::Error::new(io::ErrorKind::Unsupported, UPDATE_REQUIRED))
        } else {
            Ok(reply)
        }
    }

    fn exchange(&mut self, action: Action) -> io::Result<Reply> {
        // A later request can reconnect after an update. Never resend a failed request.
        if self.stream.is_none() {
            self.stream = Some(connect_stream(&self.endpoint)?);
            self.generation = self.generation.saturating_add(1);
        }
        let stream = self.stream.as_mut().expect("connected to the host");
        let request = Request {
            version: VERSION,
            action,
        };
        let reply = write_frame(stream, &request)
            .and_then(|()| read_frame(stream))
            .and_then(|response| {
                response.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::UnexpectedEof, "Host disconnected")
                })
            });
        if reply.is_err() {
            self.stream = None;
            self.compatible = false;
        }
        reply
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Goes up with every request that can change something. What another
    /// connection read before that is out of date.
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Relaxed)
    }

    /// Another connection of this window changed something.
    pub fn changed(&self) {
        self.changes.fetch_add(1, Ordering::Relaxed);
    }
}

fn connect_stream(path: &Path) -> io::Result<Stream> {
    #[cfg(unix)]
    server::check_directory(path, false)?;
    Stream::connect(endpoint(path)?)
}

mod cli;
