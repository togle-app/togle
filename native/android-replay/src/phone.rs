mod clipboard;
#[path = "live_terminal.rs"]
mod live_terminal;
#[cfg(target_os = "android")]
mod vault;
#[cfg(target_os = "ios")]
#[path = "phone/vault_ios.rs"]
mod vault;

use anyhow::{Context, Result, anyhow, ensure};
use eframe::egui;
use live_terminal::{LiveTerminal, ViewAction};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use togle_native_reach::{
    Account, DeviceAction, DeviceChat, DeviceKind, DevicePrompt, DeviceReader, DeviceTask,
    DeviceTasks, Identity, Invitation, JoinExchange, JoinProgress, JoinedDevice, ProjectEvent,
    ProjectInboxItem, ProjectTasks, RelayEndpoint,
};
use togle_native_terminal::agent_setup::{
    AgentSetup, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup,
};
use togle_session::{CAPTION_SAMPLES, DeviceCaptionRequest, DeviceCaptionResult};
use togle_session::{DeviceMeetingRequest, DeviceMeetingResult, GeniChatMessage};
#[cfg(target_os = "android")]
#[path = "phone/captions_android.rs"]
mod microphone;
#[cfg(target_os = "ios")]
#[path = "phone/captions_ios.rs"]
mod microphone;
use vault::{Record, Vault};
#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;
use zeroize::Zeroizing;

const ACCOUNT: Option<&str> = option_env!("TOGLE_NATIVE_ACCOUNT_URL");
const PUBLIC: Option<&str> = option_env!("TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY");
const RELAY: Option<&str> = option_env!("TOGLE_NATIVE_RELAY_URL");
const DRAFT_LIMIT: usize = 32;

#[derive(serde::Deserialize, serde::Serialize)]
struct Drafts {
    scope: [String; 3],
    drafts: Vec<(String, String, String)>,
}

enum Operation {
    Status,
    Code(String),
    SignIn(String, Zeroizing<String>),
    Pair(Zeroizing<String>, String, bool),
    Sessions(String),
    Project(String, ProjectPage),
    Agent(String, DeviceAgentRequest),
    Meeting(String, DeviceMeetingRequest),
    Caption(String, DeviceCaptionRequest),
    Chat(String, String),
    EarlierChat(String, String, String),
    Act(String, String, DeviceAction),
}

impl Operation {
    fn target(&self) -> Option<&str> {
        match self {
            Self::Caption(host, _) => Some(host),
            Self::Sessions(host)
            | Self::Project(host, _)
            | Self::Agent(host, _)
            | Self::Meeting(host, _)
            | Self::Chat(host, _)
            | Self::EarlierChat(host, _, _)
            | Self::Act(host, _, _) => Some(host),
            _ => None,
        }
    }
}

enum Update {
    Status {
        account: Option<String>,
        devices: Vec<(String, String)>,
        drafts: Option<Drafts>,
        membership_saved: bool,
    },
    CodeSent,
    Sessions(DeviceTasks),
    Project(Project),
    Agent(DeviceAgentResult),
    Meeting(DeviceMeetingResult, DeviceMeetingRequest),
    Caption(DeviceCaptionResult, bool),
    Chat(DeviceChat),
    EarlierChat(DeviceChat),
    Committed {
        task: String,
        clear_draft: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProjectPage {
    Tasks,
    Inbox,
    Meetings,
}

impl ProjectPage {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Tasks, "Tasks"),
        (Self::Inbox, "Inbox"),
        (Self::Meetings, "Meetings"),
    ];
}

enum Project {
    Tasks(ProjectTasks),
    Inbox(Vec<ProjectInboxItem>),
    Meetings(Vec<ProjectEvent>),
}

impl Project {
    fn captions_allowed(&self, meeting: u64) -> bool {
        matches!(self, Self::Meetings(events) if events.iter().any(|event|
            event.meeting_chat == Some(meeting) && event.captions))
    }
    fn page(&self) -> ProjectPage {
        match self {
            Self::Tasks(_) => ProjectPage::Tasks,
            Self::Inbox(_) => ProjectPage::Inbox,
            Self::Meetings(_) => ProjectPage::Meetings,
        }
    }

    fn show(&self, ui: &mut egui::Ui, can_prepare: bool) -> Option<DeviceMeetingRequest> {
        let mut selected = None;
        match self {
            Self::Tasks(tasks) => show_project(ui, tasks),
            Self::Inbox(items) => {
                ui.heading("Inbox");
                if items.is_empty() {
                    ui.label("No shared Inbox items.");
                }
                egui::ScrollArea::vertical()
                    .id_salt("paired-project-inbox")
                    .show(ui, |ui| {
                        for item in items {
                            if item.urgent {
                                ui.strong(&item.title);
                            } else {
                                ui.label(&item.title);
                            }
                            ui.weak(&item.source);
                            if !item.next.is_empty() {
                                ui.label(&item.next);
                            }
                            ui.add_space(8.0);
                        }
                    });
            }
            Self::Meetings(events) => {
                ui.heading("Meetings");
                if events.is_empty() {
                    ui.label("No upcoming events on the shared calendars.");
                }
                egui::ScrollArea::vertical()
                    .id_salt("paired-project-calendar")
                    .show(ui, |ui| {
                        for (index, event) in events.iter().enumerate() {
                            ui.strong(&event.title);
                            ui.label(&event.when);
                            ui.weak(&event.source);
                            if let Some(preparation) = &event.preparation {
                                ui.push_id((index, &event.title, &event.when), |ui| {
                                    ui.collapsing("Preparation", |ui| ui.label(preparation));
                                });
                            }
                            if let Some(meeting) = event.meeting_chat {
                                ui.push_id(meeting, |ui| {
                                    if ui.button("Ask Geni").clicked() {
                                        selected = Some(DeviceMeetingRequest::Open { meeting });
                                    }
                                });
                            }
                            if let Some(preparation) = &event.prepare
                                && can_prepare
                            {
                                ui.push_id((preparation.meeting, "prepare"), |ui| {
                                    if preparation.ready_for_review {
                                        ui.weak("Preparation is ready for review on the host.");
                                    } else if preparation.failed {
                                        ui.weak("The host couldn’t finish preparation.");
                                    }
                                    let label = if preparation.working {
                                        "Preparing…"
                                    } else {
                                        "Prepare meeting"
                                    };
                                    if ui
                                        .add_enabled(!preparation.working, egui::Button::new(label))
                                        .clicked()
                                    {
                                        selected = Some(DeviceMeetingRequest::Prepare {
                                            meeting: preparation.meeting,
                                        });
                                    }
                                });
                            }
                            ui.add_space(8.0);
                        }
                    });
            }
        }
        selected
    }
}

struct MeetingChat {
    id: u64,
    title: String,
    messages: Vec<GeniChatMessage>,
    draft: String,
    ticket: Option<u64>,
    checking: Instant,
    captions: String,
}

struct PhoneCaptions {
    host: String,
    meeting: u64,
    id: Option<u64>,
    mic: Option<microphone::Microphone>,
    buffer: Vec<i16>,
    sequence: u64,
    stopped: bool,
    sent_stop: bool,
    paused: bool,
    pause_request: Option<bool>,
    checked: Instant,
}

impl PhoneCaptions {
    fn stop(&mut self) -> Result<()> {
        self.stopped = true;
        if let Some(mic) = self.mic.take() {
            mic.finish(&mut self.buffer)?;
        }
        Ok(())
    }

