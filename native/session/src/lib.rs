use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use std::path::PathBuf;

mod cell;
mod chat;
pub use cell::{CellStyle, ColorSource};
pub use chat::{
    ChatDelivery, ChatMeta, ChatSteps, CliContinuation, CliTakeover, PAIRED_MESSAGE_UNITS,
    PAIRED_REPLY_UNITS, keep_older, paired_text,
};
pub mod assistant;
pub mod calls;
pub mod checks;
pub mod codex_questions;
pub mod credentials;
mod display_names;
pub use display_names::DisplayNames;
pub mod geni_connections;
pub mod geni_history;
pub mod geni_manage;
pub mod geni_work;
pub mod geni_workspace;
pub mod goals;
pub mod memory;
pub mod models;
pub mod planner;
pub mod schedules;
pub mod server_setup;
pub mod service_agents;
pub mod skills;
pub mod task_launch;
pub mod voice;
use goals::{GoalCommand, GoalResult};
use skills::{SkillCommand, SkillResult, SkillRevision};
mod activity;
pub use activity::{GeniActivity, UpcomingJobs};
mod agent_programs;
mod agent_status;
pub use agent_programs::{
    AgentDirectory, AgentProgram, ListedAgent, ProgramExit, TASK_WORDS, TerminalAgent,
    agent_problem, agent_program_id,
};
pub use agent_status::AgentStatus;
mod agent_start;
pub use agent_start::{AgentStart, AgentStarted, TITLE_LENGTH, WindowRequest};
pub mod agent_work;
mod groups;
pub use groups::{
    AgentGroup, AgentGroups, GroupAccess, GroupChange, SharedAgentGroup, SharedGroupChange,
    SharedGroupKind, SortedTask, SubjectFold, Subjects, project_folder,
};
mod cursor;
pub use cursor::CursorShape;
mod packed;
pub use packed::{
    LARGE_TERMINAL_CELLS, PackedFrame, ScreenView, TERMINAL_SIDE, TerminalLink, TerminalMarks,
};
mod inbox;
pub use inbox::{
    DeviceInboxRequest, DeviceInboxResult, INBOX_LIMIT, InboxAccess, InboxCommand, InboxDiscussion,
    InboxRole, InboxTarget, InboxTurn,
};
pub mod group_reports;
mod project;
mod queue;
mod requests;
pub use requests::{QuestionAnswer, RequestDetails, connector_title};
pub mod quote;
pub use queue::{PairedQueue, QueueState, Taken, TerminalNeed, TurnControl, confirms_delivery};
pub use quote::Quote;
mod usage;
pub use project::{
    PairedProjectTask, ProjectTaskChange, ProjectTaskEdit, ProjectTaskResult, ProjectTaskRevision,
};
pub use usage::{AgentUsage, ProfileUsage};
mod wheel;
pub use wheel::Wheel;
mod input;
pub use input::terminal_chunk_len;

