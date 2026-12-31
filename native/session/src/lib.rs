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
pub mod account_agents;
pub mod account_plan;
pub mod assistant;
pub mod calls;
pub mod checks;
pub mod codex_questions;
pub mod collab;
pub mod credentials;
mod display_names;
pub use display_names::DisplayNames;
pub mod geni_connections;
pub mod geni_history;
pub mod geni_manage;
pub mod geni_threads;
pub mod geni_work;
pub mod geni_workspace;
pub mod github;
pub mod goals;
pub mod launch;
pub mod memory;
pub mod models;
mod parts;
pub mod planner;
pub mod plans;
pub mod reading;
pub mod room;
pub use parts::{EarlierRuns, TaskChanges, TaskMark};
pub mod schedules;
pub mod server_setup;
pub mod service_agents;
pub mod skills;
pub mod source_links;
mod task_account;
pub use task_account::TaskAccount;
pub mod paired_task;
pub mod task_launch;
pub mod team;
pub mod teams;
pub mod transcripts;
pub mod voice;
pub mod whole;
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
pub use agent_start::{
    AgentStart, AgentStarted, TITLE_LENGTH, WindowRequest, one_line, session_title,
};
pub mod agent_work;
pub mod asks;
mod groups;
pub use groups::{
    AgentGroup, AgentGroups, GroupAccess, GroupChange, SharedAgentGroup, SharedGroupChange,
    SharedGroupKind, SortedTask, SubjectFold, Subjects, project_folder, project_key,
};
mod cursor;
pub use cursor::CursorShape;
mod packed;
pub use packed::{
    LARGE_TERMINAL_CELLS, NEW_DRAWING, PackedFrame, SHARED_LINES, ScreenView, TERMINAL_SIDE,
    TerminalLink, TerminalMarks, stands_still,
};
mod inbox;
pub use inbox::{
    DeviceInboxRequest, DeviceInboxResult, INBOX_LIMIT, InboxAccess, InboxAsked, InboxCommand,
    InboxDiscussion, InboxNote, InboxRole, InboxTarget, InboxTurn, LetterSuggestion, REPLY_LIMIT,
};
pub mod group_reports;
mod project;
mod queue;
mod requests;
pub use requests::{
    QuestionAnswer, RequestDetails, SeenRequest, connector_title, in_another_folder,
};
pub mod quote;
pub use queue::{
    PairedQueue, QueueState, Taken, TerminalNeed, TurnControl, confirms_delivery, stop_turn,
};
pub use quote::Quote;
mod usage;
pub use project::{
    PairedProjectTask, ProjectTaskAdd, ProjectTaskAddResult, ProjectTaskChange, ProjectTaskEdit,
    ProjectTaskOffer, ProjectTaskResult, ProjectTaskRevision, TASK_NOTES_LIMIT, TASK_TITLE_LIMIT,
};
pub use usage::{AgentUsage, ProfileUsage};
mod wheel;
pub use wheel::Wheel;
mod input;
pub mod shell;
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
    /// Someone has read which saved files were damaged.
    SeenDamage,
    DeviceSetup,
    /// Device setup while the local owner is choosing another installation.
    PairingDevices,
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
    /// Shows the terminal of the account agent of this check. It starts one
    /// when the account never had one. `again` starts a new conversation after
    /// the saved one was lost.
    OpenAccountAgent {
        job: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        again: bool,
    },
    /// The terminals of the account agents of this computer. The list of
    /// sessions leaves them out. Answers `Reply::AccountAgents`.
    AccountAgents,
    /// Says which linked account the check of this job reads, from a list that
    /// `ScheduledJobs::source_links` offered. `Reply::SourceLink` has the
    /// job's new state.
    ChooseSourceLink {
        job: u64,
        version: u64,
        offer: String,
        key: String,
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
    /// The plans of a paired computer. `DeviceRead` has the answer.
    StartPairedPlans {
        device: String,
        command: plans::Command,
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
        /// Initial desktop pane size so the PTY opens at the final grid with no flash.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<(u16, u16)>,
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
    /// Leaves the Togle account on this computer. Its group stays.
    SignOutDevices,
    /// The plan of the Togle account and its place on the waitlist.
    AccountPlan {
        request: account_plan::PlanRequest,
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
    /// Only the local computer may change which projects its peers can see.
    SetProjectSharing {
        sharing: ProjectSharing,
    },
    /// A local decision for one current member of the group.
    SetDeviceSharing {
        device: String,
        sharing: ProjectSharing,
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
    /// What changed in the tasks after this mark. A host says in its
    /// [`Reply::HostInfo`] that it knows this.
    TaskChanges {
        #[serde(default)]
        since: Option<TaskMark>,
    },
    /// Runs of a schedule before this one. Asked when the report counts some.
    EarlierRuns {
        job: u64,
        #[serde(default)]
        before: Option<u64>,
    },
    TaskSuggestions,
    ResolveTaskSuggestion {
        id: u64,
        add: bool,
    },
    /// The next steps in letters that can become a task.
    LetterSuggestions,
    ResolveLetterSuggestion {
        id: String,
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
    /// Goals that two agents work on here, one after the other.
    Plans {
        command: plans::Command,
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
        /// None keeps the account of the task. A new one then is for work.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<TaskAccount>,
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
        /// Omitted by older clients and for recordings that stay local.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        review: Option<geni_connections::CaptionReview>,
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
    /// A distinct action so an older host cannot interpret this as consent
    /// to upload the recording to a transcription provider.
    TranscribeMeetingClipLocally {
        id: u64,
        clip: u64,
    },
    /// The transcript of a whole meeting, written on this computer.
    MeetingTranscript {
        id: u64,
        command: transcripts::TranscriptCommand,
    },
    PlayMeetingClip {
        id: u64,
        clip: u64,
        /// The second to start with.
        #[serde(default)]
        from: u32,
    },
    /// A page of a long transcript, counted from 0.
    MeetingTranscriptPage {
        id: u64,
        clip: u64,
        page: u32,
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
        /// The text that someone reviewed for paired devices. Without it they get the start of the whole brief.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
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
        /// A coding session whose latest result goes along. The host looks again at whether this meeting may use it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<MeetingSourceId>,
        /// Leaves the earlier private questions out, for an answer that others will read.
        #[serde(default, skip_serializing_if = "is_false")]
        apart: bool,
        /// Takes along what was said in every recording after this one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        said_after: Option<u64>,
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
    /// Conversations about one letter or event.
    GeniThreads {
        context: String,
        command: geni_threads::Command,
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
    /// Agent sessions that lead others.
    GeniSessions {
        request: team::Request,
    },
    /// The shared timeline of a Geni session.
    GeniRoom {
        request: room::Request,
    },
    /// A tool of an agent session asks about the sessions it works with.
    SessionTool {
        ask: Box<collab::Keyed>,
    },
    /// Which sessions work together, and what they said.
    SessionPartners {
        request: collab::Request,
    },
    /// The same on a paired computer. `team::Request::Finish` has the answer.
    StartDeviceGeniSessions {
        device: String,
        request: team::Request,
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
    /// Ends the checks of a background agent. Its connection, last report and
    /// chat stay.
    EndChecks {
        id: u64,
        version: u64,
    },
    RunScheduledJob {
        id: u64,
        version: u64,
    },
    /// A task for the report of one run, the same one when it is asked again.
    AddRunTask {
        run: u64,
    },
    /// Drops the run history of a schedule that was removed.
    ForgetSchedule {
        id: u64,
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
    /// The last command of a shell and what it printed.
    ShellOutput {
        session: u64,
    },
    /// Whether the last command of a shell found its port taken.
    PortConflict {
        session: u64,
    },
    /// Types the command of that conflict with a free port, without Enter.
    TypeFreePort {
        session: u64,
        number: u64,
        port: u16,
    },
    InstallAgent {
        provider: Provider,
    },
    SaveProfile {
        provider: Provider,
        id: Option<String>,
        name: String,
    },
    /// Permanently forget a hidden profile on this computer. The name is
    /// included so that a stale review cannot delete a renamed profile.
    DeleteProfile {
        profile: AgentProfile,
    },
    /// Which profile new work starts with and which ones the launchers offer.
    /// Answers with the setup.
    ChooseProfile {
        provider: Provider,
        id: String,
        choice: launch::ProfileChoice,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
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
        /// `RequestDetails::mark` of the request that the person saw. The host
        /// refuses the decision when the number stands for something else.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mark: Option<String>,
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
        /// The waiting requests that the person saw. The host approves only
        /// these at once. Absent from an earlier window, where it approves
        /// everything that waits.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<Vec<SeenRequest>>,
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
        /// What the last picture said about the rows above it, for the ones
        /// further up. An earlier host does not know it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drawing: Option<u64>,
        /// The size that this window asked for. All windows share the
        /// connection that reads the screens.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grid: Option<(u16, u16)>,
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
        /// Explicit local click-to-fit overrides a paired desktop's grid preference.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
    ClearGrid {
        session: u64,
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

impl Action {
    /// A window repeats these to stay up to date, or sends them while someone
    /// types. They change nothing that a list shows.
    pub fn only_looks(&self) -> bool {
        match self {
            Self::Plans { command } => !command.writes(),
            Self::AccountPlan { request } => !request.changes(),
            Self::Calls { command } => {
                matches!(
                    command,
                    calls::CallCommand::List | calls::CallCommand::Open { .. }
                )
            }
            Self::Planner { command } => matches!(command, planner::PlannerCommand::Calendars),
            Self::GeniThreads { command, .. } => matches!(
                command,
                geni_threads::Command::List { .. }
                    | geni_threads::Command::Open { .. }
                    | geni_threads::Command::Earlier { .. }
                    | geni_threads::Command::Older { .. }
                    | geni_threads::Command::Find { .. }
            ),
            Self::SessionPartners { request } => !request.decides(),
            Self::GeniManage { command } => matches!(command, geni_manage::Command::Status),
            Self::GeniSessions { request } => {
                matches!(request, team::Request::List | team::Request::Open { .. })
            }
            Self::GeniRoom { request } => request.looks(),
            _ => matches!(
                self,
                Self::HostInfo
                    | Self::AccountAgents
                    | Self::DeviceSetup
                    | Self::StartDeviceRead { .. }
                    | Self::DeviceRead { .. }
                    | Self::PairedTerminal { .. }
                    | Self::Tasks
                    | Self::TaskChanges { .. }
                    | Self::EarlierRuns { .. }
                    | Self::TaskSuggestions
                    | Self::LetterSuggestions
                    | Self::TakeWindowRequest { .. }
                    | Self::ScheduledJobs
                    | Self::ServiceReports { .. }
                    | Self::InboxUnread
                    | Self::Meetings
                    | Self::Meeting { .. }
                    | Self::MeetingAudio { .. }
                    | Self::MeetingTranscriptPage { .. }
                    | Self::Attention
                    | Self::GeniConnection
                    | Self::AgentGroups { .. }
                    | Self::AgentUsage
                    | Self::LocalSetup
                    | Self::AgentDirectory
                    | Self::CodexChat { .. }
                    | Self::EarlierChat { .. }
                    | Self::ChatPicture { .. }
                    | Self::List
                    | Self::Read { .. }
                    | Self::Screen { .. }
                    | Self::ShellOutput { .. }
                    | Self::PortConflict { .. }
                    | Self::Input { .. }
                    | Self::Resize { .. }
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateTerminal {
    pub session: u64,
    pub pid: u32,
}

/// A saved file that a host could not read when it started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DamagedFile {
    /// What was in it, such as "Session".
    pub what: String,
    /// Where it is now.
    pub kept: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateBlocker {
    pub title: String,
    pub folder: Option<PathBuf>,
    pub terminal: Option<UpdateTerminal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The terminal of an account agent. `background_job` names its check, so
    /// no list of sessions takes it for an agent of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub account_agent: bool,
    /// Requires explicit Continue for queued starts and verified task recovery.
    /// Local list hint only. No permission to deliver messages.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queued_start: bool,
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

    /// Only the root of an interactive agent session belongs in Sessions.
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
        self.cli.is_some() && !self.ended && !self.scheduled_run() || !self.has_chat()
    }

    /// A run of a schedule. It is a batch job with no interactive terminal.
    pub fn scheduled_run(&self) -> bool {
        self.background_job.is_some() && !self.account_agent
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
    Grok,
    #[serde(rename = "agy", alias = "antigravity")]
    Antigravity,
}

impl Provider {
    pub const ALL: [Self; 5] = [
        Self::Codex,
        Self::Claude,
        Self::Hermes,
        Self::Grok,
        Self::Antigravity,
    ];

    /// Agents with a separate non-interactive worker and `home_variable` for
    /// unattended tasks and service checks.
    pub const WORKERS: [Self; 4] = [Self::Codex, Self::Claude, Self::Hermes, Self::Grok];

    pub fn supports_scheduled_tasks(self) -> bool {
        true
    }

    pub fn supports_service_checks(self) -> bool {
        crate::reading::hold(self) != crate::reading::Hold::Unavailable
    }

    pub fn interactive_only(self) -> bool {
        matches!(self, Self::Grok | Self::Antigravity)
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Hermes => "hermes",
            Self::Grok => "grok",
            Self::Antigravity => "agy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Hermes => "Hermes",
            Self::Grok => "Grok",
            Self::Antigravity => "Antigravity CLI",
        }
    }

    pub fn home_variable(self) -> Option<&'static str> {
        match self {
            Self::Codex => Some("CODEX_HOME"),
            Self::Claude => Some("CLAUDE_CONFIG_DIR"),
            Self::Hermes => Some("HERMES_HOME"),
            Self::Grok => Some("GROK_HOME"),
            Self::Antigravity => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

    /// The CLI of the profile that a schedule names.
    pub fn scheduled_provider(schedule_key: &str) -> Provider {
        let named = schedule_key.split_once(':').map(|(name, _)| name);
        let known = |provider: &Provider| named == Some(provider.key());
        Provider::ALL
            .into_iter()
            .find(known)
            .unwrap_or(Provider::Codex)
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
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_delete_profiles: bool,
    /// What the launchers offer. The first one of an agent is its default.
    pub profiles: Vec<AgentProfile>,
    /// The ones that someone took off the launchers. Their sign-ins, sessions
    /// and checks go on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<AgentProfile>,
    /// What someone chose for new work of an account, at most one for each,
    /// by the names that jobs know profiles by. None from a host that keeps
    /// a default only for each agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults: Option<Vec<String>>,
}

impl LocalSetup {
    /// What new work starts with.
    pub fn defaults(&self) -> launch::Defaults<'_> {
        launch::Defaults {
            offered: self.interactive_profiles(),
            chosen: self.defaults.as_deref().unwrap_or_default(),
        }
    }

    /// The installed profiles available in New session and quick tasks.
    pub fn interactive_profiles(&self) -> Vec<&AgentProfile> {
        self.profiles
            .iter()
            .filter(|profile| self.runs(profile))
            .collect()
    }

    /// Profiles with an unattended worker for scheduled tasks.
    pub fn background_profiles(&self) -> Vec<&AgentProfile> {
        self.profiles
            .iter()
            .filter(|p| p.provider.supports_scheduled_tasks() && self.runs(p))
            .collect()
    }

    /// The same with the hidden ones at the end, for work that has a profile
    /// already.
    pub fn known_profiles(&self) -> Vec<&AgentProfile> {
        let all = self.profiles.iter().chain(&self.hidden);
        all.filter(|p| p.provider.supports_scheduled_tasks() && self.runs(p))
            .collect()
    }

    /// Profiles that can be held to reading for Inbox and Calendar checks.
    pub fn service_profiles(&self) -> Vec<&AgentProfile> {
        self.profiles
            .iter()
            .filter(|p| p.provider.supports_service_checks() && self.runs(p))
            .collect()
    }

    /// The same with the hidden ones at the end, for checks that have a profile
    /// already.
    pub fn known_service_profiles(&self) -> Vec<&AgentProfile> {
        let all = self.profiles.iter().chain(&self.hidden);
        all.filter(|p| p.provider.supports_service_checks() && self.runs(p))
            .collect()
    }

    fn runs(&self, profile: &AgentProfile) -> bool {
        let mut agents = self.agents.iter();
        agents.any(|agent| agent.provider == profile.provider && agent.executable.is_some())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Only for a host that says so in its setup.
    RenameProfile {
        provider: Provider,
        id: String,
        name: String,
    },
    /// Only for a host that says so in its setup.
    ChooseProfile {
        provider: Provider,
        id: String,
        choice: launch::ProfileChoice,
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
        /// Names the session. Only for a host that says `terminals`.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        title: String,
    },
    /// A plain shell in a folder like that of `Start`. Only for a device that
    /// may use terminals there, and a host that says so in its setup.
    StartShell {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        folder: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        title: String,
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
    /// This device may start and change plans there.
    #[serde(default, skip_serializing_if = "is_false")]
    pub plans: bool,
    pub folder: String,
    pub agents: Vec<DeviceAgent>,
    /// The first one of an agent is its default.
    pub profiles: Vec<AgentProfile>,
    /// The ones that its launchers leave out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<AgentProfile>,
    /// It renames profiles, keeps a default one and hides others.
    #[serde(default, skip_serializing_if = "is_false")]
    pub profile_choices: bool,
    /// `LocalSetup::defaults` of that computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults: Option<Vec<String>>,
    /// Whether this device may use terminals there. A host that says it also
    /// opens plain shells and takes a title for a new session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminals: Option<bool>,
}

impl DeviceAgentSetup {
    /// The profiles whose agents are installed there.
    pub fn installed(&self) -> Vec<&AgentProfile> {
        let installed = |profile: &&AgentProfile| {
            let mut agents = self.agents.iter();
            agents.any(|agent| agent.provider == profile.provider && agent.installed)
        };
        self.profiles.iter().filter(installed).collect()
    }

    /// What new work starts with there.
    pub fn defaults(&self) -> launch::Defaults<'_> {
        launch::Defaults {
            offered: self.installed(),
            chosen: self.defaults.as_deref().unwrap_or_default(),
        }
    }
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "TaskAccount::is_work")]
    pub account: TaskAccount,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    Once,
    Daily,
    Weekdays,
    /// On the weekday of the first day.
    Weekly,
    Every30Minutes,
}

/// How a saved schedule writes how often it runs. A weekly one says "once" and
/// marks it, so an older version runs it at most one more time and can still
/// read the rest.
pub mod cadence {
    use super::Repeat;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Wire {
        repeat: Repeat,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        weekly: bool,
    }

    pub fn serialize<S: Serializer>(repeat: &Repeat, serializer: S) -> Result<S::Ok, S::Error> {
        let weekly = *repeat == Repeat::Weekly;
        let repeat = if weekly { Repeat::Once } else { *repeat };
        Wire { repeat, weekly }.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Repeat, D::Error> {
        let wire = Wire::deserialize(deserializer)?;
        Ok(if wire.weekly && wire.repeat == Repeat::Once {
            Repeat::Weekly
        } else {
            wire.repeat
        })
    }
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
    #[serde(flatten, with = "cadence")]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InboxItem {
    pub title: String,
    pub sender: Option<String>,
    pub due: Option<String>,
    pub urgent: bool,
    pub next: String,
    pub draft: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// The channel or the number of the ticket, such as "#launch".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// When its last message came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received: Option<i64>,
    /// Where the original opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub handled: bool,
    /// Someone opened it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub seen: bool,
    /// It stays out of the way until this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed: Option<i64>,
    /// Goes up when someone marks or snoozes it.
    #[serde(default)]
    pub state_version: u64,
    /// The reply that someone wrote and nobody sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// The task that someone made of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
    /// The meeting that the message asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<planner::MeetingRequest>,
}

impl InboxItem {
    /// Whether it waits for a later time.
    pub fn sleeps(&self, now: i64) -> bool {
        self.snoozed.is_some_and(|until| until > now)
    }

    /// Whether it still needs someone.
    pub fn is_open(&self, now: i64) -> bool {
        !self.handled && !self.sleeps(now)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MeetingAudio {
    pub available: bool,
    /// None on older hosts. A current host reports whether it has local speech.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_transcription: Option<bool>,
    /// How far this computer is with the transcripts of this meeting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<transcripts::LocalTranscripts>,
    pub capturing: bool,
    pub paused: bool,
    pub can_control: bool,
    pub clips: Vec<MeetingClip>,
    pub notice: Option<String>,
    #[serde(default)]
    pub live_transcript: Option<String>,
    #[serde(default)]
    pub playing: Option<u64>,
    /// The second that plays now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing_at: Option<u32>,
    #[serde(default)]
    pub can_stop_playback: bool,
    /// Only while a recording runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<transcripts::RecordingRoom>,
}

impl MeetingAudio {
    pub fn can_review_recap(&self) -> bool {
        self.available && !self.capturing && self.clips.iter().any(|clip| clip.seconds > 0)
    }
}

#[test]
fn local_transcription_is_a_distinct_action_and_older_hosts_do_not_advertise_it() {
    let audio: MeetingAudio = serde_json::from_value(serde_json::json!({
        "available":true, "capturing":false, "paused":false,
        "can_control":false, "clips":[]
    }))
    .unwrap();
    assert_eq!(audio.local_transcription, None);
    let local = Action::TranscribeMeetingClipLocally { id: 7, clip: 1 };
    let wire = serde_json::to_value(local).unwrap();
    assert_eq!(wire["action"], "transcribe_meeting_clip_locally");
    let cloud = Action::TranscribeMeetingClip { id: 7, clip: 1 };
    assert_eq!(
        serde_json::to_value(cloud).unwrap()["action"],
        "transcribe_meeting_clip"
    );
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MeetingClip {
    pub id: u64,
    pub seconds: u32,
    pub transcribing: bool,
    /// What was said, when all of it is written down. Of a long one, the
    /// first page.
    pub transcript: Option<String>,
    /// The same while the rest has no words yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub so_far: Option<String>,
    /// How many pages the words above have. The others come with
    /// `MeetingTranscriptPage`.
    #[serde(default)]
    pub pages: u32,
    #[serde(default)]
    pub live_caption: bool,
    /// How far an account is with it, of a hundred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<u8>,
    /// What the recording takes on the disk, in bytes.
    #[serde(default)]
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum MeetingSourceId {
    Agent(u64),
    Inbox(u64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeetingSource {
    pub id: MeetingSourceId,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// What paired devices read of the brief while it is shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_text: Option<String>,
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
    /// The agenda that Togle wrote on the event.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agenda: String,
    /// The message's request that this meeting answers. It gets no second
    /// invitation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingRecap {
    pub text: String,
    pub at: i64,
    /// What nobody has decided about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub follow_ups: Vec<String>,
    /// What went to a task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<AddedFollowUp>,
}

/// A follow-up with its task, which can be gone by now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedFollowUp {
    pub text: String,
    pub task: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskSuggestion {
    pub id: u64,
    pub meeting: u64,
    pub meeting_title: String,
    pub text: String,
    /// Whose calendar the meeting is in. An older host does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<TaskAccount>,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

fn is_zero(value: &u64) -> bool {
    *value == 0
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// Background agents without a schedule. Someone ended their checks, or
    /// asked for a single one. None on a host that can't end checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Vec<u64>>,
    /// Titles only. Old runs stay available when the job has been removed.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub past_jobs: std::collections::BTreeMap<u64, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phone_jobs: Vec<u64>,
    pub today: String,
    pub timezone: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub history: std::collections::BTreeMap<u64, Vec<JobRun>>,
    /// Runs that someone started by hand. The others started by their time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manual_runs: Vec<u64>,
    /// The task that someone made of the report of a run.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub run_tasks: std::collections::BTreeMap<u64, u64>,
    /// This host records [`manual_runs`](Self::manual_runs) and can make a
    /// task of a report. Older hosts can't.
    #[serde(default, skip_serializing_if = "is_false")]
    pub follow_ups: bool,
    /// How many runs each schedule had before the ones in `history`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub earlier: std::collections::BTreeMap<u64, u64>,
    /// The checks that read through the GitHub CLI of this computer.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub github: std::collections::BTreeMap<u64, github::GithubSource>,
    /// This host keeps the agents of its checks to the tools that read. An
    /// older one does not say it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limits: bool,
    /// Which linked account each check reads, or has to be told. Only for the
    /// window on this computer.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub source_links: std::collections::BTreeMap<u64, source_links::SourceLink>,
    /// The checks whose account agent has a conversation to open. Only for the
    /// window on this computer.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub account_terminals: std::collections::BTreeSet<u64>,
}

impl ScheduledJobs {
    /// Whether the agent of this check can only read.
    pub fn holds(&self, job: &ScheduledJob) -> bool {
        let provider = AgentProfile::scheduled_provider(&job.schedule.profile);
        let held = reading::hold(provider) == reading::Hold::Tools;
        self.limits && (held || self.github.contains_key(&job.id))
    }

    /// Whether this background agent has no schedule.
    pub fn has_ended(&self, id: u64) -> bool {
        self.ended.as_ref().is_some_and(|ended| ended.contains(&id))
    }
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
    /// Someone took the profile off the launchers, or it is gone. Its history
    /// stays with it, and no question goes out until someone brings the
    /// profile back or chooses another one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unavailable: bool,
}

impl GeniConnection {
    pub fn connected(&self) -> bool {
        self.model.is_some() || self.profile.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// Geni sessions of this computer, as far as this phone may see them.
    Team {
        scope: DeviceGeniScope,
        request: team::Request,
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
    Team {
        data: Box<team::Response>,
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
        /// This host has Geni sessions.
        #[serde(default)]
        team: bool,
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

pub const CODEX_REVIEW: &str = "Togle could not verify the original Codex thread. Check the original profile, project and thread ID. Restore missing history from a backup before trying again.";
pub const CODEX_VERIFIED: &str = "Togle verified the original Codex thread. Read shows the saved requests. Continue opens the full conversation without resending them.";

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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    /// The session that wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<Box<collab::Party>>,
    /// The paired devices that asked for it. Each of them has to have its
    /// right until the agent gets it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<FromDevice>,
    /// One of these devices lost its access while this waited. It never goes
    /// out by itself, also when the device gets its access back.
    #[serde(default, skip_serializing_if = "is_false")]
    pub withheld: bool,
    /// One of these devices is in the group of another Togle service, which
    /// this computer keeps. This waits for that group, and nothing behind it
    /// waits with it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub apart: bool,
}

/// A paired device as it was when it asked. Pairing it again makes it another
/// one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FromDevice {
    pub device: String,
    pub membership: u64,
}

impl QueuedMessage {
    /// It goes to the agent by itself once the agent can take it.
    pub fn waits(&self) -> bool {
        self.state == Delivery::Queued && !self.kept_back()
    }

    /// It stays here, and the agent has nothing to do with it now.
    pub fn kept_back(&self) -> bool {
        self.withheld || self.apart
    }

    /// The paired devices that need their right for it.
    pub fn asked_by(&self) -> impl Iterator<Item = (&str, u64)> {
        let inside = [collab::SENDER, team::SENDER];
        let origin = self.paired_reply.iter();
        let origin = origin.filter(move |origin| !inside.contains(&origin.device.as_str()));
        let origin = origin.map(|origin| (origin.device.as_str(), origin.membership));
        let devices = self.devices.iter();
        origin.chain(devices.map(|row| (row.device.as_str(), row.membership)))
    }

    /// Another agent session wrote it, so it never mixes with the words of the
    /// person.
    pub fn by_session(&self) -> bool {
        let origin = self.paired_reply.as_ref();
        origin.is_some_and(|origin| origin.device == collab::SENDER)
    }

    /// Match the agent origin as well as the text. A person can send the
    /// same words without changing their meaning.
    pub fn agent_reminder(&self) -> bool {
        self.by_session() && self.text == collab::LEGACY_REMINDER
    }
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
    /// Another session wrote it. Absent for the words of a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<Box<collab::Party>>,
}

impl ChatMessage {
    /// Whether a person wrote it, as far as its computer knows.
    pub fn by_person(&self) -> bool {
        let writer = collab::Writer::of(self.sender.as_deref(), &self.text).0;
        self.user && writer == collab::Writer::Person
    }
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
// A session waits with a few of them at most.
#[allow(clippy::large_enum_variant)]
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

impl Question {
    /// The two answers that a plan has as buttons.
    pub const APPROVE: &'static str = "Approve the plan";
    pub const REVISE: &'static str = "Keep planning";

    /// Whether this answer lets the agent start with its plan. Nobody should
    /// give it before they read the plan. A paired computer doesn't say that a
    /// question is a plan.
    pub fn approves(plan: bool, answer: &str) -> bool {
        answer == Self::APPROVE || plan && answer != Self::REVISE
    }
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
    ShellOutput(shell::Output),
    PortConflict(Option<shell::Conflict>),
    PairedAgentUsage {
        device: String,
        report: Option<AgentUsage>,
    },
    PairedTaskCreated {
        id: u64,
        scope: String,
    },
    ServiceAgent(service_agents::Response),
    SourceLink(Option<source_links::SourceLink>),
    AccountAgent(account_agents::Opened),
    AccountAgents(Vec<account_agents::Row>),
    PairedService {
        device: String,
        scope: String,
        response: group_reports::Response,
    },
    PairedProjectTasks {
        device: String,
        scope: String,
        tasks: Option<Vec<PairedProjectTask>>,
        /// Absent from a computer that can't keep plans.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plans: Option<plans::Plans>,
    },
    PairedPlans(plans::Answer),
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
        /// Its agent sessions can lead others, and this device may ask.
        #[serde(default, skip_serializing_if = "is_false")]
        geni_sessions: bool,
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
        /// The copy of the data from before this version, if it made one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        earlier_data: Option<PathBuf>,
        /// The saved files that it started without, until someone has read
        /// about them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        damaged: Vec<DamagedFile>,
        staged: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        update_review: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        task_removal: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        inbox_handling: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        inbox_discussion: bool,
        /// Keeps a reply, a later time and what someone saw with a letter.
        #[serde(default, skip_serializing_if = "is_false")]
        inbox_notes: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        meeting_followups: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        letter_suggestions: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        paired_project_tasks: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        paired_services: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        paired_schedules: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        service_agents: bool,
        /// A check can read one linked account of a connected app, and the
        /// person picks which one.
        #[serde(default, skip_serializing_if = "is_false")]
        source_links: bool,
        /// Each account has one agent for its mail or calendar, with a
        /// terminal that can be opened.
        #[serde(default, skip_serializing_if = "is_false")]
        account_agents: bool,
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
        /// Geni works through the to-dos here, one task after each reply.
        #[serde(default, skip_serializing_if = "is_false")]
        automatic_tasks: bool,
        /// Tasks here are for work or private.
        #[serde(default, skip_serializing_if = "is_false")]
        task_accounts: bool,
        /// Tasks come as changes since the last look.
        #[serde(default, skip_serializing_if = "is_false")]
        task_changes: bool,
        /// Schedules here can repeat on one day of each week.
        #[serde(default, skip_serializing_if = "is_false")]
        weekly_schedules: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        geni_workspace: bool,
        /// How much of Geni's setup this host knows: 1 has several AI connections, 2 also named workspaces, pausing
        /// and a reserve of one's own.
        #[serde(default)]
        geni_setup: u8,
        #[serde(default, skip_serializing_if = "is_false")]
        geni_work: bool,
        /// An agent session can lead others.
        #[serde(default, skip_serializing_if = "is_false")]
        geni_sessions: bool,
        /// A Geni session can have a room.
        #[serde(default, skip_serializing_if = "is_false")]
        geni_rooms: bool,
        /// Agent sessions work together through tools of this host.
        #[serde(default, skip_serializing_if = "is_false")]
        session_tools: bool,
        /// An agent opened the program that asks, so it cannot change anything.
        #[serde(default, skip_serializing_if = "is_false")]
        looks_only: bool,
        /// Letters and events have conversations of their own.
        #[serde(default, skip_serializing_if = "is_false")]
        geni_threads: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        chat_quotes: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        agent_directory: bool,
        /// The host reads the last output of a shell and knows taken ports.
        #[serde(default, skip_serializing_if = "is_false")]
        shell_output: bool,
        /// The host can edit a CLI command without terminating its live
        /// sessions and checks for pending input before offering to close.
        #[serde(default, skip_serializing_if = "is_false")]
        session_safe_updates: bool,
        /// The host follows individual asynchronous Codex questions itself.
        #[serde(default, skip_serializing_if = "is_false")]
        codex_async_questions: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        agent_start: bool,
        /// Two agents can work on a goal here, one after the other.
        #[serde(default, skip_serializing_if = "is_false")]
        plans: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        saved_calls: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        meeting_planner: bool,
        /// Paired devices get the reviewed text of a brief, not its start, and a follow-up can go to a task that is
        /// there already.
        #[serde(default, skip_serializing_if = "is_false")]
        meeting_reviews: bool,
        /// The inbox check finds meeting requests, and a meeting has an
        /// agenda.
        #[serde(default, skip_serializing_if = "is_false")]
        meeting_requests: bool,
        /// A question about a meeting can take the latest result of a coding session along.
        #[serde(default, skip_serializing_if = "is_false")]
        meeting_results: bool,
        /// The host hears speech: it was built with audio support.
        #[serde(default, skip_serializing_if = "is_false")]
        voice: bool,
        /// Moves a conversation here from a terminal.
        #[serde(default, skip_serializing_if = "is_false")]
        take_over: bool,
        /// Keeps a default profile for each agent and hides others.
        #[serde(default, skip_serializing_if = "is_false")]
        profile_choices: bool,
        /// `GeniManage` turns Geni off and on and keeps the reserve. It has
        /// no named workspaces.
        #[serde(default, skip_serializing_if = "is_false")]
        geni_control: bool,
        /// Leaves the Togle account and keeps the device group.
        #[serde(default, skip_serializing_if = "is_false")]
        sign_out: bool,
        /// `ManageDevices::Rename` gives devices other names.
        #[serde(default, skip_serializing_if = "is_false")]
        device_names: bool,
        /// `Action::AccountPlan` says what the Togle account has.
        #[serde(default, skip_serializing_if = "is_false")]
        account_plan: bool,
    },
    HostUpdateReview {
        host: [u8; 16],
        blockers: Vec<UpdateBlocker>,
    },
    MeetingAudio(MeetingAudio),
    MeetingTranscriptPage(transcripts::TranscriptPage),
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
    TaskChanges(TaskChanges),
    EarlierRuns(EarlierRuns),
    TaskSuggestions(Vec<TaskSuggestion>),
    LetterSuggestions(Vec<LetterSuggestion>),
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
    AccountPlan(account_plan::PlanState),
    GeniConnection(GeniConnection),
    GeniConnections(geni_connections::View),
    GeniManage(Box<geni_manage::View>),
    GeniSkills(SkillResult),
    GeniGoal(GoalResult),
    Plans(plans::Plans),
    GeniChecks(checks::CheckView),
    GeniWorkspace(geni_workspace::Answer),
    GeniWork(geni_work::Response),
    GeniSessions(team::Response),
    GeniRoom(room::Response),
    SessionTool(collab::Answer),
    SessionPartners(collab::Response),
    GeniHistory(geni_history::View),
    PreviousGeniHistory(geni_history::PreviousResult),
    GeniThreads(geni_threads::Answer),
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

/// A computer may show every project, but still needs a starting folder
/// for new sessions. No folder means sharing is off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSharing {
    pub folder: Option<PathBuf>,
    pub all_projects: bool,
}

/// A name suggested by another signed-in installation. This is never a
/// membership, a presence signal or an authorization to read a session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountDevice {
    pub name: String,
    pub phone: bool,
}

/// An older host has no directory. A missing service still allows invitations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceDirectory {
    #[default]
    Loading,
    Ready,
    Unavailable,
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
    /// Absent on servers and on hosts without editable project sharing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_sharing: Option<ProjectSharing>,
    /// Effective choices for the local computer's peers. Absent on older hosts.
    /// Only the local device settings receive these private paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_sharing: Option<std::collections::BTreeMap<String, ProjectSharing>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub account_devices: Vec<AccountDevice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_directory: Option<DeviceDirectory>,
    /// Paired devices see every project here, not only the shared folder.
    #[serde(default, skip_serializing_if = "is_false")]
    pub all_projects: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager: Option<DeviceManager>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub server_recipients: Vec<server_setup::sharing::Recipient>,
    /// What this computer keeps of another Togle service, while it is in no
    /// group of this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<Elsewhere>,
}

/// What a device has from another Togle service. It stays as it is while the
/// device uses this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Elsewhere {
    Pairing,
    SignIn,
}

impl Elsewhere {
    /// What a person reads about it. `device` is the kind of this device.
    pub fn words(self, device: &str) -> String {
        match self {
            Self::Pairing => {
                // Only the managing computer renews the passes, and only in
                // their last day. A computer can be that one itself.
                let who = if device == "phone" {
                    "this phone"
                } else {
                    "devices of that group"
                };
                format!(
                    "This {device} is paired through another Togle service. That pairing is kept. After more than a day without it, {who} may have to pair again."
                )
            }
            Self::SignIn => format!(
                "This {device} is signed in to another Togle service. That sign-in is kept."
            ),
        }
    }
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
    Approve {
        device: String,
    },
    Cancel,
    Remove {
        device: String,
    },
    /// Gives a device another name. Without a device it is this computer,
    /// also while it is in no group.
    Rename {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        name: String,
    },
}

/// The longest name a person can give a device.
pub const DEVICE_NAME: usize = 36;

/// Why a name can't be the name of a device. `others` are the names of the
/// other devices.
pub fn device_name_problem<'a>(
    name: &str,
    others: impl IntoIterator<Item = &'a str>,
) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > DEVICE_NAME || name.chars().any(char::is_control) {
        return Some("Enter a device name up to 36 characters.");
    }
    let name = name.to_lowercase();
    others
        .into_iter()
        .any(|other| other.trim().to_lowercase() == name)
        .then_some("Choose a different name so you can tell these devices apart.")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PairedPhone {
    pub device: String,
    pub name: String,
    /// Whether it is connected now. Nobody knows it without a connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<bool>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_requests: Option<bool>,
    #[serde(default)]
    pub agent_usage: Option<bool>,
    #[serde(default)]
    pub calendar: bool,
    /// Whether it may see connected calendars and send reviewed invitations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_changes: Option<bool>,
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
    /// Ask for a new brief of a shared meeting.
    BriefRequests,
    /// Connected calendars and reviewed invitations on a phone.
    CalendarChanges,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Someone archived it on that device.
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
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
        /// Only when the person types. Older local hosts ignore the
        /// preference, keeping the original program's geometry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<(u16, u16)>,
    },
    History {
        rows: u32,
        /// How many lines the program had printed when `rows` was counted.
        /// The other device adds the ones that came since then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        printed: Option<u64>,
        /// What the last picture said about the rows above it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drawing: Option<u64>,
    },
    ChangePane {
        token: String,
        close: Option<String>,
    },
    /// Copies files to the other device. The answer has their paths there.
    Files {
        paths: Vec<PathBuf>,
    },
    /// Asks about the shell in this terminal, see `shell_help` of the view.
    Shell {
        ask: shell::Help,
    },
    /// Fits the shared PTY to a paired computer's viewport when idle.
    Fit {
        size: (u16, u16),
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
    /// Token, context and account limit figures when shared by the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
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
    /// The other device accepts click-to-fit resize requests from a computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_fit: bool,
    /// This terminal is a shell, and the other device answers questions about
    /// its output and its port.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shell_help: bool,
    /// The other device sends each new screen by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
    /// Latest input receipt. A later one can overtake this view's screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<u64>,
    /// The program had these bytes for a while, and the screen from before is
    /// still its newest one. Only a view without a screen says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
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
    /// Where the rows above come from, see `ScreenView`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<u64>,
    /// The program takes clicks, although the wheel stays with whoever looks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clicks: Option<Wheel>,
    /// The program fills the screen, see `ScreenView`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fills: bool,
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
    /// Ends the turn that the person saw.
    Stop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<String>,
    },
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
    /// Names the turn that Stop ends. An earlier version names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// Someone stopped the turn, and it has not ended yet.
    #[serde(default)]
    pub stopping: bool,
    /// Only the agent's own screen can answer what it asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<TerminalNeed>,
    /// `asks` is about a command that this computer can refuse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<whole::Refusal>,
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
    /// Another session wrote it. Absent for the words of a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<Box<collab::Party>>,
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
        /// `RequestDetails::note`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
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
    // Like read_exact below, keep the stream through an interrupted syscall.
    // No byte has been consumed and no request needs to be sent again.
    loop {
        match reader.read(&mut size[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    reader.read_exact(&mut size[1..])?;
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

#[test]
fn interrupted_header_reads_keep_the_same_stream() {
    struct Interrupted<'a>(&'a [u8], bool);
    impl Read for Interrupted<'_> {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            if std::mem::take(&mut self.1) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.0.read(bytes)
        }
    }
    let mut bytes = Vec::new();
    write_frame(&mut bytes, &17_u64).unwrap();
    write_frame(&mut bytes, &23_u64).unwrap();
    let mut stream = Interrupted(&bytes, true);
    assert_eq!(read_frame::<u64>(&mut stream).unwrap(), Some(17));
    assert_eq!(read_frame::<u64>(&mut stream).unwrap(), Some(23));
    assert_eq!(read_frame::<u64>(&mut stream).unwrap(), None);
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

#[cfg(test)]
mod device_name_tests {
    use super::*;

    #[test]
    fn a_device_name_is_short_and_no_other_device_has_it() {
        let others = ["Laptop", "Build server"];
        assert!(device_name_problem("  ", others).is_some());
        assert!(device_name_problem(&"a".repeat(DEVICE_NAME + 1), others).is_some());
        assert!(device_name_problem("Two\nlines", others).is_some());
        assert!(device_name_problem("build SERVER", others).is_some());
        assert!(device_name_problem(" laptop ", others).is_some());
        assert!(device_name_problem(" CI machine ", others).is_none());
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_queue_of_an_older_togle_stays_as_it_is() -> serde_json::Result<()> {
        let saved = json!({"id": 1, "text": "Run the tests", "state": "queued", "images": [],
            "paired_reply": {"device": "phone", "membership": 4, "request": "a"}});
        let mut row: QueuedMessage = serde_json::from_value(saved.clone())?;
        assert!(row.waits());
        assert_eq!(row.asked_by().collect::<Vec<_>>(), [("phone", 4)]);
        assert_eq!(serde_json::to_value(&row)?, saved);
        // Senders inside this computer are no paired devices.
        for sender in [collab::SENDER, team::SENDER] {
            row.paired_reply.as_mut().unwrap().device = sender.into();
            assert_eq!(row.asked_by().count(), 0);
        }
        row.devices.push(FromDevice {
            device: "laptop".into(),
            membership: 2,
        });
        assert_eq!(row.asked_by().collect::<Vec<_>>(), [("laptop", 2)]);
        row.withheld = true;
        assert!(!row.waits());
        Ok(())
    }
}

#[cfg(test)]
mod scheduled_jobs_tests {
    use super::*;
    use serde_json::json;

    /// "Checks only read" needs a host that limits its agents, and either a
    /// CLI that can be held to single tools or GitHub CLI without any tool.
    #[test]
    fn a_check_only_reads_when_its_host_and_its_cli_hold_it() {
        let check = |id: u64, profile: &str| {
            json!({
                "id": id, "version": 1, "enabled": true, "enable_on_success": false,
                "next_at": null, "latest": null,
                "schedule": {
                    "title": "GitHub", "instructions": "", "profile": profile,
                    "folder": "storefront", "first_day": "2026-12-21", "time": "09:00",
                    "timezone": "UTC", "repeat": "weekdays", "service": "github",
                    "meeting": null,
                },
            })
        };
        let checks = [
            check(1, "work"),
            check(2, "claude:work"),
            check(3, "hermes:work"),
            check(4, "hermes:work"),
        ];
        let mut jobs: ScheduledJobs = serde_json::from_value(json!({
            "jobs": checks, "today": "2026-12-21", "timezone": "UTC", "limits": true,
            "github": {"4": {"repository": "acme/app"}},
        }))
        .unwrap();
        let held = |jobs: &ScheduledJobs| {
            let all = jobs.jobs.iter().map(|job| jobs.holds(job));
            all.collect::<Vec<_>>()
        };
        assert_eq!(held(&jobs), [true, true, false, true]);
        // An older host does not say that it limits them.
        jobs.limits = false;
        assert_eq!(held(&jobs), [false; 4]);
    }
}