    fn leave_meeting(&mut self) {
        self.mic = None;
        self.stopped = true;
        self.buffer.clear();
    }

    fn next_request(&mut self, capture: u64) -> DeviceCaptionRequest {
        let meeting = self.meeting;
        if !self.stopped
            && let Some(paused) = self.pause_request.take()
        {
            self.paused = paused;
            DeviceCaptionRequest::Pause {
                meeting,
                capture,
                paused,
            }
        } else if !self.buffer.is_empty() {
            let count = self.buffer.len().min(CAPTION_SAMPLES);
            let samples = self.buffer.drain(..count).collect();
            let sequence = self.sequence;
            self.sequence += 1;
            DeviceCaptionRequest::Audio {
                meeting,
                capture,
                sequence,
                samples,
            }
        } else if self.stopped && !self.sent_stop {
            self.sent_stop = true;
            DeviceCaptionRequest::Stop { meeting, capture }
        } else {
            DeviceCaptionRequest::Status { meeting, capture }
        }
    }

    fn start_microphone(
        &mut self,
        open: impl FnOnce() -> Result<microphone::Microphone>,
    ) -> Result<()> {
        open()
            .map(|microphone| self.mic = Some(microphone))
            .inspect_err(|_| {
                self.stopped = true;
            })
    }
}

#[cfg(test)]
mod caption_tests {
    use super::*;

    #[test]
    fn stopping_sends_every_buffered_packet_before_stop() -> Result<()> {
        let mut capture = PhoneCaptions {
            host: "fixture".into(),
            meeting: 1,
            id: Some(2),
            mic: None,
            buffer: vec![100; CAPTION_SAMPLES + 2],
            sequence: 3,
            stopped: false,
            sent_stop: false,
            paused: false,
            pause_request: None,
            checked: Instant::now(),
        };
        capture.stop()?;
        assert!(matches!(
            capture.next_request(2),
            DeviceCaptionRequest::Audio { meeting: 1, capture: 2, sequence: 3, samples }
                if samples.len() == CAPTION_SAMPLES
        ));
        assert!(matches!(
            capture.next_request(2),
            DeviceCaptionRequest::Audio { meeting: 1, capture: 2, sequence: 4, samples }
                if samples == [100, 100]
        ));
        assert!(matches!(
            capture.next_request(2),
            DeviceCaptionRequest::Stop { .. }
        ));
        assert!(matches!(
            capture.next_request(2),
            DeviceCaptionRequest::Status { .. }
        ));

        capture.stopped = false;
        capture.sent_stop = false;
        capture.buffer.extend([200, 200]);
        capture.leave_meeting();
        assert!(matches!(
            capture.next_request(2),
            DeviceCaptionRequest::Stop { .. }
        ));
        Ok(())
    }
}

struct Connection {
    host: String,
    reader: DeviceReader,
}

type Answer = Result<(Update, Option<Box<Connection>>)>;

pub struct Phone {
    #[cfg(target_os = "android")]
    android: AndroidApp,
    #[cfg(target_os = "android")]
    keyboard: crate::android_ime::Keyboard,
    store: PathBuf,
    pending: Option<Receiver<Answer>>,
    refresh_in_background: bool,
    last_chat_check: Option<Instant>,
    connection: Option<Box<Connection>>,
    account: Option<String>,
    devices: Vec<(String, String)>,
    active: Option<String>,
    tasks: Vec<DeviceTask>,
    project_allowed: [bool; 3],
    project: Option<Project>,
    project_request: Option<ProjectPage>,
    meeting_chat: Option<MeetingChat>,
    checking_meeting: bool,
    checking_captions: bool,
    captions: Option<PhoneCaptions>,
    checking_agent_setup: bool,
    project_check: Option<Instant>,
    agent_setup_allowed: bool,
    new_session: bool,
    agent_setup: Option<DeviceAgentSetup>,
    setup_form: AgentSetup,
    chat: Option<DeviceChat>,
    earlier_chat: Option<DeviceChat>,
    drafts: BTreeMap<(String, String), String>,
    drafts_scope: Option<[String; 3]>,
    drafts_changed: Option<Instant>,
    needs_refresh: bool,
    terminal: Option<LiveTerminal>,
    terminal_visible: bool,
    email: String,
    code: Zeroizing<String>,
    invite: Zeroizing<String>,
    name: String,
    replacing_group: bool,
    membership_saved: bool,
    code_sent: bool,
    error: Option<String>,
}

impl Phone {
    #[cfg(target_os = "android")]
    fn new(android: AndroidApp) -> Result<Self> {
        let store = android
            .internal_data_path()
            .context("Android did not provide app storage")?
            .join("devices");
        Ok(Self::restore(store, android))
    }