pub const VERSION: u16 = 1;
pub const UPDATE_REQUIRED: &str = "Update required";
pub const OUTPUT_BYTES: usize = 128 * 1024;
pub const INPUT_BYTES: usize = 4 * 1024;
pub const TERMINAL_CELLS: u32 = 4_800;
/// One master agent and up to five ordinary project terminals.
pub const MAX_TERMINAL_PANES: usize = 6;
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct Request<T = Action> {
    pub version: u16,
    pub action: T,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum Action {
    HostInfo,
    ReviewHostUpdate,
    StopUpdateTerminal {
        host: [u8; 16],
        target: UpdateTerminal,
    },
    DeviceSetup,
    ReviewServerAssistant {
        request: server_setup::assistant::Request,
    },
    ReviewServerSharing {
        request: server_setup::sharing::Request,
    },
    SetDeviceProjectTasks {
        device: String,
        enabled: bool,
    },
    SetDeviceChecks {
        device: String,
        enabled: bool,
    },
    SetDeviceGeniHistory {
        device: String,
        enabled: bool,
    },
    SetDeviceGeni {
        device: String,
        enabled: bool,
    },
    SetDeviceWorkspace {
        device: String,
        view: WorkspaceView,
        enabled: bool,
    },
    StartDeviceRead {
        device: String,
        task: Option<String>,
        #[serde(default)]
        include_setup: bool,
        #[serde(default)]
        rich_chat: bool,
    },
    /// Keep the current live sessions and fetch one earlier page on this host.
    StartDeviceHistory {
        device: String,
        window: SessionWindow,
    },
    /// Reads the turns before the first one that a paired device reported.
    StartEarlierPairedChat {
        device: String,
        task: String,
        before: String,
    },
    ServiceAgent {
        folder: PathBuf,
        request: service_agents::Request,
    },
    StartPairedService {
        device: String,
        scope: String,
        request: group_reports::Request,
    },
    StartPairedProjectTasks {
        device: String,
    },
    StartPairedAgentUsage {
        device: String,
    },
    StartPairedTaskChange {
        device: String,
        scope: String,
        change: ProjectTaskChange,
    },
    StartDeviceChatAction {
        device: String,
        task: String,
        request: PairedChatAction,
    },
    StartPairedMessage {
        device: String,
        #[serde(flatten)]
        message: PairedMessage,
    },
    EditPairedChatDraft {
        #[serde(flatten)]
        request: PairedDraftRequest,
    },
    StartDeviceAgentRequest {
        device: String,
        request: DeviceAgentRequest,
    },
    DeviceRead {
        ticket: u64,
    },
    OpenPairedTerminal {
        device: String,
        task: String,
        pane: Option<String>,
        /// This window can follow a terminal that sends its screens.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        live: bool,
    },
    PairedTerminal {
        handle: u64,
        request: PairedTerminalRequest,
    },
    SendDeviceCode {
        email: String,
    },
    VerifyDeviceCode {
        email: String,
        code: SecretText,
    },
    JoinDeviceGroup {
        invitation: SecretText,
        name: String,
        #[serde(default)]
        replace: bool,
    },
    CreateDeviceGroup {
        name: String,
    },
    RecoverDeviceGroup {
        name: String,
        recovery: SecretText,
    },
    DeviceRecoveryKey,
    ManageDevices {
        request: ManageDevices,
    },
    SetDeviceChat {
        device: String,
        enabled: bool,
    },
    SetDeviceTerminal {
        device: String,
        enabled: bool,
    },
    SetDeviceYolo {
        device: String,
        enabled: bool,
    },
    Tasks,
    TaskSuggestions,
    ResolveTaskSuggestion {
        id: u64,
        add: bool,
    },
    ImportMarkdownTasks {
        source: PathBuf,
        apply: bool,
    },
    /// Preview the previous Dev checklist or confirm that exact preview.
    PreviousTasks {
        review: Option<String>,
    },
    QueueAgentTask {
        session: u64,
        pid: u32,
        text: String,
        image: Option<PathBuf>,
    },
    /// Opens an agent, leaves its first words and links its task.
    StartAgentTask {
        start: Box<AgentStart>,
    },
    /// Asks the open window for something, or whether it has looked yet.
    /// `program` limits this to a window of that same build.
    AskWindow {
        request: Option<WindowRequest>,
        program: Option<PathBuf>,
    },
    /// The open window looks for a request.
    TakeWindowRequest {
        program: PathBuf,
    },
    SaveTask {
        id: Option<u64>,
        version: Option<u64>,
        title: String,
        notes: String,
        done: bool,
    },
    RemoveTask {
        id: u64,
        version: u64,
        links_version: Option<u64>,
    },
    LinkTaskSession {
        task: u64,
        version: u64,
        #[serde(default)]
        links_version: Option<u64>,
        session: u64,
        linked: bool,
    },
    ScheduledJobs,
    ServiceReports {
        job: u64,
    },
    InboxUnread,
    Inbox {
        target: InboxTarget,
        command: InboxCommand,
    },
    SetInboxHandled {
        update: InboxUpdateRef,
        handled: bool,
    },
    Meetings,
    Meeting {
        id: u64,
    },
    MeetingAudio {
        id: u64,
    },
    StartMeetingCapture {
        id: u64,
        #[serde(default)]
        live: bool,
    },
    PauseMeetingCapture {
        id: u64,
        paused: bool,
    },
    StopMeetingCapture {
        id: u64,
    },
    /// Ends every recording and dictation that this window started.
    ReleaseMicrophone,
    TranscribeMeetingClip {
        id: u64,
        clip: u64,
    },
    PlayMeetingClip {
        id: u64,
        clip: u64,
    },
    StopMeetingPlayback {
        id: u64,
    },
    SaveMeeting {
        id: Option<u64>,
        version: Option<u64>,
        title: String,
        starts_at: Option<i64>,
        calendar: Option<MeetingCalendar>,
    },
    SaveMeetingRecap {
        id: u64,
        version: u64,
        text: String,
        follow_ups: Vec<String>,
    },
    /// Saved calls: what was said, notes, and the agents that work with them.
    Calls {
        command: calls::CallCommand,
    },
    /// Meetings, their calendars, sources and recordings.
    Planner {
        command: planner::PlannerCommand,
    },
    MeetingSources,
    SetMeetingSources {
        id: u64,
        version: u64,
        sources: Vec<MeetingSourceId>,
    },
    PrepareMeeting {
        id: u64,
        version: u64,
        profile: String,
        folder: PathBuf,
    },
    ShareMeetingPreparation {
        id: u64,
        version: u64,
        share: bool,
    },
    ShareMeetingChat {
        id: u64,
        version: u64,
        share: bool,
    },
    AllowDevicePreparation {
        id: u64,
        version: u64,
        allow: bool,
    },
    AllowDeviceCaptions {
        id: u64,
        version: u64,
        allow: bool,
    },
    AskMeetingGeni {
        id: u64,
        text: String,
        include_sources: bool,
        #[serde(default)]
        transcript: Option<u64>,
        #[serde(default)]
        live_transcript: bool,
    },
    Attention,
    ReadAttention {
        ids: Vec<AttentionId>,
    },
    GeniConnection,
    RenameAssistant {
        context: String,
        change: assistant::Rename,
    },
    GeniSkills {
        command: SkillCommand,
    },
    GeniHistory {
        context: String,
        command: geni_history::Command,
    },
    PreviousGeniHistory {
        request: geni_history::Previous,
    },
    GeniMemory {
        context: String,
        command: memory::Command,
    },
    GeniModels {
        context: String,
        command: models::ModelCommand,
    },
    AskGeniWorkspace {
        context: String,
        folder: PathBuf,
        prompt: geni_workspace::Prompt,
    },
    /// Progress, reviews and pages about agent work.
    GeniWork {
        context: String,
        folder: PathBuf,
        request: geni_work::Request,
    },
    GeniChecks {
        context: String,
        folder: Option<PathBuf>,
        command: checks::CheckCommand,
    },
    GeniGoal {
        context: Option<String>,
        command: GoalCommand,
    },
    AskGeniSkill {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        history: Option<String>,
        at: SkillRevision,
        messages: Vec<GeniChatMessage>,
        context: String,
    },
    GeniConnections {
        command: geni_connections::Command,
    },
    GeniManage {
        command: geni_manage::Command,
    },
    UseGeniProfile {
        profile: String,
    },
    SaveGeniConnection {
        model: String,
        key: SecretText,
    },
    AskGeni {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        history: Option<String>,
        messages: Vec<GeniChatMessage>,
        #[serde(default)]
        context: Option<String>,
    },
    GeniAnswer {
        ticket: u64,
    },
    /// Stops an unanswered question from the same window.
    GeniCancel {
        ticket: u64,
    },
    ConnectService {
        service: Service,
        profile: String,
        folder: PathBuf,
        recurring: bool,
    },
    DisconnectCalendar {
        connection: CalendarConnectionRef,
    },
    SaveScheduledJob {
        id: Option<u64>,
        version: Option<u64>,
        schedule: Schedule,
    },
    SetScheduleEnabled {
        id: u64,
        version: u64,
        enabled: bool,
    },
    RemoveScheduledJob {
        id: u64,
        version: u64,
    },
    RunScheduledJob {
        id: u64,
        version: u64,
    },
    AgentGroups {
        known: Option<u64>,
    },
    AgentTurnSeen {
        session: u64,
        pid: u32,
        version: u64,
    },
    ChangeAgentGroups {
        version: u64,
        change: GroupChange,
    },
    AgentUsage,
    LocalSetup,
    /// What a new session can start besides the agents with a Chat.
    AgentDirectory,
    /// Adds an agent by the command that starts it, or changes its command.
    SaveAgentProgram {
        id: Option<String>,
        name: String,
        command: String,
    },
    /// Puts an agent on Togle's lists or takes it off.
    ListAgent {
        agent: ListedAgent,
        listed: bool,
    },
    StartAgentProgram {
        id: String,
        folder: PathBuf,
        task: String,
    },
    /// Types a task that still waits above the terminal, without Enter.
    TypeAgentTask {
        session: u64,
    },
    InstallAgent {
        provider: Provider,
    },
    SaveProfile {
        provider: Provider,
        id: Option<String>,
        name: String,
    },
    #[serde(alias = "launch_profile_chat")]
    LaunchProfile {
        provider: Provider,
        id: String,
        folder: PathBuf,
    },
    SignInCodex {
        id: String,
        device_code: bool,
    },
    SignInProfile {
        provider: Provider,
        id: String,
    },
    StartProjectShell {
        folder: PathBuf,
    },
    Start {
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
    },
    OpenShell {
        parent: u64,
    },
    StartCodex {
        program: PathBuf,
        profile: String,
        folder: PathBuf,
    },
    ResumeCli {
        session: u64,
    },
    ResumeCodex {
        session: u64,
    },
    /// Someone has this conversation open in a terminal. That program ends,
    /// and the conversation goes on here.
    TakeOver {
        session: u64,
    },
    CodexChat {
        session: u64,
    },
    EarlierChat {
        session: u64,
        before: String,
    },
    /// Resolve a local, interactive CLI by its existing conversation.
    #[cfg(windows)]
    LocalConsole {
        session: u64,
    },
    /// A displayed attachment, addressed by its message. No file paths cross IPC.
    ChatPicture {
        session: u64,
        message: String,
        image: u64,
        #[serde(default)]
        large: bool,
    },
    CodexSend {
        session: u64,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quote: Option<Quote>,
        #[serde(default)]
        draft_version: Option<u64>,
    },
    /// Ends the turn that runs. This message goes in next, before the others
    /// that wait.
    InterruptAndSend {
        session: u64,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quote: Option<Quote>,
        draft_version: Option<u64>,
    },
    SendChatImage {
        session: u64,
        text: String,
        source: PathBuf,
    },
    CodexDraft {
        session: u64,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quote: Option<Quote>,
        version: u64,
    },
    StartDictation {
        session: u64,
    },
    FinishDictation {
        session: u64,
        transcribe: bool,
    },
    Dictation {
        session: u64,
    },
    /// Speech and dictation of this computer. Never sent to a paired device.
    Voice(voice::VoiceCommand),
    AddCodexImage {
        session: u64,
        source: PathBuf,
        version: u64,
    },
    SaveCopiedImage {
        session: u64,
        image: u64,
        destination: PathBuf,
    },
    RemoveCodexImage {
        session: u64,
        image: u64,
        version: u64,
    },
    RemoveCodexMessage {
        session: u64,
        message: u64,
    },
    CodexAnswer {
        session: u64,
        request: u64,
        answers: Vec<(String, String)>,
    },
    CodexDecide {
        session: u64,
        request: u64,
        allow: bool,
        /// The agent stops asking for what the request offers.
        #[serde(default)]
        always: bool,
    },
    CodexInterrupt {
        session: u64,
    },
    ControlTurn {
        session: u64,
        control: TurnControl,
    },
    SetCodexYolo {
        session: u64,
        enabled: bool,
        version: u64,
    },
    OpenCodexTerminal {
        session: u64,
    },
    List,
    Read {
        session: u64,
        after: u64,
    },
    Screen {
        session: u64,
        revision: Option<u64>,
        #[serde(default)]
        history_rows: u32,
        /// The viewer reads a packed picture, so the screen can be large.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        packed: bool,
    },
    Acquire {
        session: u64,
    },
    HandBackAgent {
        session: u64,
        pid: u32,
    },
    AttachAgent {
        session: u64,
        pid: u32,
    },
    Release {
        session: u64,
    },
    Input {
        session: u64,
        sequence: u64,
        bytes: Vec<u8>,
    },
    FinishAgent {
        session: u64,
        sequence: u64,
        pid: u32,
    },
    Resize {
        session: u64,
        cols: u16,
        rows: u16,
    },
    Stop {
        session: u64,
    },
    /// Offered with `Session::commands_running`.
    EndCommands {
        session: u64,
    },
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateTerminal {
    pub session: u64,
    pub pid: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateBlocker {
    pub title: String,
    pub folder: Option<PathBuf>,
    pub terminal: Option<UpdateTerminal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub id: u64,
    pub pid: u32,
    pub folder: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    #[serde(default)]
    pub ended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_profile: Option<String>,
    /// The provider running in this pane. Its input and output use the same PTY as Terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli: Option<AgentProfile>,
    /// Another agent, which has no Chat. This pane shows its own screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<AgentProgram>,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub sign_in: bool,
    #[serde(default)]
    pub waiting: u16,
    #[serde(default)]
    pub working: bool,
    /// What the CLI adapter has observed. Hosts before this field report
    /// only working, pending decisions and the lifetime of the process.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_status: Option<AgentStatus>,
    /// Someone stopped the agent, and a command it started goes on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub commands_running: bool,
    /// Only on a local list snapshot, for a completed, unseen CLI turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_turn: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_job: Option<u64>,
    #[serde(default)]
    pub can_resume: bool,
    /// Older local snapshot marker. No transport is implied by this flag.
    #[serde(default, rename = "acp", skip_serializing_if = "std::ops::Not::not")]
    pub legacy_chat: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportedConversation>,
    /// Set while this conversation belongs to an agent program outside Togle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<Outside>,
}

/// Where a conversation that Togle did not start is open now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outside {
    /// No program has it open. It can continue in Togle.
    Saved,
    /// Someone runs it in a terminal of their own.
    Terminal,
    /// Another app shows it, such as a code editor.
    Window,
    /// The agent runs it in the background, without a screen.
    Background,
}

impl Session {
    /// Someone runs it in a program of their own, and answers it there.
    pub fn elsewhere(&self) -> bool {
        matches!(self.outside, Some(Outside::Terminal | Outside::Window))
    }

    /// Claude Code in a terminal can end there and go on in Togle.
    pub fn can_move_here(&self) -> bool {
        let claude = |cli: &AgentProfile| cli.provider == Provider::Claude;
        self.outside == Some(Outside::Terminal) && self.cli.as_ref().is_some_and(claude)
    }

    /// Only the root of an interactive agent session belongs in Agents.
    /// Saved conversations keep their original root identity after exit.
    pub fn agent_item(&self) -> bool {
        self.parent.is_none()
            && self.background_job.is_none()
            && !self.sign_in
            && (self.has_chat() || self.program.is_some())
    }

    /// Project terminals are leaves. Folder names, titles and profile names
    /// are not unique and cannot establish ownership.
    pub fn shell_of(&self, root: &Session) -> bool {
        root.parent.is_none()
            && !root.sign_in
            && root.background_job.is_none()
            && self.id != root.id
            && self.parent == Some(root.id)
            && self.folder == root.folder
            && !self.sign_in
            && self.background_job.is_none()
            && !self.has_chat()
            && self.program.is_none()
    }

    pub fn has_chat(&self) -> bool {
        self.codex_profile.is_some() || self.terminal_history() || self.imported.is_some()
    }

    pub fn terminal_history(&self) -> bool {
        self.cli.is_some() || self.legacy_chat
    }

    pub fn opens_terminal(&self) -> bool {
        // A running scheduled CLI is a batch job. It has no interactive PTY.
        self.cli.is_some() && !self.ended && self.background_job.is_none() || !self.has_chat()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedConversation {
    pub provider: Provider,
    pub profile: String,
    pub thread: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Codex,
    Claude,
    Hermes,
}

impl Provider {
    pub const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Hermes];

    pub fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Hermes => "hermes",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Hermes => "Hermes",
        }
    }

    pub fn home_variable(self) -> &'static str {
        match self {
            Self::Codex => "CODEX_HOME",
            Self::Claude => "CLAUDE_CONFIG_DIR",
            Self::Hermes => "HERMES_HOME",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentProfile {
    pub provider: Provider,
    pub id: String,
    pub name: String,
}

impl AgentProfile {
    /// Only an explicit nickname may appear in the account part of a
    /// shared session. A missing nickname falls back to the provider icon.
    pub fn valid_shared_name(name: &str) -> bool {
        !name.is_empty()
            && name.trim() == name
            && name.encode_utf16().count() <= 50
            && !name.chars().any(|c| {
                c.is_control()
                    || matches!(c, '@'|'/'|'\\'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
    }

    pub fn label(&self) -> String {
        format!("{} · {}", self.name, self.provider.label())
    }

    /// Unprefixed keys belong to Codex. The other CLIs can run a check
    /// on request but cannot supply a verified allowance for automatic checks.
    pub fn supports_recurring_checks(schedule_key: &str) -> bool {
        !schedule_key.is_empty() && !schedule_key.contains(':')
    }

    pub fn schedule_key(&self) -> String {
        match self.provider {
            Provider::Codex => self.id.clone(),
            provider => format!("{}:{}", provider.key(), self.id),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct LocalSetup {
    pub agents: Vec<InstalledAgent>,
    pub profiles: Vec<AgentProfile>,
}

impl LocalSetup {
    pub fn background_profiles(&self) -> Vec<&AgentProfile> {
        self.profiles
            .iter()
            .filter(|profile| {
                self.agents
                    .iter()
                    .any(|agent| agent.provider == profile.provider && agent.executable.is_some())
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct InstallProgress {
    pub received: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManagedAgentVersion {
    pub installed: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InstalledAgent {
    pub provider: Provider,
    pub executable: Option<PathBuf>,
    /// Present only when the active program is maintained by this host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed: Option<ManagedAgentVersion>,
    #[serde(default)]
    pub can_install: bool,
    #[serde(default)]
    pub installing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_progress: Option<InstallProgress>,
    #[serde(default)]
    pub install_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "operation")]
pub enum DeviceAgentRequest {
    Inventory,
    Organize {
        revision: String,
        change: SharedGroupChange,
    },
    Install {
        provider: Provider,
    },
    AddProfile {
        provider: Provider,
        name: String,
    },
    #[serde(alias = "start_chat")]
    Start {
        provider: Provider,
        profile: String,
        /// Inside the shared folder, with "/" between the names. Empty is the
        /// shared folder itself. Only for a host that lists its folders.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        folder: String,
    },
    /// The folders directly inside a shared one.
    Folders {
        folder: String,
        offset: usize,
    },
    CreateFolder {
        parent: String,
        name: String,
    },
    SignIn {
        profile: String,
    },
    SignInStatus {
        profile: String,
    },
    CancelSignIn {
        profile: String,
    },
}

impl DeviceAgentRequest {
    pub fn mutates(&self) -> bool {
        !matches!(
            self,
            Self::Inventory | Self::SignInStatus { .. } | Self::Folders { .. }
        )
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedMessage {
    pub task: String,
    pub text: String,
    pub image: Option<PathBuf>,
    pub conversation: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub link_task: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceAgentSetup {
    #[serde(default, skip_serializing_if = "is_false")]
    pub create_tasks: bool,
    /// It lists the folders inside the shared one and starts agents in them.
    #[serde(default, skip_serializing_if = "is_false")]
    pub browse_folders: bool,
    pub folder: String,
    pub agents: Vec<DeviceAgent>,
    pub profiles: Vec<AgentProfile>,
}

/// A page of the folders directly inside a shared one. Paths begin there, so
/// a device never learns where the folder is on the disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFolders {
    pub path: String,
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceAgent {
    pub provider: Provider,
    pub installed: bool,
    pub can_install: bool,
    pub installing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_progress: Option<InstallProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "data")]
pub enum DeviceAgentResult {
    Setup(DeviceAgentSetup),
    Arranged,
    Started(String),
    Folders(SharedFolders),
    FolderCreated(String),
    SignIn(DeviceSignIn),
    Unavailable,
    Error(String),
}

pub const CODEX_DEVICE_PAGE: &str = "https://auth.openai.com/codex/device";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSignInState {
    Starting,
    Waiting,
    Canceling,
    Canceled,
    Connected,
    Failed,
    Expired,
}

impl DeviceSignInState {
    pub fn is_pending(self) -> bool {
        matches!(self, Self::Starting | Self::Waiting | Self::Canceling)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceSignIn {
    pub profile: String,
    pub state: DeviceSignInState,
    pub code: Option<SecretText>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub version: u64,
    pub title: String,
    pub notes: String,
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links_version: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    Once,
    Daily,
    Weekdays,
    Every30Minutes,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub title: String,
    pub instructions: String,
    pub profile: String,
    pub folder: PathBuf,
    pub first_day: String,
    pub time: String,
    pub timezone: String,
    pub repeat: Repeat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<Service>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Email,
    Slack,
    Jira,
    Github,
    Calendar,
}

impl Service {
    pub const INBOX: [Self; 4] = [Self::Email, Self::Slack, Self::Jira, Self::Github];

    pub fn is_inbox(self) -> bool {
        Self::INBOX.contains(&self)
    }

    /// Keep existing email, Slack and Jira grants scoped to the services
    /// that were listed when a person granted them.
    pub fn setup_permission(self) -> WorkspaceView {
        match self {
            Self::Email | Self::Slack | Self::Jira => WorkspaceView::InboxAgents,
            Self::Github => WorkspaceView::GithubAgents,
            Self::Calendar => WorkspaceView::CalendarAgents,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Slack => "slack",
            Self::Jira => "jira",
            Self::Github => "github",
            Self::Calendar => "calendar",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Email => "Email",
            Self::Slack => "Slack",
            Self::Jira => "Jira",
            Self::Github => "GitHub",
            Self::Calendar => "Calendar",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServiceReport {
    pub job: u64,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_run: Option<u64>,
    pub rows: ServiceRows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxUpdateRef {
    pub job: u64,
    pub checked_at: i64,
    pub published_run: Option<u64>,
    pub index: usize,
    pub version: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ServiceRows {
    Inbox {
        items: Vec<InboxItem>,
    },
    Calendar {
        events: Vec<CalendarEvent>,
        complete: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxItem {
    pub title: String,
    pub sender: Option<String>,
    pub due: Option<String>,
    pub urgent: bool,
    pub next: String,
    pub draft: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub handled: bool,
    #[serde(default)]
    pub state_version: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub remote: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingCalendar {
    pub job: u64,
    pub event: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeetingAudio {
    pub available: bool,
    pub capturing: bool,
    pub paused: bool,
    pub can_control: bool,
    pub clips: Vec<MeetingClip>,
    pub notice: Option<String>,
    #[serde(default)]
    pub live_transcript: Option<String>,
    #[serde(default)]
    pub playing: Option<u64>,
    #[serde(default)]
    pub can_stop_playback: bool,
}

impl MeetingAudio {
    pub fn can_review_recap(&self) -> bool {
        self.available && !self.capturing && self.clips.iter().any(|clip| clip.seconds > 0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeetingClip {
    pub id: u64,
    pub seconds: u32,
    pub transcribing: bool,
    pub transcript: Option<String>,
    #[serde(default)]
    pub live_caption: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum MeetingSourceId {
    Agent(u64),
    Inbox(u64),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeetingSource {
    pub id: MeetingSourceId,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Meeting {
    pub id: u64,
    pub version: u64,
    pub title: String,
    pub starts_at: Option<i64>,
    pub calendar: Option<MeetingCalendar>,
    pub sources: Vec<MeetingSource>,
    pub preparation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recap: Option<MeetingRecap>,
    #[serde(default)]
    pub share_preparation: bool,
    #[serde(default)]
    pub share_chat: bool,
    #[serde(default)]
    pub device_preparation: bool,
    #[serde(default)]
    pub preparation_current: bool,
    #[serde(default)]
    pub device_captions: bool,
    #[serde(default = "is_private_meeting_chat")]
    pub geni_private_sources: bool,
    pub preparation_job: Option<u64>,
    #[serde(default)]
    pub geni_history: Vec<GeniChatMessage>,
    #[serde(default)]
    pub geni_context: Option<String>,
    #[serde(default)]
    pub geni_context_start: usize,
    /// The part of `geni_history` from here on was asked after the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geni_after: Option<usize>,
    /// How long it takes. Records from before lengths existed have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guests: Vec<String>,
    /// Off its calendar. What was prepared for it is kept.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cancelled: bool,
    /// The event of a Google or Outlook calendar that this computer is signed in to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direct: Option<planner::direct::DirectLink>,
    /// Tasks that the person linked to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<u64>,
    /// A source says something else than when the brief was written.
    #[serde(default, skip_serializing_if = "is_false")]
    pub brief_outdated: bool,
    /// Lists leave the private texts out and say here which of them exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<planner::Holds>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeetingRecap {
    pub text: String,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub follow_ups: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskSuggestion {
    pub id: u64,
    pub meeting: u64,
    pub meeting_title: String,
    pub text: String,
}

fn is_private_meeting_chat() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "data")]
pub enum DeviceMeetingResult {
    Preparing,
    Unavailable,
    Error(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub id: u64,
    pub version: u64,
    pub schedule: Schedule,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub enable_on_success: bool,
    pub next_at: Option<i64>,
    pub latest: Option<JobRun>,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Starting,
    Working,
    Finished,
    Failed,
    Interrupted,
    Skipped,
}

impl JobState {
    pub fn active(self) -> bool {
        matches!(self, Self::Starting | Self::Working)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobRun {
    pub id: u64,
    pub at: i64,
    pub state: JobState,
    pub session: Option<u64>,
    pub notice: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CalendarConnectionRef {
    pub job: u64,
    pub version: u64,
    pub profile: String,
    pub folder: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ScheduledJobs {
    pub jobs: Vec<ScheduledJob>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub calendar_disconnect: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub schedule_removal: bool,
    /// This host can also remove an Inbox agent. Older hosts refuse it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub agent_removal: bool,
    /// Titles only. Old runs stay available when the job has been removed.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub past_jobs: std::collections::BTreeMap<u64, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phone_jobs: Vec<u64>,
    pub today: String,
    pub timezone: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub history: std::collections::BTreeMap<u64, Vec<JobRun>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AttentionId {
    pub session: u64,
    pub request: u64,
}

/// A link to a waiting master on the paired host. No prompt, account
/// credentials, terminal contents or permission to act travels with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceNotice {
    pub id: AttentionId,
    pub question: bool,
    pub unread: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Attention {
    pub id: AttentionId,
    pub label: String,
    /// The CLI that waits. An older host doesn't report it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    pub question: bool,
    pub unread: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretText(pub String);

impl Drop for SecretText {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

impl std::fmt::Debug for SecretText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[redacted]")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GeniConnection {
    pub available: bool,
    #[serde(default)]
    pub memory: bool,
    #[serde(default)]
    pub history: bool,
    /// Absent on older hosts and when no connection is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_model: Option<models::ChatModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant: Option<assistant::Identity>,
    pub model: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    /// What a person should know about Geni's saved files, such as a key store that takes no key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<String>,
}

impl GeniConnection {
    pub fn connected(&self) -> bool {
        self.model.is_some() || self.profile.is_some()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GeniChatMessage {
    pub user: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceGeniScope {
    pub grant: String,
    pub connection: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum DeviceGeniRequest {
    Status,
    RenameAssistant {
        scope: DeviceGeniScope,
        change: assistant::Rename,
    },
    Workspace {
        scope: DeviceGeniScope,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grant: Option<String>,
        /// Last delivered desktop ticket, only for a conversation without shared history.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous: Option<String>,
        prompt: geni_workspace::Prompt,
    },
    Work {
        scope: DeviceGeniScope,
        request: geni_work::Request,
    },
    Checks {
        scope: DeviceGeniScope,
        grant: String,
        command: checks::CheckCommand,
    },
    History {
        scope: DeviceGeniScope,
        command: geni_history::Command,
    },
    Memory {
        scope: DeviceGeniScope,
        command: memory::Command,
    },
    Models {
        scope: DeviceGeniScope,
        command: models::ModelCommand,
    },
    Goal {
        scope: DeviceGeniScope,
        command: GoalCommand,
    },
    Skills {
        scope: DeviceGeniScope,
        command: SkillCommand,
    },
    /// The workspace that this phone uses, and how Geni works in it.
    Manage {
        scope: DeviceGeniScope,
        command: geni_manage::Command,
    },
    AskSkill {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        history: Option<String>,
        scope: DeviceGeniScope,
        at: SkillRevision,
        messages: Vec<GeniChatMessage>,
    },
    ReadAttention {
        scope: DeviceGeniScope,
        ids: Vec<AttentionId>,
    },
    Activity {
        scope: DeviceGeniScope,
    },
    Ask {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        history: Option<String>,
        scope: DeviceGeniScope,
        messages: Vec<GeniChatMessage>,
    },
    Answer {
        scope: DeviceGeniScope,
        ticket: String,
    },
    Cancel {
        scope: DeviceGeniScope,
        ticket: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum DeviceGeniResult {
    Denied,
    ConversationExpired,
    Renamed {
        assistant: assistant::Identity,
    },
    Workspace {
        data: geni_workspace::Answer,
    },
    Work {
        data: geni_work::Response,
    },
    Checks {
        data: checks::CheckView,
    },
    History {
        data: geni_history::View,
    },
    Memory {
        data: memory::View,
    },
    Models {
        data: models::ModelView,
    },
    AttentionRead {
        ids: Vec<AttentionId>,
    },
    NoConnection,
    Skills {
        data: SkillResult,
    },
    Manage {
        data: Box<geni_manage::View>,
    },
    Goal {
        data: GoalResult,
    },
    Ready {
        scope: DeviceGeniScope,
        #[serde(default)]
        skills: bool,
        #[serde(default)]
        goals: bool,
        #[serde(default)]
        models: bool,
        #[serde(default)]
        memory: bool,
        #[serde(default)]
        history: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        assistant: Option<assistant::Identity>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checks: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scheduling: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        choose_schedule_host: bool,
        /// This host answers `Manage`.
        #[serde(default, skip_serializing_if = "is_false")]
        manage: bool,
        #[serde(default)]
        model: Option<String>,
        /// Answers about agent work, with reviews and pages.
        #[serde(default, skip_serializing_if = "is_false")]
        work: bool,
    },
    Activity {
        report: GeniActivity,
    },
    Started {
        ticket: String,
    },
    Pending,
    Answer {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receipt: Option<geni_history::Receipt>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work: Option<Box<geni_work::Outcome>>,
    },
    Canceled,
    Unavailable,
    Error {
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeniScreen {
    Profiles,
    EmailSetup,
    SlackSetup,
    JiraSetup,
    GithubSetup,
    CalendarSetup,
    Agents,
    Tasks,
    Scheduled,
    AiConnection,
    Inbox,
    Meetings,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GeniResponse {
    pub text: String,
    pub screen: Option<GeniScreen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Box<geni_work::Outcome>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
    pub ready: bool,
    pub working: bool,
    pub disconnected: bool,
    #[serde(default)]
    pub can_resume: bool,
    #[serde(default)]
    pub can_save_copied_images: bool,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub earlier: bool,
    pub pending: Vec<ChatRequest>,
    pub notice: Option<String>,
    pub draft: Draft,
    pub queued: Vec<QueuedMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delivered_replies: Vec<DeliveredReply>,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub yolo: Yolo,
    /// A turn runs that Stop can end.
    #[serde(default)]
    pub can_interrupt: bool,
    #[serde(default)]
    pub queue: QueueState,
    /// The agent waits for a person in its own terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<TerminalNeed>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Yolo {
    pub enabled: bool,
    pub version: u64,
    /// Someone can switch it for this session.
    #[serde(default)]
    pub available: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    /// The provider's reported model and effort, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<agent_work::AgentModel>,
    pub session_tokens: Option<u64>,
    pub primary: Option<LimitWindow>,
    pub secondary: Option<LimitWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUsage>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextUsage {
    pub used: u64,
    pub capacity: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<SessionCost>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionCost {
    pub amount: f64,
    pub currency: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitWindow {
    pub used_percent: u16,
    pub duration_mins: Option<u32>,
    pub resets_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueuedMessage {
    pub id: u64,
    pub text: String,
    pub state: Delivery,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_receipt: Option<LegacyReceipt>,
    #[serde(default)]
    pub images: Vec<ImageAttachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_reply: Option<PairedReply>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedReply {
    pub device: String,
    pub membership: u64,
    pub request: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeliveredReply {
    pub origin: PairedReply,
    pub message: String,
}

impl DeliveredReply {
    pub fn record(window: &mut Vec<Self>, origin: PairedReply, message: String) {
        window.push(Self { origin, message });
        let overflow = window.len().saturating_sub(48);
        window.drain(..overflow);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyReceipt {
    TogleQueue,
    AgentQueue,
    Sending,
    HandedToAgent,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Queued,
    Sending,
    Unconfirmed,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Draft {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Quote>,
    pub version: u64,
    #[serde(default)]
    pub images: Vec<ImageAttachment>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageAttachment {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub copied: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    #[serde(flatten)]
    pub meta: ChatMeta,
    pub id: String,
    pub user: bool,
    pub text: String,
    #[serde(default)]
    pub images: Vec<ImageAttachment>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatPage {
    pub messages: Vec<ChatMessage>,
    pub earlier: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatRequest {
    pub id: u64,
    pub prompt: Prompt,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Prompt {
    Questions {
        questions: Vec<Question>,
    },
    Command {
        command: String,
        folder: String,
        approve: bool,
        deny: bool,
        #[serde(default)]
        details: RequestDetails,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub text: String,
    pub options: Vec<String>,
    pub free: bool,
    pub secret: bool,
    /// The text is a plan that the agent wrote.
    #[serde(default)]
    pub plan: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Output {
    pub start: u64,
    pub next: u64,
    pub bytes: Vec<u8>,
    pub exit_code: Option<u32>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    #[serde(default, skip_serializing_if = "CellStyle::is_default")]
    pub style: CellStyle,
    pub text: String,
    pub foreground: Rgb,
    pub background: Rgb,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub rows: Vec<Vec<Cell>>,
    pub background: Rgb,
    pub cursor: Option<(u16, u16)>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Screen {
    pub revision: u64,
    pub frame: Option<Frame>,
    pub exit_code: Option<u32>,
    pub history_rows: u32,
    /// How many rows above the live screen can still be read. An earlier
    /// host does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<u64>,
    /// Comes with each new picture. An earlier host sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ScreenView>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "data")]
pub enum Reply {
    DeviceSetup(DeviceSetup),
    ServerSharing(server_setup::sharing::Review),
    ServerAssistant(server_setup::assistant::Review),
    DeviceRecoveryKey(SecretText),
    DeviceReadTicket(u64),
    DeviceReadPending,
    PairedAgentUsage {
        device: String,
        report: Option<AgentUsage>,
    },
    PairedTaskCreated {
        id: u64,
        scope: String,
    },
    ServiceAgent(service_agents::Response),
    PairedService {
        device: String,
        scope: String,
        response: group_reports::Response,
    },
    PairedProjectTasks {
        device: String,
        scope: String,
        tasks: Option<Vec<PairedProjectTask>>,
    },
    DeviceAgentResult(DeviceAgentResult),
    DeviceSessions(Vec<SharedSession>),
    PairedSessions {
        sessions: Vec<SharedSession>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        history: Option<SessionPage>,
        can_setup: bool,
        /// The other host's current grant. None denotes an older report.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        can_usage: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        services: Option<group_reports::Status>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group_access: Option<GroupAccess>,
    },
    SharedChat(Vec<SharedMessage>),
    PairedTerminal(PairedTerminalView),
    PairedTerminalFiles(Vec<String>),
    CommandsEnded(usize),
    PairedChat(Box<PairedChat>),
    PairedChatPage(PairedChatPage),
    DeviceChatTicket {
        ticket: u64,
        message_id: Option<String>,
    },
    PairedChatDraft(PairedChatDraft),
    PairedChatDraftTicket {
        draft: PairedChatDraft,
        ticket: Option<u64>,
        notice: Option<String>,
    },
    TaskImport {
        new: usize,
        existing: usize,
        applied: bool,
    },
    PreviousTasks {
        new: usize,
        existing: usize,
        linked: usize,
        missing: usize,
        review: String,
        applied: bool,
    },
    HostInfo {
        revision: String,
        protocol: u16,
        store: u16,
        staged: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        update_review: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        task_removal: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        inbox_handling: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        inbox_discussion: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        meeting_followups: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        paired_project_tasks: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        paired_services: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        paired_schedules: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        service_agents: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        agent_usage: bool,
        /// Agents say themselves whether they work, wait or rest. An older
        /// host takes that from their screens, where it flickers.
        #[serde(default, skip_serializing_if = "is_false")]
        agent_states: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        agent_groups: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        linked_agent_tasks: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        hand_back: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        geni_cancel: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        geni_skills: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        geni_goals: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        geni_checks: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        geni_workspace: bool,
        /// How much of Geni's setup this host knows: 1 has several AI connections, 2 also named workspaces, pausing
        /// and a reserve of one's own.
        #[serde(default)]
        geni_setup: u8,
        #[serde(default, skip_serializing_if = "is_false")]
        geni_work: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        chat_quotes: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        agent_directory: bool,
        /// The host can edit a CLI command without terminating its live
        /// sessions and checks for pending input before offering to close.
        #[serde(default, skip_serializing_if = "is_false")]
        session_safe_updates: bool,
        /// The host follows individual asynchronous Codex questions itself.
        #[serde(default, skip_serializing_if = "is_false")]
        codex_async_questions: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        agent_start: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        saved_calls: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        meeting_planner: bool,
        /// The host hears speech: it was built with audio support.
        #[serde(default, skip_serializing_if = "is_false")]
        voice: bool,
        /// Moves a conversation here from a terminal.
        #[serde(default, skip_serializing_if = "is_false")]
        take_over: bool,
    },
    HostUpdateReview {
        host: [u8; 16],
        blockers: Vec<UpdateBlocker>,
    },
    MeetingAudio(MeetingAudio),
    Voice(Box<voice::VoiceReply>),
    Dictation {
        busy: bool,
        text: Option<String>,
    },
    Started(Session),
    AgentStarted(Box<AgentStarted>),
    WindowAsked {
        open: bool,
        waits: bool,
    },
    WindowRequest(Option<WindowRequest>),
    Sessions(Vec<Session>),
    AgentGroups(AgentGroups),
    AgentUsage(AgentUsage),
    LocalSetup(LocalSetup),
    AgentDirectory(AgentDirectory),
    Profile(AgentProfile),
    Tasks(Vec<Task>),
    TaskSuggestions(Vec<TaskSuggestion>),
    TaskSuggestionResolved {
        task: Option<Task>,
    },
    Task(Task),
    ScheduledJobs(ScheduledJobs),
    ServiceReports(Vec<ServiceReport>),
    InboxUnread(usize),
    InboxDiscussion(InboxDiscussion),
    InboxHandled {
        report: ServiceReport,
        unread: usize,
    },
    Meetings(Vec<Meeting>),
    Meeting(Meeting),
    MeetingSources(Vec<MeetingSource>),
    Calls(calls::CallResult),
    Planner(planner::PlannerResult),
    ScheduledJob(ScheduledJob),
    JobRun(JobRun),
    ServiceConnected {
        job: u64,
        run: JobRun,
    },
    Attention(Vec<Attention>),
    GeniConnection(GeniConnection),
    GeniConnections(geni_connections::View),
    GeniManage(Box<geni_manage::View>),
    GeniSkills(SkillResult),
    GeniGoal(GoalResult),
    GeniChecks(checks::CheckView),
    GeniWorkspace(geni_workspace::Answer),
    GeniWork(geni_work::Response),
    GeniHistory(geni_history::View),
    PreviousGeniHistory(geni_history::PreviousResult),
    GeniSaved {
        answer: GeniResponse,
        receipt: geni_history::Receipt,
    },
    GeniMemory(memory::View),
    GeniModels(models::ModelView),
    GeniTicket(u64),
    GeniAnswer(GeniResponse),
    GeniPending,
    Output(Output),
    Screen(Screen),
    ScreenUnavailable,
    Chat(Chat),
    EarlierChat(ChatPage),
    #[cfg(windows)]
    LocalConsole {
        pid: u32,
        created: u64,
    },
    ChatPicture {
        width: u32,
        height: u32,
        rgba: String,
    },
    Draft(Draft),
    Acquired {
        next_input: u64,
    },
    Queued,
    InputNotice(String),
    AttachProgram(PathBuf),
    Ok,
    Error(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeviceSetup {
    pub available: bool,
    /// This computer's own name, as its paired devices show it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub headless: bool,
    pub busy: bool,
    pub email: Option<String>,
    pub paired: bool,
    #[serde(default)]
    pub membership_saved: bool,
    pub notice: Option<String>,
    #[serde(default)]
    pub phones: Vec<PairedPhone>,
    #[serde(default)]
    pub hosts: Vec<PairedHost>,
    #[serde(default)]
    pub shared_project: bool,
    /// Paired devices see every project here, not only the shared folder.
    #[serde(default, skip_serializing_if = "is_false")]
    pub all_projects: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager: Option<DeviceManager>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub server_recipients: Vec<server_setup::sharing::Recipient>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeviceManager {
    pub online: bool,
    pub invite: Option<DeviceInvitation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "stage")]
pub enum DeviceInvitation {
    Share {
        code: SecretText,
        expires_at: u64,
    },
    Review {
        device: String,
        name: String,
        role: String,
        expires_at: u64,
    },
    Enrolling {
        name: String,
        expires_at: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "operation")]
pub enum ManageDevices {
    Invite,
    Approve { device: String },
    Cancel,
    Remove { device: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairedPhone {
    pub device: String,
    pub name: String,
    pub chat: bool,
    #[serde(default)]
    pub terminal: bool,
    #[serde(default)]
    pub project_tasks: bool,
    #[serde(default)]
    pub task_changes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_control: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_creation: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_creation: Option<bool>,
    #[serde(default)]
    pub yolo: bool,
    #[serde(default)]
    pub inbox: bool,
    #[serde(default)]
    pub inbox_chat: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox_agents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_agents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_agents: Option<bool>,
    #[serde(default)]
    pub agent_usage: Option<bool>,
    #[serde(default)]
    pub calendar: bool,
    #[serde(default)]
    pub geni: Option<bool>,
    #[serde(default)]
    pub assistant_history: Option<bool>,
    #[serde(default)]
    pub task_checks: Option<bool>,
    #[serde(default)]
    pub can_start_here: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceView {
    Tasks,
    TaskChanges,
    TaskCreation,
    ScheduleControl,
    ScheduleCreation,
    Inbox,
    InboxChat,
    InboxAgents,
    GithubAgents,
    Calendar,
    CalendarAgents,
    AgentSetup,
    GroupChanges,
    AgentUsage,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairedHost {
    pub device: String,
    pub name: String,
    #[serde(default)]
    pub can_start_here: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_changes: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_creation: Option<bool>,
    #[serde(default)]
    pub server: bool,
    #[serde(default)]
    pub chat_access: Option<bool>,
    #[serde(default)]
    pub terminal_access: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_tasks: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<group_reports::Grants>,
    #[serde(default)]
    pub task_changes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_task_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_usage: Option<bool>,
}

/// Page zero is only the usual recent list. Every later page adds a single
/// bounded set of older sessions to that list. The active conversation can
/// be kept in view when an update changes the order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionWindow {
    pub page: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<u64>,
}

/// The device advertises only whether another page exists. It sends neither
/// hidden session identifiers nor totals for the rest of its history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionPage {
    pub page: u16,
    pub more: bool,
}

impl SessionPage {
    pub fn can_show(self, page: u16) -> bool {
        page < self.page || (self.more && self.page.checked_add(1) == Some(page))
    }

    pub fn browsable(self) -> bool {
        self.page != 0 || self.more
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedSession {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<SharedAgentGroup>,
    #[serde(default)]
    pub agent: String,
    /// For display and search only. Never an identifier or a permission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_label: Option<String>,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub waiting: bool,
    pub title: String,
    pub folder: String,
    pub state: String,
    pub can_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_send: bool,
    #[serde(default)]
    pub terminal: bool,
    /// Its agent runs in a window that Togle did not open.
    #[serde(default, skip_serializing_if = "is_false")]
    pub elsewhere: bool,
    /// Togle runs its agent on that device.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mine: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairedTerminalRequest {
    Read {
        /// The columns and rows of this window, when they changed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<(u16, u16)>,
    },
    /// What came since the last time, only for a terminal that is `live`.
    Follow {
        /// The columns and rows of this window.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<(u16, u16)>,
    },
    Input {
        text: String,
    },
    History {
        rows: u32,
    },
    ChangePane {
        token: String,
        close: Option<String>,
    },
    /// Copies files to the other device. The answer has their paths there.
    Files {
        paths: Vec<PathBuf>,
    },
    Close,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PairedTerminalView {
    pub handle: u64,
    pub screen: Option<PairedTerminalScreen>,
    /// The agent leading this group, including when viewing a sibling shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_status: Option<AgentStatus>,
    pub panes: Option<Vec<SharedTerminalPane>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane_token: Option<String>,
    /// The original CLI exited while ordinary shells are still running.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub master_ended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_notice: Option<String>,
    /// The paired host declined a whole burst. Unlike a notice about
    /// one guarded key, its unsent continuation must be discarded too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub input_refused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_pane: Option<String>,
    /// The other device takes files for its programs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub files: bool,
    /// The other device sends each new screen by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
    /// Latest input receipt. A later one can overtake this view's screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedTerminalScreen {
    pub cols: u16,
    pub rows: u16,
    pub history: u32,
    /// How many bytes the program had time to show when these cells were read.
    /// Earlier hosts only provide the receipt on the view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<u64>,
    /// How many rows ever scrolled out above the live screen.
    #[serde(default)]
    pub scrolled: u64,
    /// How many of them can still be read. An earlier host does not say it.
    #[serde(default)]
    pub kept: Option<u64>,
    /// Who takes the wheel over this screen.
    #[serde(default, skip_serializing_if = "Wheel::is_history")]
    pub wheel: Wheel,
    pub ansi: String,
    #[serde(flatten)]
    pub marks: TerminalMarks,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedTerminalPane {
    pub id: String,
    pub label: String,
}

fn valid_pane_key(s: &str) -> bool {
    s.len() == 22
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl SharedTerminalPane {
    /// Initial session lists and subsequent terminal offers use the same keys.
    pub fn valid_parts(id: &str, label: &str) -> bool {
        id.strip_prefix("pane/").is_some_and(valid_pane_key)
            && label.chars().count() <= 80
            && !label.chars().any(char::is_control)
    }
}

/// Changes apply only to the exact extra terminals reviewed on a live lease.
/// The master is implicit and is never included among the close targets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneOffer {
    #[serde(
        default,
        rename = "masterEnded",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub master_ended: bool,
    pub token: String,
    pub panes: Vec<SharedTerminalPane>,
}

impl PaneOffer {
    pub fn valid(&self) -> bool {
        valid_pane_key(&self.token)
            && self.panes.len() < MAX_TERMINAL_PANES
            && self.panes.iter().enumerate().all(|(i, p)| {
                SharedTerminalPane::valid_parts(&p.id, &p.label)
                    && !self.panes[..i].iter().any(|other| other.id == p.id)
            })
    }

    pub fn allows(&self, token: &str, close: Option<&str>) -> bool {
        self.valid()
            && self.token == token
            && match close {
                None => !self.master_ended && self.panes.len() + 1 < MAX_TERMINAL_PANES,
                Some(id) => self.panes.iter().any(|pane| pane.id == id),
            }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedMessage {
    pub user: bool,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairedChatAction {
    Continue {
        offer: CliContinuation,
    },
    /// Ends the agent in its terminal over there and goes on in Togle.
    TakeOver {
        takeover: CliTakeover,
    },
    Send {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quote: Option<Quote>,
    },
    Choice {
        request: String,
        index: usize,
    },
    /// A direct answer to one current question, never a queued message.
    Answer(QuestionAnswer),
    Decide {
        request: String,
        approval: SecretText,
        allow: bool,
    },
    Stop,
    SendQueued {
        revision: String,
    },
    RemoveQueued {
        revision: String,
        index: usize,
    },
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PairedChat {
    #[serde(default)]
    pub can_stop: bool,
    /// Someone stopped the turn, and it has not ended yet.
    #[serde(default)]
    pub stopping: bool,
    /// Only the agent's own screen can answer what it asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<TerminalNeed>,
    /// A new message would wait until the agent can read it.
    #[serde(default)]
    pub holds: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<PairedQueue>,
    /// What waits in the agent's own queue on that device.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation: Option<CliContinuation>,
    /// Its agent runs it without a window. Togle can open its screen.
    #[serde(default)]
    pub background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takeover: Option<CliTakeover>,
    #[serde(default)]
    pub working: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
    pub messages: Vec<PairedChatMessage>,
    /// The device has more turns from before this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier: Option<String>,
    /// The device still shares the turns from before its report.
    #[serde(default)]
    pub shares_history: bool,
    pub can_send: bool,
    #[serde(default)]
    pub accepts_image: bool,
    #[serde(default)]
    pub accepts_quotes: bool,
    pub pending: Vec<PairedChatRequest>,
    pub receipts: Vec<PairedChatReceipt>,
    #[serde(default)]
    pub runner: Option<String>,
    #[serde(default)]
    pub conversation: Option<String>,
    #[serde(default)]
    pub draft: Option<PairedChatDraft>,
    #[serde(default)]
    pub draft_error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PairedChatDraft {
    pub scope: String,
    pub runner: String,
    pub conversation: String,
    pub version: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Quote>,
    pub pending: Option<PairedDraftReply>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PairedDraftReply {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Quote>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedDraftRequest {
    pub device: String,
    pub task: String,
    pub runner: String,
    pub conversation: String,
    pub scope: String,
    pub version: u64,
    pub edit: PairedDraftEdit,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairedDraftEdit {
    Save {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quote: Option<Quote>,
    },
    Clear {
        id: String,
    },
    Send,
}

/// Turns of a paired conversation from before the ones in its report.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PairedChatPage {
    pub conversation: Option<String>,
    pub messages: Vec<PairedChatMessage>,
    /// The device has more turns from before this one.
    pub earlier: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedChatMessage {
    #[serde(flatten)]
    pub meta: ChatMeta,
    pub user: bool,
    pub text: String,
    pub cursor: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedChatRequest {
    pub id: String,
    #[serde(flatten)]
    pub prompt: PairedChatPrompt,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairedChatPrompt {
    Question {
        question: String,
        choices: Vec<String>,
        /// Offered only by a host that can accept a scoped text answer.
        #[serde(
            default,
            rename = "nativeAnswer",
            skip_serializing_if = "Option::is_none"
        )]
        answer: Option<SecretText>,
    },
    Command {
        command: String,
        folder: String,
        approval: SecretText,
        #[serde(default)]
        danger: Option<String>,
        /// The tool of a connected app. The command then holds what it gets.
        #[serde(default)]
        connector: Option<String>,
    },
    /// The agent wants to change files.
    Edit {
        files: Vec<String>,
        folder: String,
        approval: SecretText,
        #[serde(default)]
        danger: Option<String>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedChatReceipt {
    pub id: String,
    pub state: PairedReplyState,
    pub cursor: Option<String>,
    pub text: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairedReplyState {
    Queued,
    Unconfirmed,
    Delivered,
}

pub fn read_frame<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<Option<T>> {
    let mut size = [0; 4];
    match reader.read(&mut size[..1])? {
        0 => return Ok(None),
        _ => reader.read_exact(&mut size[1..])?,
    }
    let size = u32::from_le_bytes(size) as usize;
    if size > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Frame too large",
        ));
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(io::Error::other)
}

pub fn write_frame(writer: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Frame too large",
        ));
    }
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}
