use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use std::path::PathBuf;

pub const VERSION: u16 = 1;
pub const UPDATE_REQUIRED: &str = "Update required";
pub const OUTPUT_BYTES: usize = 128 * 1024;
pub const INPUT_BYTES: usize = 4 * 1024;
const MAX_FRAME_BYTES: usize = 1024 * 1024;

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
    SetDeviceProjectTasks {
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
    StartPairedProjectTasks {
        device: String,
    },
    StartDeviceChatAction {
        device: String,
        task: String,
        request: PairedChatAction,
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
    UseGeniProfile {
        profile: String,
    },
    SaveGeniConnection {
        model: String,
        key: SecretText,
    },
    AskGeni {
        messages: Vec<GeniChatMessage>,
        #[serde(default)]
        context: Option<String>,
    },
    GeniAnswer {
        ticket: u64,
    },
    ConnectService {
        service: Service,
        profile: String,
        folder: PathBuf,
        recurring: bool,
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
    RunScheduledJob {
        id: u64,
        version: u64,
    },
    LocalSetup,
    InstallAgent {
        provider: Provider,
    },
    SaveProfile {
        provider: Provider,
        id: Option<String>,
        name: String,
    },
    LaunchProfile {
        provider: Provider,
        id: String,
        folder: PathBuf,
    },
    LaunchProfileChat {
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
    StartAcp {
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
    },
    StopAcp {
        session: u64,
    },
    ResumeAcp {
        session: u64,
    },
    ResumeCodex {
        session: u64,
    },
    CodexChat {
        session: u64,
    },
    EarlierChat {
        session: u64,
        before: String,
    },
    CodexSend {
        session: u64,
        text: String,
        #[serde(default)]
        draft_version: Option<u64>,
    },
    CodexDraft {
        session: u64,
        text: String,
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
    },
    CodexInterrupt {
        session: u64,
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
    },
    Acquire {
        session: u64,
    },
    Release {
        session: u64,
    },
    Input {
        session: u64,
        sequence: u64,
        bytes: Vec<u8>,
    },
    Resize {
        session: u64,
        cols: u16,
        rows: u16,
    },
    Stop {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub sign_in: bool,
    #[serde(default)]
    pub waiting: u16,
    #[serde(default)]
    pub working: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_job: Option<u64>,
    #[serde(default)]
    pub can_resume: bool,
    #[serde(default)]
    pub acp: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportedConversation>,
}

impl Session {
    pub fn has_chat(&self) -> bool {
        self.codex_profile.is_some() || self.acp || self.imported.is_some()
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
    pub fn label(&self) -> String {
        format!("{} · {}", self.name, self.provider.label())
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
                self.agents.iter().any(|agent| {
                    agent.provider == profile.provider
                        && match agent.provider {
                            Provider::Codex => agent.executable.is_some(),
                            _ => agent.profile_chat,
                        }
                })
            })
            .collect()
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InstalledAgent {
    pub provider: Provider,
    pub executable: Option<PathBuf>,
    #[serde(default)]
    pub can_install: bool,
    #[serde(default)]
    pub installing: bool,
    #[serde(default)]
    pub install_error: Option<String>,
    #[serde(default)]
    pub profile_chat: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "operation")]
pub enum DeviceAgentRequest {
    Inventory,
    Install { provider: Provider },
    AddProfile { provider: Provider, name: String },
    Start { provider: Provider, profile: String },
    StartChat { provider: Provider, profile: String },
    SignIn { profile: String },
    SignInStatus { profile: String },
    CancelSignIn { profile: String },
}

impl DeviceAgentRequest {
    pub fn mutates(&self) -> bool {
        !matches!(self, Self::Inventory | Self::SignInStatus { .. })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceAgentSetup {
    pub folder: String,
    pub agents: Vec<DeviceAgent>,
    pub profiles: Vec<AgentProfile>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceAgent {
    pub provider: Provider,
    pub installed: bool,
    pub can_install: bool,
    pub installing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_error: Option<String>,
    #[serde(default)]
    pub profile_chat: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "data")]
pub enum DeviceAgentResult {
    Setup(DeviceAgentSetup),
    Started(String),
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
    Calendar,
}

impl Service {
    pub fn key(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Slack => "slack",
            Self::Jira => "jira",
            Self::Calendar => "calendar",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Email => "Email",
            Self::Slack => "Slack",
            Self::Jira => "Jira",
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

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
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

#[derive(Debug, Serialize, Deserialize)]
pub struct ScheduledJobs {
    pub jobs: Vec<ScheduledJob>,
    pub today: String,
    pub timezone: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub history: std::collections::BTreeMap<u64, Vec<JobRun>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AttentionId {
    pub session: u64,
    pub request: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Attention {
    pub id: AttentionId,
    pub label: String,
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
    pub model: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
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
    Ask {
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
    NoConnection,
    Ready { scope: DeviceGeniScope },
    Started { ticket: String },
    Pending,
    Answer { text: String },
    Canceled,
    Unavailable,
    Error { message: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeniScreen {
    Profiles,
    EmailSetup,
    SlackSetup,
    JiraSetup,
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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chat {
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
    #[serde(default)]
    pub can_interrupt: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Yolo {
    pub enabled: bool,
    pub version: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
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

#[derive(Clone, Debug, Serialize, Deserialize)]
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

#[derive(Clone, Debug, Serialize, Deserialize)]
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
    pub id: String,
    pub user: bool,
    pub text: String,
    #[serde(default)]
    pub images: Vec<ImageAttachment>,
}

#[derive(Debug, Serialize, Deserialize)]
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
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub text: String,
    pub options: Vec<String>,
    pub free: bool,
    pub secret: bool,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cell {
    pub text: String,
    pub foreground: Rgb,
    pub background: Rgb,
    pub selected: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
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
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "data")]
pub enum Reply {
    DeviceSetup(DeviceSetup),
    DeviceRecoveryKey(SecretText),
    DeviceReadTicket(u64),
    DeviceReadPending,
    PairedProjectTasks {
        device: String,
        scope: String,
        tasks: Option<Vec<PairedProjectTask>>,
    },
    DeviceAgentResult(DeviceAgentResult),
    DeviceSessions(Vec<SharedSession>),
    PairedSessions {
        sessions: Vec<SharedSession>,
        can_setup: bool,
    },
    SharedChat(Vec<SharedMessage>),
    PairedTerminal(PairedTerminalView),
    PairedChat(PairedChat),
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
        meeting_followups: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        paired_project_tasks: bool,
    },
    HostUpdateReview {
        host: [u8; 16],
        blockers: Vec<UpdateBlocker>,
    },
    MeetingAudio(MeetingAudio),
    Dictation {
        busy: bool,
        text: Option<String>,
    },
    Started(Session),
    Sessions(Vec<Session>),
    LocalSetup(LocalSetup),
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
    InboxHandled {
        report: ServiceReport,
        unread: usize,
    },
    Meetings(Vec<Meeting>),
    Meeting(Meeting),
    MeetingSources(Vec<MeetingSource>),
    ScheduledJob(ScheduledJob),
    JobRun(JobRun),
    ServiceConnected {
        job: u64,
        run: JobRun,
    },
    Attention(Vec<Attention>),
    GeniConnection(GeniConnection),
    GeniTicket(u64),
    GeniAnswer(GeniResponse),
    GeniPending,
    Output(Output),
    Screen(Screen),
    ScreenUnavailable,
    Chat(Chat),
    EarlierChat(ChatPage),
    Draft(Draft),
    Acquired {
        next_input: u64,
    },
    Queued,
    Ok,
    Error(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeviceSetup {
    pub available: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager: Option<DeviceManager>,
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
    pub yolo: bool,
    #[serde(default)]
    pub inbox: bool,
    #[serde(default)]
    pub calendar: bool,
    #[serde(default)]
    pub geni: Option<bool>,
    #[serde(default)]
    pub can_start_here: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceView {
    Tasks,
    Inbox,
    Calendar,
    AgentSetup,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairedHost {
    pub device: String,
    pub name: String,
    #[serde(default)]
    pub can_start_here: bool,
    #[serde(default)]
    pub server: bool,
    #[serde(default)]
    pub chat_access: Option<bool>,
    #[serde(default)]
    pub terminal_access: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_tasks: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_task_scope: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedProjectTask {
    pub id: u64,
    pub title: String,
    pub done: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedSession {
    pub key: String,
    pub title: String,
    pub folder: String,
    pub state: String,
    pub can_read: bool,
    #[serde(default)]
    pub terminal: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairedTerminalRequest {
    Read,
    Input { text: String },
    History { rows: u32 },
    Close,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedTerminalView {
    pub handle: u64,
    pub screen: Option<PairedTerminalScreen>,
    pub panes: Option<Vec<SharedTerminalPane>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedTerminalScreen {
    pub cols: u16,
    pub rows: u16,
    pub history: u32,
    pub ansi: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedTerminalPane {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedMessage {
    pub user: bool,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairedChatAction {
    Send {
        text: String,
    },
    Choice {
        request: String,
        index: usize,
    },
    Decide {
        request: String,
        approval: SecretText,
        allow: bool,
    },
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PairedChat {
    pub messages: Vec<PairedChatMessage>,
    pub can_send: bool,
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
    pub pending: Option<PairedDraftReply>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PairedDraftReply {
    pub id: String,
    pub text: String,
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
    Save { text: String },
    Clear { id: String },
    Send,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairedChatMessage {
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
    },
    Command {
        command: String,
        folder: String,
        approval: SecretText,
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