    #[cfg(target_os = "ios")]
    pub fn new() -> Result<Self> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute())
            .context("App storage is unavailable")?;
        let store = home.join("Library/Application Support/Togle Native Dev/Devices");
        Ok(Self::restore(store))
    }

    fn restore(store: PathBuf, #[cfg(target_os = "android")] android: AndroidApp) -> Self {
        let mut app = Self {
            #[cfg(target_os = "android")]
            android,
            #[cfg(target_os = "android")]
            keyboard: Default::default(),
            store,
            pending: None,
            refresh_in_background: false,
            last_chat_check: None,
            connection: None,
            account: None,
            devices: Vec::new(),
            active: None,
            tasks: Vec::new(),
            project_allowed: [false; 3],
            project: None,
            project_request: None,
            meeting_chat: None,
            checking_meeting: false,
            checking_captions: false,
            captions: None,
            checking_agent_setup: false,
            project_check: None,
            agent_setup_allowed: false,
            new_session: false,
            agent_setup: None,
            setup_form: AgentSetup::default(),
            chat: None,
            earlier_chat: None,
            drafts: BTreeMap::new(),
            drafts_scope: None,
            drafts_changed: None,
            needs_refresh: false,
            terminal: None,
            terminal_visible: false,
            email: String::new(),
            code: Zeroizing::new(String::new()),
            invite: Zeroizing::new(String::new()),
            name: phone_name().into(),
            replacing_group: false,
            membership_saved: false,
            code_sent: false,
            error: None,
        };
        if ACCOUNT.is_some() && PUBLIC.is_some() && RELAY.is_some() {
            app.run(Operation::Status);
        }
        app
    }

    fn run(&mut self, operation: Operation) {
        if self.pending.is_some() {
            return;
        }
        let project_request = match &operation {
            Operation::Project(_, page) => Some(*page),
            _ => None,
        };
        let checking_agent_setup = matches!(&operation, Operation::Agent(..));
        let checking_meeting = matches!(&operation, Operation::Meeting(..));
        let checking_captions = matches!(&operation, Operation::Caption(..));
        let (tx, rx) = sync_channel(1);
        let related = match &operation {
            Operation::Chat(host, task)
            | Operation::EarlierChat(host, task, _)
            | Operation::Act(host, task, _) => self
                .terminal
                .as_ref()
                .filter(|terminal| terminal.matches(host, task)),
            _ => None,
        };
        let operation = if let Some(terminal) = related {
            match terminal.query(operation, tx.clone()) {
                None => {
                    self.pending = Some(rx);
                    self.error = None;
                    return;
                }
                Some(operation) => operation,
            }
        } else {
            operation
        };
        let terminal = self.terminal.take();
        let connection = self
            .connection
            .take()
            .filter(|connection| operation.target() == Some(&connection.host));
        self.terminal_visible = false;
        let root = self.store.clone();
        let worker = std::thread::Builder::new()
            .name("togle-phone-devices".into())
            .spawn(move || {
                if let Some(terminal) = terminal {
                    terminal.close();
                }
                let result = if let Some(host) = operation.target().map(str::to_owned) {
                    (|| {
                        let mut connection = match connection {
                            Some(connection) => connection,
                            None => Box::new(Connection {
                                reader: connect_device(root, host.clone())?,
                                host,
                            }),
                        };
                        let update = remote_operation(&mut connection.reader, operation)?;
                        Ok((update, Some(connection)))
                    })()
                } else {
                    execute(root, operation).map(|update| (update, None))
                };
                let _ = tx.send(result);
            });
        if worker.is_ok() {
            self.pending = Some(rx);
            self.checking_agent_setup = checking_agent_setup;
            self.checking_meeting = checking_meeting;
            {
                self.checking_captions = checking_captions;
            }
            self.project_request = project_request;
            self.error = None;
        } else {
            self.error = Some("Could not start the device request".into());
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(changed) = self.drafts_changed {
            let delay = Duration::from_millis(300);
            if changed.elapsed() >= delay {
                self.checkpoint_drafts();
            } else {
                ctx.request_repaint_after(delay.saturating_sub(changed.elapsed()));
            }
        }
        let Some(receiver) = &self.pending else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(250));
                return;
            }
            Err(TryRecvError::Disconnected) => Err(anyhow!("The device request stopped")),
        };
        self.pending = None;
        let project_request = self.project_request.take();
        let checking_agent_setup = std::mem::take(&mut self.checking_agent_setup);
        let checking_meeting = std::mem::take(&mut self.checking_meeting);
        let checking_captions = std::mem::take(&mut self.checking_captions);
        let background = std::mem::take(&mut self.refresh_in_background);
        let update = match result {
            Ok((update, connection)) => {
                self.connection = connection;
                update
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.earlier_chat = None;
                if error.is::<togle_native_reach::DeviceUpdateRequired>() {
                    self.tasks.clear();
                    self.project = None;
                    self.project_allowed = [false; 3];
                    self.agent_setup_allowed = false;
                    self.new_session = false;
                    self.agent_setup = None;
                    self.setup_form = AgentSetup::default();
                    self.chat = None;
                    self.meeting_chat = None;
                    self.captions = None;
                    self.terminal_visible = false;
                    if let Some(terminal) = self.terminal.take() {
                        terminal.keep_view(false);
                    }
                    return;
                }
                if checking_agent_setup {
                    self.setup_form.clear_sign_in();
                }
                if checking_meeting {
                    self.meeting_chat = None;
                }
                if checking_captions {
                    self.captions = None;
                }
                if let Some(page) = project_request {
                    if page == ProjectPage::Tasks {
                        log::info!("Paired project Tasks unavailable");
                    }
                    self.project_allowed[page as usize] = false;
                    if self
                        .project
                        .as_ref()
                        .is_some_and(|project| project.page() == page)
                    {
                        self.project = None;
                        if background {
                            self.error = None;
                        }
                    }
                }
                return;
            }
        };
        match update {
            Update::Status {
                account,
                devices,
                drafts,
                membership_saved,
            } => {
                log::info!("Native workspace loaded");
                self.drafts.clear();
                self.drafts_scope = drafts.map(|drafts| {
                    for (host, task, text) in drafts.drafts.into_iter().take(DRAFT_LIMIT) {
                        if text.len() <= 4000
                            && (1..=200).contains(&task.len())
                            && devices.iter().any(|(id, _)| *id == host)
                        {
                            self.drafts.insert((host, task), text);
                        }
                    }
                    drafts.scope
                });
                self.account = account;
                self.devices = devices;
                self.earlier_chat = None;
                self.replacing_group = false;
                self.membership_saved = membership_saved;
                if self
                    .active
                    .as_ref()
                    .is_none_or(|active| !self.devices.iter().any(|(id, _)| active == id))
                {
                    self.active = self.devices.first().map(|(id, _)| id.clone());
                    self.tasks.clear();
                    self.project = None;
                    self.project_allowed = [false; 3];
                    self.new_session = false;
                    self.agent_setup_allowed = false;
                    self.agent_setup = None;
                    self.setup_form = AgentSetup::default();
                }
            }
            Update::CodeSent => self.code_sent = true,
            Update::Sessions(report) => {
                log::info!("Paired session list loaded");
                self.tasks = report.tasks;
                self.agent_setup_allowed = report.agent_setup;
                if !self.agent_setup_allowed {
                    self.new_session = false;
                    self.agent_setup = None;
                    self.setup_form.clear_sign_in();
                }
                self.project_allowed = [
                    report.project_tasks,
                    report.project_inbox,
                    report.project_calendar,
                ];
                if self
                    .project
                    .as_ref()
                    .is_some_and(|project| !self.project_allowed[project.page() as usize])
                {
                    self.project = None;
                }
            }
            Update::Project(project) => {
                if project.page() == ProjectPage::Tasks {
                    log::info!("Paired project Tasks loaded");
                } else if project.page() == ProjectPage::Meetings {
                    log::info!("Paired project Meetings loaded");
                }
                self.project = Some(project);
                self.project_check = Some(Instant::now());
            }
            Update::Meeting(result, request) => match result {
                DeviceMeetingResult::Thread { title, messages } => {
                    if self
                        .meeting_chat
                        .as_ref()
                        .is_some_and(|chat| chat.title.is_empty())
                    {
                        log::info!("Paired meeting conversation opened");
                        if self
                            .meeting_chat
                            .as_ref()
                            .is_some_and(|chat| !chat.draft.is_empty())
                        {
                            log::info!("Paired meeting draft restored");
                        }
                    }
                    if let Some(chat) = &mut self.meeting_chat {
                        chat.title = title;
                        chat.messages = messages;
                        chat.ticket = None;
                    }
                }
                DeviceMeetingResult::Pending(ticket) => {
                    if let Some(chat) = &mut self.meeting_chat {
                        if let DeviceMeetingRequest::Ask { text, .. } = &request
                            && text == &chat.draft
                        {
                            chat.draft.clear();
                            if let Some(host) = self.active.as_ref() {
                                self.drafts.remove(&(host.clone(), meeting_draft(chat.id)));
                                self.drafts_changed = Some(Instant::now());
                            }
                        }
                        chat.ticket = Some(ticket);
                    }
                }
                DeviceMeetingResult::Unavailable => {
                    log::info!("Paired meeting conversation unavailable");
                    if matches!(request, DeviceMeetingRequest::Prepare { .. }) {
                        self.error = Some(
                            "This device cannot use the meeting’s preparation sources.".into(),
                        );
                        return;
                    }
                    self.meeting_chat = None;
                    self.project = None;
                    if let Some(host) = self.active.clone() {
                        self.run(Operation::Project(host, ProjectPage::Meetings));
                    }
                }
                DeviceMeetingResult::Error(error) => {
                    if let Some(chat) = &mut self.meeting_chat {
                        chat.ticket = None;
                    }
                    self.error = Some(error);
                }
                DeviceMeetingResult::Preparing => {
                    self.project_check = None;
                }
            },
            Update::Caption(result, resumed) => self.caption_update(result, resumed),
            Update::Agent(result) => match result {
                DeviceAgentResult::Setup(setup) => {
                    log::info!("Paired agent setup loaded");
                    self.agent_setup = Some(setup);
                    self.setup_form.inventory_received();
                }
                DeviceAgentResult::Started(_) => {
                    self.new_session = false;
                    if let Some(host) = self.active.clone() {
                        self.run(Operation::Sessions(host));
                    }
                }
                DeviceAgentResult::SignIn(sign_in) => self.setup_form.update_sign_in(sign_in),
                DeviceAgentResult::Unavailable => {
                    log::info!("Paired agent setup unavailable");
                    self.agent_setup = None;
                    self.setup_form = AgentSetup::default();
                    self.agent_setup_allowed = false;
                    self.new_session = false;
                }
                DeviceAgentResult::Error(error) => {
                    self.setup_form.clear_sign_in();
                    self.error = Some(error);
                }
            },
            Update::Chat(chat) => {
                self.last_chat_check = Some(Instant::now());
                if !background
                    || self
                        .chat
                        .as_ref()
                        .is_some_and(|view| view.task == chat.task)
                {
                    if !chat.history_allowed
                        || self
                            .earlier_chat
                            .as_ref()
                            .is_some_and(|page| page.task != chat.task)
                    {
                        self.earlier_chat = None;
                    } else if let Some(page) = &mut self.earlier_chat
                        && let Some(current) = &self.chat
                        && let Some(first) = chat
                            .activity
                            .first()
                            .and_then(|line| line.cursor.as_deref())
                        && let Some(end) = current
                            .activity
                            .iter()
                            .position(|line| line.cursor.as_deref() == Some(first))
                    {
                        page.activity.extend_from_slice(&current.activity[..end]);
                    }
                    self.chat = Some(chat);
                    self.needs_refresh = false;
                }
            }
            Update::EarlierChat(mut page) => {
                if !page.history_allowed {
                    self.earlier_chat = None;
                    if let Some(chat) = &mut self.chat {
                        chat.earlier = None;
                    }
                } else if let Some(notice) = page.history_notice.take() {
                    self.error = Some(notice);
                } else if self
                    .chat
                    .as_ref()
                    .is_some_and(|chat| chat.task == page.task)
                {
                    if let Some(loaded) = self.earlier_chat.take() {
                        page.activity.extend(loaded.activity);
                    }
                    self.earlier_chat = Some(page);
                }
            }
            Update::Committed { task, clear_draft } => {
                if let Some(host) = self.active.clone() {
                    if clear_draft {
                        self.drafts.remove(&(host.clone(), task.clone()));
                        self.checkpoint_drafts();
                    }
                    self.run(Operation::Chat(host, task));
                }
            }
        }
    }

    fn checkpoint_drafts(&mut self) {
        self.drafts_changed = None;
        let Some(scope) = self.drafts_scope.clone() else {
            return;
        };
        let drafts = self
            .drafts
            .iter()
            .filter(|(_, text)| !text.is_empty())
            .map(|((host, task), text)| (host.clone(), task.clone(), text.clone()))
            .take(DRAFT_LIMIT)
            .collect();
        let result = serde_json::to_string(&Drafts { scope, drafts })
            .map(Zeroizing::new)
            .map_err(anyhow::Error::from)
            .and_then(|data| Vault::new(self.store.clone()).save(Record::Drafts, &data));
        if result.is_err() {
            self.error =
                Some("The draft is available here, but could not be saved on this phone.".into());
        }
    }

    fn show_chat(&mut self, ui: &mut egui::Ui) {
        let Some(host) = self.active.clone() else {
            return;
        };
        let Some(chat) = &self.chat else { return };
        let task = chat.task.clone();
        let summary = self.tasks.iter().find(|row| row.key == task);
        let title = summary.map_or("Conversation", |row| row.title.as_str());
        let mut refresh = false;
        let mut terminal = false;
        ui.horizontal(|ui| {
            if ui.button("Back to Agents").clicked() {
                self.chat = None;
                self.earlier_chat = None;
                return;
            }
            ui.strong(title);
            refresh = ui
                .add_enabled(self.pending.is_none(), egui::Button::new("Refresh"))
                .clicked();
            if summary.is_some_and(|row| row.remote_terminal) {
                terminal = ui
                    .add_enabled(self.pending.is_none(), egui::Button::new("Terminal"))
                    .clicked();
            }
        });
        if terminal && let Some(summary) = summary.cloned() {
            self.open_terminal(host, summary);
            return;
        }
        let Some(chat) = &self.chat else { return };
        let can_send = chat
            .can_send
            .unwrap_or_else(|| summary.is_some_and(|row| row.can_send));
        let pending = chat
            .pending
            .as_deref()
            .or_else(|| summary.map(|row| row.pending.as_slice()))
            .unwrap_or_default();
        let mut action = None;
        egui::TopBottomPanel::bottom("phone-chat-composer").show_inside(ui, |ui| {
            if can_send {
                let key = (host.clone(), task.clone());
                if !self.drafts.contains_key(&key) && self.drafts.len() >= DRAFT_LIMIT {
                    self.drafts.retain(|_, text| !text.is_empty());
                    if self.drafts.len() >= DRAFT_LIMIT {
                        ui.label("Send or clear a saved draft to make space.");
                        return;
                    }
                }
                let draft = self.drafts.entry(key).or_default();
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(draft)
                                .char_limit(1000)
                                .desired_width((ui.available_width() - 65.0).max(100.0))
                                .hint_text("Reply"),
                        )
                        .changed()
                    {
                        self.drafts_changed = Some(Instant::now());
                        ui.ctx().request_repaint_after(Duration::from_millis(300));
                    }
                    if ui
                        .add_enabled(
                            self.pending.is_none()
                                && !self.needs_refresh
                                && !draft.trim().is_empty()
                                && draft.len() <= 4000,
                            egui::Button::new("Send"),
                        )
                        .clicked()
                    {
                        action = Some(DeviceAction::Send(draft.clone()));
                    }
                });
            }
        });
        let mut earlier = None;
        let transcript = egui::ScrollArea::vertical()
            .id_salt(("device-chat", &host, &task))
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let mut prompts = Vec::new();
                let loaded = self
                    .earlier_chat
                    .as_ref()
                    .filter(|page| page.task == chat.task);
                let cursor = loaded.map_or(chat.earlier.as_ref(), |page| page.earlier.as_ref());
                if let Some(cursor) = cursor
                    && ui
                        .add_enabled(
                            self.pending.is_none(),
                            egui::Button::new("Earlier messages"),
                        )
                        .clicked()
                {
                    earlier = Some(cursor.clone());
                }
                for row in loaded
                    .into_iter()
                    .flat_map(|page| &page.activity)
                    .chain(&chat.activity)
                {
                    if row.kind == "you" {
                        prompts.push((phone_user_message(ui, &row.text, true), row.text.as_str()));
                    } else {
                        ui.label(&row.text);
                    }
                    ui.add_space(8.0);
                }
                ui.add_enabled_ui(self.pending.is_none() && !self.needs_refresh, |ui| {
                    for request in pending {
                        match &request.prompt {
                            DevicePrompt::Question { question, choices } if !choices.is_empty() => {
                                ui.strong(question);
                                for (index, choice) in choices.iter().take(10).enumerate() {
                                    if ui.button(choice).clicked() {
                                        action = Some(DeviceAction::Choice {
                                            request: request.id.clone(),
                                            index,
                                        });
                                    }
                                }
                            }
                            DevicePrompt::Command {
                                command,
                                folder,
                                approval: Some(approval),
                            } => {
                                ui.strong("Command approval");
                                ui.monospace(command);
                                ui.small(folder);
                                ui.horizontal(|ui| {
                                    for (label, allow) in [("Approve once", true), ("Deny", false)]
                                    {
                                        if ui.button(label).clicked() {
                                            action = Some(DeviceAction::Decide {
                                                request: request.id.clone(),
                                                approval: approval.clone(),
                                                allow,
                                            });
                                        }
                                    }
                                });
                            }
                            _ => {}
                        }
                    }
                });
                prompts
            });
        togle_native_terminal::canvas::draw_chat_header(
            ui,
            transcript.inner_rect,
            &transcript.inner,
            "You",
        );
        if let Some(action) = action {
            self.needs_refresh = true;
            self.run(Operation::Act(host, task, action));
        } else if let Some(cursor) = earlier {
            self.run(Operation::EarlierChat(host, task, cursor));
        } else if refresh {
            self.run(Operation::Chat(host, task));
        } else if self.pending.is_none()
            && self
                .last_chat_check
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(3))
            && (self.connection.is_some() || self.terminal.is_some())
        {
            self.last_chat_check = Some(Instant::now());
            self.run(Operation::Chat(host, task));
            self.refresh_in_background = self.pending.is_some();
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        ui.ctx().request_repaint_after(Duration::from_secs(3));
    }

    fn show_meeting_chat(&mut self, ui: &mut egui::Ui) {
        let (Some(host), Some(chat)) = (self.active.clone(), &mut self.meeting_chat) else {
            return;
        };
        let close = ui
            .horizontal(|ui| {
                let close = ui.button("‹ Meetings").clicked();
                ui.strong(&chat.title);
                close
            })
            .inner;
        if close {
            self.meeting_chat = None;
            self.project_check = Some(Instant::now());
            return;
        }
        let mut start_captions = false;
        if self
            .project
            .as_ref()
            .is_some_and(|project| project.captions_allowed(chat.id))
        {
            if let Some(capture) = &mut self.captions {
                ui.horizontal(|ui| {
                    let ready = capture.id.is_some()
                        && capture.pause_request.is_none()
                        && self.pending.is_none()
                        && !capture.stopped;
                    let label = if capture.paused { "Resume" } else { "Pause" };
                    if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                        let pause = !capture.paused;
                        capture.pause_request = Some(pause);
                        if pause {
                            capture.mic = None;
                            capture.buffer.clear();
                        }
                    }
                    if ui
                        .add_enabled(!capture.stopped, egui::Button::new("Stop live captions"))
                        .clicked()
                    {
                        self.error = capture.stop().err().map(|error| error.to_string());
                    }
                });
            } else {
                start_captions = ui
                    .add_enabled(
                        self.pending.is_none(),
                        egui::Button::new("Start live captions"),
                    )
                    .clicked();
                ui.small("Uses your microphone and sends audio to OpenAI for transcription.");
            }
        }
        let can_send = self.pending.is_none() && chat.ticket.is_none() && !chat.title.is_empty();
        let mut ask = None;
        let mut edited = false;
        egui::TopBottomPanel::bottom("phone-meeting-composer").show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut chat.draft)
                        .hint_text("Ask Geni about this meeting")
                        .char_limit(1000)
                        .desired_width((ui.available_width() - 70.0).max(50.0)),
                );
                edited |= edit.changed();
                let ready = can_send && !chat.draft.trim().is_empty();
                if (ui.add_enabled(ready, egui::Button::new("Send")).clicked()
                    || (edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))))
                    && ready
                {
                    ask = Some(DeviceMeetingRequest::Ask {
                        meeting: chat.id,
                        text: chat.draft.clone(),
                    });
                }
            });
        });
        let transcript = egui::ScrollArea::vertical()
            .id_salt(("paired-meeting-chat", chat.id))
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let mut prompts = Vec::new();
                for message in &chat.messages {
                    if message.user {
                        prompts.push((
                            phone_user_message(ui, &message.text, false),
                            message.text.as_str(),
                        ));
                    } else {
                        ui.label(&message.text);
                    }
                    ui.add_space(8.0);
                }
                if chat.ticket.is_some() {
                    ui.weak("Geni is answering…");
                }
                if !chat.captions.is_empty() {
                    ui.strong("Live captions");
                    ui.label(&chat.captions);
                    if ui
                        .add_enabled(
                            chat.draft.trim().is_empty(),
                            egui::Button::new("Ask Geni about these captions"),
                        )
                        .on_hover_text("Review the draft before sharing it in this meeting Chat.")
                        .clicked()
                    {
                        let start = chat
                            .captions
                            .ceil_char_boundary(chat.captions.len().saturating_sub(760));
                        let excerpt = chat.captions[start..]
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        chat.draft = format!(
                            "Summarize the main points from this caption excerpt. “{excerpt}”"
                        );
                        edited = true;
                    }
                }
                prompts
            });
        togle_native_terminal::canvas::draw_chat_header(
            ui,
            transcript.inner_rect,
            &transcript.inner,
            "You",
        );
        if edited {
            let key = (host.clone(), meeting_draft(chat.id));
            if chat.draft.is_empty() {
                self.drafts.remove(&key);
                self.drafts_changed = Some(Instant::now());
            } else if self.drafts.contains_key(&key) || self.drafts.len() < DRAFT_LIMIT {
                self.drafts.insert(key, chat.draft.clone());
                self.drafts_changed = Some(Instant::now());
            }
            ui.ctx().request_repaint_after(Duration::from_millis(300));
        }
        let refresh = Duration::from_secs(3);
        if start_captions {
            let meeting = chat.id;
            self.start_captions(host, meeting);
            return;
        }
        if ask.is_some() || (self.pending.is_none() && chat.checking.elapsed() >= refresh) {
            let periodic = ask.is_none();
            let request = ask.unwrap_or(match chat.ticket {
                Some(ticket) => DeviceMeetingRequest::Poll {
                    meeting: chat.id,
                    ticket,
                },
                None => DeviceMeetingRequest::Open { meeting: chat.id },
            });
            chat.checking = Instant::now();
            self.run(Operation::Meeting(host, request));
            self.refresh_in_background = periodic && self.pending.is_some();
        }
        ui.ctx().request_repaint_after(refresh);
    }

    fn start_captions(&mut self, host: String, meeting: u64) {
        #[cfg(target_os = "android")]
        let permission = microphone::request_permission(&self.android);
        #[cfg(target_os = "ios")]
        let permission = microphone::request_permission();
        match permission {
            Ok(true) => {
                self.captions = Some(PhoneCaptions {
                    host: host.clone(),
                    meeting,
                    id: None,
                    mic: None,
                    buffer: Vec::new(),
                    sequence: 0,
                    stopped: false,
                    sent_stop: false,
                    paused: false,
                    pause_request: None,
                    checked: Instant::now(),
                });
                self.run(Operation::Caption(
                    host,
                    DeviceCaptionRequest::Start { meeting },
                ));
                if self.pending.is_none() {
                    self.captions = None;
                }
            }
            Ok(false) => {
                self.error = Some("Allow microphone access, then start live captions again.".into())
            }
            Err(error) => {
                self.error = Some(error.to_string());
            }
        }
    }

    fn caption_update(&mut self, result: DeviceCaptionResult, resumed: bool) {
        #[cfg(target_os = "android")]
        let open = || microphone::Microphone::start(&self.android);
        #[cfg(target_os = "ios")]
        let open = microphone::Microphone::start;
        let Some(capture) = &mut self.captions else {
            return;
        };
        if !self
            .meeting_chat
            .as_ref()
            .is_some_and(|chat| chat.id == capture.meeting)
        {
            capture.leave_meeting();
        }
        match result {
            DeviceCaptionResult::Started(id) => {
                capture.id = Some(id);
                if !capture.stopped {
                    self.error = capture
                        .start_microphone(open)
                        .err()
                        .map(|error| error.to_string());
                }
            }
            DeviceCaptionResult::Captions(text) => {
                if resumed && !capture.stopped {
                    self.error = capture
                        .start_microphone(open)
                        .err()
                        .map(|error| error.to_string());
                }
                if let Some(chat) = self
                    .meeting_chat
                    .as_mut()
                    .filter(|chat| chat.id == capture.meeting)
                {
                    chat.captions = text;
                }
            }
            DeviceCaptionResult::Ended(text) => {
                if let Some(chat) = self
                    .meeting_chat
                    .as_mut()
                    .filter(|chat| chat.id == capture.meeting)
                {
                    chat.captions = text;
                }
                self.captions = None;
            }
            DeviceCaptionResult::Unavailable => {
                self.captions = None;
                self.error = Some("Live captions are unavailable for this meeting.".into());
            }
            DeviceCaptionResult::Error(error) => {
                self.captions = None;
                self.error = Some(error);
            }
        }
    }

    fn pump_captions(&mut self, ctx: &egui::Context) {
        let Some(capture) = &mut self.captions else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(100));
        if !self
            .meeting_chat
            .as_ref()
            .is_some_and(|chat| chat.id == capture.meeting)
        {
            capture.leave_meeting();
        }
        let Some(id) = capture.id else { return };
        if self.pending.is_some() || capture.checked.elapsed() < Duration::from_millis(220) {
            return;
        }
        if let Some(mic) = &capture.mic {
            while capture.buffer.len() < CAPTION_SAMPLES {
                match mic.next() {
                    Ok(Some(samples)) => capture.buffer.extend(samples),
                    Ok(None) => break,
                    Err(error) => {
                        self.error = Some(error.to_string());
                        capture.leave_meeting();
                        break;
                    }
                }
            }
        }
        let host = capture.host.clone();
        let operation = capture.next_request(id);
        capture.checked = Instant::now();
        self.run(Operation::Caption(host, operation));
        self.refresh_in_background = self.pending.is_some();
    }

    fn open_terminal(&mut self, host: String, task: DeviceTask) {
        if self
            .terminal
            .as_ref()
            .is_none_or(|terminal| !terminal.matches(&host, &task.key))
        {
            let connection = self
                .connection
                .take()
                .filter(|connection| connection.host == host);
            self.terminal = Some(LiveTerminal::new(
                self.store.clone(),
                host,
                task,
                connection,
                self.terminal.take(),
            ));
        }
        self.terminal_visible = true;
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        if self.drafts_changed.is_some() {
            self.checkpoint_drafts();
        }
    }
}

impl eframe::App for Phone {
    #[cfg(target_os = "android")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.keyboard
            .apply(&self.android, ctx, input, self.terminal_visible);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.pump_captions(ctx);
        if let Some(terminal) = &self.terminal
            && (self.terminal_visible || self.chat.is_some())
        {
            terminal.keep_view(self.terminal_visible);
        }
        #[cfg(target_os = "android")]
        let top = self.android.content_rect().top as f32 / ctx.pixels_per_point();
        #[cfg(target_os = "ios")]
        let top = 54.0_f32;
        let status = ctx.viewport_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("status-bar"),
        ))
        .rect_filled(
            egui::Rect::from_min_size(status.min, egui::vec2(status.width(), top.max(24.0))),
            0.0,
            egui::Color32::from_rgb(39, 40, 62),
        );
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(top.max(24.0));
            if let Some(terminal) = self.terminal.as_mut().filter(|_| self.terminal_visible) {
                #[cfg(target_os = "android")]
                let clipboard = clipboard::Clipboard(&self.android);
                #[cfg(target_os = "ios")]
                let clipboard = clipboard::Clipboard;
                match terminal.show(ui, clipboard) {
                    Some(ViewAction::Back) => {
                        terminal.keep_view(false);
                        self.terminal_visible = false;
                    }
                    Some(ViewAction::Reconnect) => {
                        let (host, task) = terminal.session();
                        self.open_terminal(host, task);
                    }
                    None => {}
                }
                return;
            }
            ui.heading("Togle Dev");
            if ACCOUNT.is_none() || PUBLIC.is_none() || RELAY.is_none() {
                ui.label("This build needs the Dev account and relay configuration.");
                return;
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if self.pending.is_some() && !self.refresh_in_background {
                ui.spinner();
            }
            let interactive = self.pending.is_none()
                || (self.refresh_in_background
                    && (self.chat.is_some() || self.meeting_chat.is_some()));
            ui.add_enabled_ui(interactive, |ui| {
                if self.account.is_none() {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.email)
                            .hint_text("Togle account email")
                            .char_limit(254),
                    );
                    if ui
                        .add_enabled(
                            !self.email.trim().is_empty(),
                            egui::Button::new("Send sign-in code"),
                        )
                        .clicked()
                    {
                        self.run(Operation::Code(self.email.trim().into()));
                    }
                    if self.code_sent {
                        ui.add(
                            egui::TextEdit::singleline(&mut *self.code)
                                .hint_text("Code from email")
                                .char_limit(12)
                                .password(true),
                        );
                        if ui
                            .add_enabled(!self.code.trim().is_empty(), egui::Button::new("Sign in"))
                            .clicked()
                        {
                            let code = std::mem::take(&mut self.code);
                            self.run(Operation::SignIn(self.email.trim().into(), code));
                        }
                    }
                } else if self.devices.is_empty() || self.replacing_group {
                    if self.membership_saved {
                        ui.heading("Pair with a replacement computer");
                        if !self.devices.is_empty() && ui.button("Back to devices").clicked() {
                            self.replacing_group = false;
                            self.invite.clear();
                        }
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("Name for this phone")
                            .char_limit(60),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut *self.invite)
                            .hint_text("Invitation from your computer")
                            .char_limit(1200)
                            .password(true),
                    );
                    if ui
                        .add_enabled(
                            !self.name.trim().is_empty() && !self.invite.trim().is_empty(),
                            egui::Button::new("Pair this phone"),
                        )
                        .clicked()
                    {
                        let invitation = std::mem::take(&mut self.invite);
                        self.run(Operation::Pair(
                            invitation,
                            self.name.clone(),
                            self.membership_saved,
                        ));
                    }
                } else if self.chat.is_some() {
                    self.show_chat(ui);
                } else if self.meeting_chat.is_some() {
                    self.show_meeting_chat(ui);
                } else {
                    ui.horizontal_wrapped(|ui| {
                        let before = self.active.clone();
                        egui::ComboBox::from_id_salt("phone-hosts")
                            .selected_text(
                                self.devices
                                    .iter()
                                    .find(|(id, _)| Some(id) == self.active.as_ref())
                                    .map_or("Choose a device", |(_, label)| label.as_str()),
                            )
                            .show_ui(ui, |ui| {
                                for (id, label) in &self.devices {
                                    ui.selectable_value(&mut self.active, Some(id.clone()), label);
                                }
                            });
                        if before != self.active {
                            self.tasks.clear();
                            self.project = None;
                            self.project_allowed = [false; 3];
                            self.new_session = false;
                            self.agent_setup = None;
                            self.agent_setup_allowed = false;
                            self.setup_form = AgentSetup::default();
                        }
                        if (before != self.active || ui.button("Refresh agents").clicked())
                            && let Some(host) = self.active.clone()
                        {
                            self.run(Operation::Sessions(host));
                        }
                        if self.agent_setup_allowed
                            && !self.new_session
                            && let Some(host) = self.active.clone()
                            && ui.button("New session").clicked()
                        {
                            self.project = None;
                            self.new_session = true;
                            self.run(Operation::Agent(host, DeviceAgentRequest::Inventory));
                        }
                        let current = self.project.as_ref().map(Project::page);
                        if (current.is_some() || self.new_session) && ui.button("Agents").clicked()
                        {
                            self.project = None;
                            self.new_session = false;
                        }
                        for (page, label) in ProjectPage::ALL {
                            if Some(page) != current
                                && self.project_allowed[page as usize]
                                && let Some(host) = self.active.clone()
                                && ui.button(label).clicked()
                            {
                                self.new_session = false;
                                self.run(Operation::Project(host, page));
                            }
                        }
                        ui.menu_button("Device group", |ui| {
                            if ui.button("Pair with replacement").clicked() {
                                self.replacing_group = true;
                                ui.close();
                            }
                        });
                    });
                    if self.new_session {
                        if let Some(setup) = &self.agent_setup
                            && let Some(request) = ui
                                .add_enabled_ui(self.pending.is_none(), |ui| {
                                    self.setup_form.show(ui, setup)
                                })
                                .inner
                            && let Some(host) = self.active.clone()
                        {
                            self.run(Operation::Agent(host, request));
                        }
                        return;
                    }
                    if let Some(project) = &self.project {
                        let request = project.show(ui, self.agent_setup_allowed);
                        if let Some(request) = request
                            && self.pending.is_none()
                            && let Some(host) = self.active.clone()
                        {
                            if let DeviceMeetingRequest::Open { meeting } = &request {
                                self.meeting_chat = Some(MeetingChat {
                                    id: *meeting,
                                    title: String::new(),
                                    messages: Vec::new(),
                                    draft: self
                                        .drafts
                                        .get(&(host.clone(), meeting_draft(*meeting)))
                                        .cloned()
                                        .unwrap_or_default(),
                                    ticket: None,
                                    checking: Instant::now(),
                                    captions: String::new(),
                                });
                            }
                            self.run(Operation::Meeting(host, request));
                            return;
                        }
                        let page = project.page();
                        let refresh = Duration::from_secs(5);
                        if self.pending.is_none()
                            && self
                                .project_check
                                .is_none_or(|last| last.elapsed() >= refresh)
                            && let Some(host) = self.active.clone()
                        {
                            self.run(Operation::Project(host, page));
                            self.refresh_in_background = self.pending.is_some();
                        }
                        ui.ctx().request_repaint_after(refresh);
                        return;
                    }
                    let mut selected = None;
                    let mut terminal = None;
                    egui::ScrollArea::vertical()
                        .id_salt("device-agents")
                        .show(ui, |ui| {
                            for task in &self.tasks {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add_enabled(task.can_read, egui::Button::new(&task.title))
                                        .clicked()
                                    {
                                        selected = Some(task.key.clone());
                                    }
                                    if task.remote_terminal && ui.button("Terminal").clicked() {
                                        terminal = Some(task.clone());
                                    }
                                });
                                ui.small(format!("{} · {}", task.folder, task.state));
                                ui.separator();
                            }
                        });
                    if let (Some(host), Some(task)) = (self.active.clone(), terminal) {
                        self.open_terminal(host, task);
                    } else if let (Some(host), Some(task)) = (self.active.clone(), selected) {
                        self.run(Operation::Chat(host, task));
                    }
                }
            });
        });
    }
}

fn execute(root: PathBuf, operation: Operation) -> Result<Update> {
    let origin = ACCOUNT.context("This build has no Dev account endpoint")?;
    let relay_url = RELAY.context("This build has no Dev relay endpoint")?;
    let account = Account::new(origin, PUBLIC.context("This build has no Dev account key")?)?;
    let relay = RelayEndpoint::parse(relay_url)?;
    let scope = format!("native-dev|{}|{relay_url}", origin.trim_end_matches('/'));
    let vault = Vault::new(root.clone());
    let data = vault.read(Record::Account)?;
    let mut session = data
        .as_ref()
        .map(|data| account.restore(data))
        .transpose()?;
    match operation {
        Operation::Code(email) => {
            account.send_code(&email)?;
            return Ok(Update::CodeSent);
        }
        Operation::SignIn(email, code) => {
            let verified = account.verify(&email, code.trim(), now()?)?;
            vault.save(Record::Account, &verified.store_payload()?)?;
            session = Some(verified);
        }
        Operation::Pair(invitation, name, replace) => {
            let previous = vault.read(Record::Membership)?;
            ensure!(
                replace == previous.is_some(),
                if previous.is_some() {
                    "Use a replacement invitation for this phone's saved group"
                } else {
                    "This phone does not have an existing device group"
                }
            );
            let mut signed_in = session
                .take()
                .context("Sign in with the account that invited this phone")?;
            if signed_in.access(now()?).is_none() {
                signed_in = account
                    .refresh(&signed_in, now()?)?
                    .context("Sign in to Togle again")?;
                vault.save(Record::Account, &signed_in.store_payload()?)?;
            }
            let identity = Identity::generate()?;
            let invitation = Invitation::parse(&invitation)?;
            let access = signed_in
                .access(now()?)
                .context("The Togle sign-in expired")?;
            let mut room =
                relay.enter_invitation(&identity, &invitation, DeviceKind::Phone, access)?;
            let mut exchange = JoinExchange::new(
                invitation,
                room.session(),
                &identity,
                DeviceKind::Phone,
                &name,
                None,
            )?;
            loop {
                match exchange.receive(&room.receive()?, &identity, now()?)? {
                    JoinProgress::Reply(frame) => room.say(&frame)?,
                    JoinProgress::Joined(joined) => {
                        ensure!(
                            joined.relay_pass.account_id() == signed_in.user(),
                            "The invitation belongs to a different Togle account"
                        );
                        if let Some(previous) = &previous {
                            joined.verify_saved_replacement(previous, &scope, &relay, now()?)?;
                        }
                        vault.save(
                            Record::Membership,
                            &joined.store_payload(&identity, &scope, now()?)?,
                        )?;
                        room.say(&joined.acknowledgement)?;
                        break;
                    }
                }
            }
            session = Some(signed_in);
        }
        Operation::Sessions(_)
        | Operation::Project(..)
        | Operation::Agent(..)
        | Operation::Meeting(..)
        | Operation::Chat(..)
        | Operation::EarlierChat(..)
        | Operation::Act(..) => {
            unreachable!("Device connection operation")
        }
        Operation::Status => {}
        Operation::Caption(..) => unreachable!("Device caption operation"),
    }
    let mut drafts = None;
    let membership = vault.read(Record::Membership)?;
    let devices = if let Some(data) = &membership {
        let time = now()?;
        if let Ok((identity, joined)) = JoinedDevice::restore(data, &scope, time)
            && let Some(account) = session
                .as_ref()
                .filter(|account| account.user() == joined.relay_pass.account_id())
        {
            let draft_scope = [
                account.user().into(),
                joined.roster.owner().device.clone(),
                identity.public_keys().device,
            ];
            drafts = Some(
                vault
                    .read(Record::Drafts)?
                    .and_then(|data| serde_json::from_str::<Drafts>(&data).ok())
                    .filter(|drafts| drafts.scope == draft_scope)
                    .unwrap_or(Drafts {
                        scope: draft_scope,
                        drafts: Vec::new(),
                    }),
            );
            joined
                .roster
                .devices(time)
                .filter(|pass| matches!(pass.role, DeviceKind::Computer | DeviceKind::Server))
                .map(|pass| (pass.keys.device.clone(), pass.name.clone()))
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    Ok(Update::Status {
        account: session.map(|session| session.email().into()),
        devices,
        drafts,
        membership_saved: membership.is_some(),
    })
}

fn remote_operation(reader: &mut DeviceReader, operation: Operation) -> Result<Update> {
    match operation {
        Operation::Sessions(_) => Ok(Update::Sessions(reader.tasks()?)),
        Operation::Project(_, page) => Ok(Update::Project(match page {
            ProjectPage::Tasks => Project::Tasks(reader.project_tasks()?),
            ProjectPage::Inbox => Project::Inbox(reader.project_inbox()?),
            ProjectPage::Meetings => Project::Meetings(reader.project_calendar()?),
        })),
        Operation::Agent(_, operation) => {
            let response = reader.agent_setup(serde_json::to_value(operation)?)?;
            Ok(Update::Agent(serde_json::from_value(response)?))
        }
        Operation::Meeting(_, operation) => {
            let response = reader.meeting_chat(serde_json::to_value(&operation)?)?;
            Ok(Update::Meeting(
                serde_json::from_value(response)?,
                operation,
            ))
        }
        Operation::Caption(_, operation) => {
            let resumed = matches!(
                &operation,
                DeviceCaptionRequest::Pause { paused: false, .. }
            );
            let response = reader.meeting_captions(serde_json::to_value(operation)?)?;
            Ok(Update::Caption(serde_json::from_value(response)?, resumed))
        }
        Operation::Chat(_, task) => Ok(Update::Chat(reader.chat(&task)?)),
        Operation::EarlierChat(_, task, cursor) => {
            Ok(Update::EarlierChat(reader.earlier_chat(&task, &cursor)?))
        }
        Operation::Act(_, task, action) => {
            let clear_draft = matches!(action, DeviceAction::Send(_));
            reader.act(&task, action)?;
            Ok(Update::Committed { task, clear_draft })
        }
        _ => unreachable!("Expected a paired device action"),
    }
}

fn phone_user_message(ui: &mut egui::Ui, text: &str, delivered: bool) -> egui::Rect {
    egui::Frame::new()
        .fill(ui.visuals().selection.bg_fill.gamma_multiply(0.38))
        .inner_margin(8)
        .corner_radius(6)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.small("You");
                if delivered {
                    togle_native_terminal::canvas::draw_receipt(ui, true);
                }
            });
            ui.label(text);
        })
        .response
        .rect
}

fn meeting_draft(id: u64) -> String {
    format!("meeting:{id}")
}

fn show_project(ui: &mut egui::Ui, project: &ProjectTasks) {
    egui::ScrollArea::vertical()
        .id_salt("paired-project-tasks")
        .show(ui, |ui| {
            ui.heading("Tasks");
            if project.tasks.is_empty() {
                ui.label("No linked tasks in this project.");
            }
            for task in project.tasks.iter().filter(|task| !task.done) {
                ui.label(&task.title);
            }
            if project.tasks.iter().any(|task| task.done) {
                ui.collapsing("Done", |ui| {
                    for task in project.tasks.iter().filter(|task| task.done) {
                        ui.label(egui::RichText::new(&task.title).strikethrough());
                    }
                });
            }
            if !project.scheduled.is_empty() {
                ui.separator();
                ui.heading("Scheduled");
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |t| t.as_secs() as i64);
                for job in &project.scheduled {
                    ui.label(&job.title);
                    if job.enabled
                        && let Some(next) = job.next
                    {
                        let minutes = next.saturating_sub(now).max(0) / 60;
                        let when = match minutes {
                            0 => "Due now".to_owned(),
                            1..=59 => format!("In {minutes} min"),
                            60..=1439 => format!("In {} h", minutes / 60),
                            _ => format!("In {} days", minutes / 1440),
                        };
                        ui.weak(when);
                    } else if let Some(state) = &job.state {
                        ui.weak(state);
                    } else {
                        ui.weak("Paused");
                    }
                }
            }
        });
}

fn connect_device(root: PathBuf, peer: String) -> Result<DeviceReader> {
    let origin = ACCOUNT.context("This build has no Dev account endpoint")?;
    let relay_url = RELAY.context("This build has no Dev relay endpoint")?;
    let account = Account::new(origin, PUBLIC.context("This build has no Dev account key")?)?;
    let relay = RelayEndpoint::parse(relay_url)?;
    let scope = format!("native-dev|{}|{relay_url}", origin.trim_end_matches('/'));
    let vault = Vault::new(root.clone());
    let data = vault
        .read(Record::Account)?
        .context("Sign in to Togle first")?;
    let mut signed_in = account.restore(&data)?;
    let data = vault
        .read(Record::Membership)?
        .context("Pair this phone first")?;
    let at = now()?;
    let (identity, joined) = JoinedDevice::restore(&data, &scope, at)?;
    if signed_in.access(at).is_none() {
        signed_in = account
            .refresh(&signed_in, at)?
            .context("Sign in to Togle again")?;
        vault.save(Record::Account, &signed_in.store_payload()?)?;
    }
    ensure!(
        signed_in.user() == joined.relay_pass.account_id(),
        "Sign in with the account that paired this phone"
    );
    let access = signed_in.access(at).context("The Togle sign-in expired")?;
    DeviceReader::connect(
        &relay,
        identity,
        joined,
        peer,
        access,
        move |identity, joined, at| {
            let payload = joined
                .store_payload(identity, &scope, at)
                .unwrap_or_else(|_| Zeroizing::new("pairing-refresh-required".into()));
            Vault::new(root.clone()).save(Record::Membership, &payload)
        },
    )
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("TogleNative")
            .with_max_level(log::LevelFilter::Info),
    );
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        android_app: Some(app.clone()),
        ..Default::default()
    };
    if let Err(error) = eframe::run_native(
        "Togle Native Dev",
        options,
        Box::new(move |context| {
            context.egui_ctx.set_theme(egui::Theme::Light);
            togle_native_terminal::theme::apply(&context.egui_ctx);
            Ok(Box::new(Phone::new(app)?))
        }),
    ) {
        log::error!("Could not open the native workspace: {error}");
    }
}

fn phone_name() -> &'static str {
    if cfg!(target_os = "ios") {
        "iPhone"
    } else {
        "Android"
    }
}
