#[path = "phone/attachment.rs"]
mod attachment;
mod clipboard;
#[path = "phone/geni.rs"]
mod geni;
#[path = "live_terminal.rs"]
mod live_terminal;
#[path = "phone/navigation.rs"]
mod navigation;
#[cfg(all(target_os = "ios", target_abi = "sim"))]
#[path = "fixtures/ios_dev_workspace.rs"]
mod ios_dev_workspace;
#[path = "phone/onboarding.rs"]
mod onboarding;
#[path = "phone/picture.rs"]
mod picture;
#[path = "phone/tasks.rs"]
mod task_list;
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
    Account, DeviceAction, DeviceChat, DeviceKind, DevicePrompt, DeviceReader, DeviceReplyState,
    DeviceTask, DeviceTasks, Identity, Invitation, JoinExchange, JoinProgress, JoinedDevice,
    ProjectEvent, ProjectInboxItem, ProjectTasks, RelayEndpoint,
};
use togle_native_reach::{PictureReply, PictureSubmission};
use togle_native_terminal::agent_setup::{
    AgentSetup, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup,
};
use togle_session::DeviceMeetingResult;
use vault::{Record, Vault};
#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;
use zeroize::Zeroizing;

const ACCOUNT: Option<&str> = option_env!("TOGLE_NATIVE_ACCOUNT_URL");
const PUBLIC: Option<&str> = option_env!("TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY");
const RELAY: Option<&str> = option_env!("TOGLE_NATIVE_RELAY_URL");
const DRAFT_LIMIT: usize = 32;
// Expo Beta pins both services in mobile/scripts/configure.mjs.
const EXPO_BETA_SCOPE: &str =
    "native-beta|https://ipqnsfzjepjhdbbpwjfu.supabase.co|wss://togle-courier.togle.app/v1";

fn device_channel() -> &'static str {
    #[cfg(target_os = "android")]
    let channel = option_env!("TOGLE_NATIVE_ANDROID_RELEASE_CHANNEL");
    #[cfg(target_os = "ios")]
    let channel = option_env!("TOGLE_NATIVE_IOS_RELEASE_CHANNEL");
    match channel {
        Some("beta") => "beta",
        Some("production") => "production",
        _ => "dev",
    }
}

fn workspace_name() -> &'static str {
    match device_channel() {
        "beta" => "Togle Beta",
        "production" => "Togle",
        _ => "Togle Dev",
    }
}

pub(super) fn window_name() -> &'static str {
    if device_channel() == "dev" {
        "Togle Native Dev"
    } else {
        workspace_name()
    }
}

fn device_scope(origin: &str, relay: &str) -> String {
    format!(
        "native-{}|{}|{relay}",
        device_channel(),
        origin.trim_end_matches('/')
    )
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Drafts {
    scope: [String; 3],
    drafts: Vec<(String, String, String)>,
    #[serde(default)]
    outgoing: Vec<OutgoingReply>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct OutgoingReply {
    host: String,
    task: String,
    id: String,
    text: String,
    acknowledged: bool,
}

impl OutgoingReply {
    fn belongs_to(&self, host: &str, task: &str) -> bool {
        self.host == host && self.task == task
    }
}

enum Operation {
    Status,
    Code(String),
    SignIn(String, Zeroizing<String>),
    SignOut,
    Pair(Zeroizing<String>, String, bool),
    Sessions(String),
    Project(String, ProjectPage),
    Agent(String, DeviceAgentRequest),
    PrepareMeeting(String, u64),
    GeniDiscover(Vec<String>),
    Geni(String, togle_session::DeviceGeniRequest),
    Chat(String, String),
    EarlierChat(String, String, String),
    Picture(picture::Request),
    SendPicture(attachment::Submission),
    Act(String, String, DeviceAction),
    Resume(String, ResumeView),
}

impl Operation {
    fn target(&self) -> Option<&str> {
        match self {
            Self::Sessions(host)
            | Self::Project(host, _)
            | Self::Agent(host, _)
            | Self::PrepareMeeting(host, _)
            | Self::Geni(host, _)
            | Self::Chat(host, _)
            | Self::EarlierChat(host, _, _)
            | Self::Act(host, _, _)
            | Self::Resume(host, _) => Some(host),
            Self::Picture(request) => Some(&request.host),
            Self::SendPicture(request) => Some(&request.attempt.host),
            _ => None,
        }
    }
}

enum Update {
    Status {
        account: Option<String>,
        personal_tasks: Option<task_list::PersonalTasks>,
        devices: Vec<(String, String)>,
        computers: Vec<(String, String)>,
        drafts: Option<Drafts>,
        picture_drafts: Option<attachment::Drafts>,
        membership_saved: bool,
        recovery_failed: bool,
    },
    CodeSent,
    Sessions(DeviceTasks),
    Project(Project),
    Agent(DeviceAgentResult),
    MeetingPreparation(DeviceMeetingResult),
    GeniDiscovery(Vec<(String, togle_session::DeviceGeniResult)>),
    Geni(
        String,
        togle_session::DeviceGeniRequest,
        togle_session::DeviceGeniResult,
    ),
    Chat(DeviceChat),
    EarlierChat(DeviceChat),
    Picture(picture::Request, Option<egui::ColorImage>),
    PictureSent(attachment::Attempt, PictureSubmission),
    Committed {
        host: String,
        task: String,
        reply: Option<String>,
    },
    Resumed {
        sessions: DeviceTasks,
        view: Option<ResumedView>,
        terminal: Option<(DeviceTask, Option<String>)>,
    },
}

#[derive(Clone)]
enum ResumeView {
    Home,
    Agents,
    Project(ProjectPage),
    Chat(String),
    Terminal {
        task: String,
        pane: Option<String>,
        return_to_chat: bool,
    },
}

enum ResumedView {
    Project(Project),
    Chat(DeviceChat),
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
    fn local_tasks() -> Self {
        Self::Tasks(ProjectTasks {
            tasks: Vec::new(),
            scheduled: Vec::new(),
        })
    }

    fn page(&self) -> ProjectPage {
        match self {
            Self::Tasks(_) => ProjectPage::Tasks,
            Self::Inbox(_) => ProjectPage::Inbox,
            Self::Meetings(_) => ProjectPage::Meetings,
        }
    }

    fn show(&self, ui: &mut egui::Ui, can_prepare: bool) -> Option<u64> {
        let mut selected = None;
        match self {
            Self::Tasks(_) => {}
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
                                        selected = Some(preparation.meeting);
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
    #[cfg(target_os = "ios")]
    _activity_observer: crate::foreground::Observer,
    foreground_generation: u32,
    resume_view: Option<ResumeView>,
    store: PathBuf,
    pending: Option<Receiver<Answer>>,
    refresh_in_background: bool,
    last_chat_check: Option<Instant>,
    connection: Option<Box<Connection>>,
    account: Option<String>,
    personal_tasks: Option<task_list::PersonalTasks>,
    devices: Vec<(String, String)>,
    active: Option<String>,
    tasks: Vec<DeviceTask>,
    project_allowed: [bool; 3],
    project: Option<Project>,
    navigation: Option<navigation::Navigation>,
    geni: geni::Panel,
    geni_generation: Option<u32>,
    view_request: Option<ResumeView>,
    checking_agent_setup: bool,
    project_check: Option<Instant>,
    agent_setup_allowed: bool,
    new_session: bool,
    agent_setup: Option<DeviceAgentSetup>,
    setup_form: AgentSetup,
    chat: Option<DeviceChat>,
    earlier_chat: Option<DeviceChat>,
    picture: Option<picture::Viewer>,
    picture_drafts: Option<attachment::Drafts>,
    picker: Option<attachment::Picker>,
    picture_upload: Option<attachment::Attempt>,
    drafts: BTreeMap<(String, String), String>,
    drafts_scope: Option<[String; 3]>,
    outgoing: Vec<OutgoingReply>,
    drafts_changed: Option<Instant>,
    needs_refresh: bool,
    terminal: Option<LiveTerminal>,
    terminal_visible: bool,
    onboarding: onboarding::Forms,
    account_open: bool,
    signing_out: bool,
    replacing_group: bool,
    membership_saved: bool,
    error: Option<String>,
}

impl Phone {
    #[cfg(target_os = "android")]
    fn new(android: AndroidApp) -> Result<Self> {
        let store = android
            .internal_data_path()
            .context("Android did not provide app storage")?
            .join(if device_channel() == "dev" {
                "devices"
            } else {
                "native-devices"
            });
        Ok(Self::restore(store, android))
    }

    #[cfg(target_os = "ios")]
    pub fn new() -> Result<Self> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute())
            .context("App storage is unavailable")?;
        let folder = if device_channel() == "dev" {
            "Togle Native Dev"
        } else {
            workspace_name()
        };
        let store = home
            .join("Library/Application Support")
            .join(folder)
            .join("Devices");
        #[cfg(target_abi = "sim")]
        ios_dev_workspace::seed(&store)?;
        let observer = crate::foreground::Observer::new()?;
        Ok(Self::restore(store, observer))
    }

    fn restore(
        store: PathBuf,
        #[cfg(target_os = "android")] android: AndroidApp,
        #[cfg(target_os = "ios")] activity_observer: crate::foreground::Observer,
    ) -> Self {
        let mut app = Self {
            #[cfg(target_os = "android")]
            android,
            #[cfg(target_os = "android")]
            keyboard: Default::default(),
            #[cfg(target_os = "ios")]
            _activity_observer: activity_observer,
            foreground_generation: crate::foreground::generation(),
            resume_view: None,
            store,
            pending: None,
            refresh_in_background: false,
            last_chat_check: None,
            connection: None,
            account: None,
            personal_tasks: None,
            devices: Vec::new(),
            active: None,
            tasks: Vec::new(),
            project_allowed: [false; 3],
            project: None,
            navigation: None,
            geni: geni::Panel::default(),
            geni_generation: None,
            view_request: None,
            checking_agent_setup: false,
            project_check: None,
            agent_setup_allowed: false,
            new_session: false,
            agent_setup: None,
            setup_form: AgentSetup::default(),
            chat: None,
            earlier_chat: None,
            picture: None,
            picture_drafts: None,
            picker: None,
            picture_upload: None,
            drafts: BTreeMap::new(),
            drafts_scope: None,
            outgoing: Vec::new(),
            drafts_changed: None,
            needs_refresh: false,
            terminal: None,
            terminal_visible: false,
            onboarding: onboarding::Forms::new(phone_name()),
            account_open: false,
            signing_out: false,
            replacing_group: false,
            membership_saved: false,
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
        let first_use = match &operation {
            Operation::Status => Some(onboarding::Request::Restore),
            Operation::Code(_) => Some(onboarding::Request::EmailCode),
            Operation::SignIn(..) => Some(onboarding::Request::VerifyCode),
            Operation::Pair(..) => Some(onboarding::Request::Pair),
            _ => None,
        };
        let view_request = match &operation {
            Operation::Project(_, page) => Some(ResumeView::Project(*page)),
            Operation::PrepareMeeting(..) => Some(ResumeView::Project(ProjectPage::Meetings)),
            Operation::Chat(_, task)
            | Operation::EarlierChat(_, task, _)
            | Operation::Act(_, task, _) => Some(ResumeView::Chat(task.clone())),
            Operation::SendPicture(request) => Some(ResumeView::Chat(request.attempt.task.clone())),
            Operation::Resume(_, view) => Some(view.clone()),
            _ => None,
        };
        let checking_agent_setup = matches!(&operation, Operation::Agent(..));
        let signing_out = matches!(&operation, Operation::SignOut);
        let (tx, rx) = sync_channel(1);
        let related = match &operation {
            Operation::Chat(host, task)
            | Operation::EarlierChat(host, task, _)
            | Operation::Act(host, task, _) => self
                .terminal
                .as_ref()
                .filter(|terminal| terminal.matches(host, task)),
            Operation::Picture(request) => self
                .terminal
                .as_ref()
                .filter(|terminal| terminal.matches(&request.host, &request.task)),
            Operation::SendPicture(request) => self
                .terminal
                .as_ref()
                .filter(|terminal| terminal.matches(&request.attempt.host, &request.attempt.task)),
            _ => None,
        };
        let operation = if let Some(terminal) = related {
            match terminal.query(operation, tx.clone()) {
                None => {
                    self.pending = Some(rx);
                    self.view_request = view_request;
                    self.error = None;
                    return;
                }
                Some(operation) => operation,
            }
        } else {
            operation
        };
        let resume_terminal = matches!(
            &operation,
            Operation::Resume(_, ResumeView::Terminal { .. })
        )
        .then(crate::foreground::generation);
        self.terminal_visible = false;
        let terminal = self.terminal.take();
        let connection = self
            .connection
            .take()
            .filter(|connection| operation.target() == Some(&connection.host));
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
                            None => {
                                let reader = if let Some(generation) = resume_terminal {
                                    reconnect_device(root, &host, generation)?
                                } else {
                                    connect_device(root, host.clone())?
                                };
                                Box::new(Connection { reader, host })
                            }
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
            if let Some(request) = first_use {
                self.onboarding.started(request);
            }
            self.checking_agent_setup = checking_agent_setup;
            self.signing_out = signing_out;
            self.view_request = view_request;
            self.error = None;
        } else {
            self.error = Some("Could not start the device request".into());
        }
    }

    fn observe_foreground(&mut self, ctx: &egui::Context) -> bool {
        let generation = crate::foreground::generation();
        if generation != self.foreground_generation {
            self.foreground_generation = generation;
            self.geni.suspend();
            self.picture = None;
            if self.active.is_some() {
                if self.resume_view.is_none() && !self.geni.open {
                    self.resume_view = Some(
                        self.terminal
                            .as_ref()
                            .filter(|_| self.terminal_visible)
                            .map(|terminal| {
                                let (_, task) = terminal.session();
                                ResumeView::Terminal {
                                    return_to_chat: self
                                        .chat
                                        .as_ref()
                                        .is_some_and(|chat| chat.task == task.key),
                                    task: task.key,
                                    pane: terminal.selected_pane(),
                                }
                            })
                            .or_else(|| self.view_request.clone())
                            .or_else(|| {
                                self.chat
                                    .as_ref()
                                    .map(|chat| ResumeView::Chat(chat.task.clone()))
                            })
                            .or_else(|| {
                                self.project
                                    .as_ref()
                                    .map(|project| ResumeView::Project(project.page()))
                            })
                            .unwrap_or(ResumeView::Agents),
                    );
                }
                if self.terminal_visible {
                    self.terminal_visible = false;
                    ctx.memory_mut(|memory| {
                        if let Some(focused) = memory.focused() {
                            memory.surrender_focus(focused);
                        }
                    });
                }
                if self.drafts_changed.is_some() {
                    self.checkpoint_drafts();
                }
                self.chat = None;
                self.earlier_chat = None;
                self.project = None;
                self.tasks.clear();
                self.project_allowed = [false; 3];
                self.agent_setup_allowed = false;
            }
        }
        generation.is_multiple_of(2)
    }

    fn run_geni(&mut self, command: geni::Command) {
        if self.pending.is_some() {
            return;
        }
        self.run(match command {
            geni::Command::Discover(hosts) => Operation::GeniDiscover(hosts),
            geni::Command::Request(host, request) => Operation::Geni(host, request),
        });
        if self.pending.is_some() {
            self.geni_generation = Some(self.foreground_generation);
            self.geni.requesting = true;
        } else {
            self.geni.failed();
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
        self.signing_out = false;
        if let Some(generation) = self.geni_generation.take() {
            self.geni.requesting = false;
            if generation != self.foreground_generation {
                return;
            }
            if result.is_err() {
                self.geni.failed();
                return;
            }
        }
        self.onboarding.finished(result.is_err());
        let view_request = self.view_request.take();
        let checking_agent_setup = std::mem::take(&mut self.checking_agent_setup);
        let background = std::mem::take(&mut self.refresh_in_background);
        let update = match result {
            Ok((update, connection)) => {
                self.connection = connection;
                update
            }
            Err(error) => {
                self.picture = None;
                if let Some(attempt) = self.picture_upload.take() {
                    let sent = attempt
                        .committing
                        .load(std::sync::atomic::Ordering::Acquire);
                    let outcome = if sent {
                        PictureSubmission::Unconfirmed
                    } else {
                        PictureSubmission::Rejected(error.to_string())
                    };
                    self.apply_picture_submission(attempt, outcome);
                }
                if self.resume_view.is_some() {
                    return;
                }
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
                    self.terminal_visible = false;
                    if let Some(terminal) = self.terminal.take() {
                        terminal.keep_view(false);
                    }
                    return;
                }
                if checking_agent_setup {
                    self.setup_form.clear_sign_in();
                }
                if let Some(ResumeView::Project(page)) = view_request {
                    if page == ProjectPage::Tasks {
                        log::info!("Paired project Tasks unavailable");
                    }
                    self.project_allowed[page as usize] = false;
                    if self
                        .project
                        .as_ref()
                        .is_some_and(|project| project.page() == page)
                    {
                        self.project = (page == ProjectPage::Tasks).then(Project::local_tasks);
                        if background {
                            self.error = None;
                        }
                    }
                }
                return;
            }
        };
        if self.resume_view.is_some()
            && matches!(
                update,
                Update::Sessions(_)
                    | Update::Project(_)
                    | Update::Chat(_)
                    | Update::EarlierChat(_)
                    | Update::Resumed { .. }
            )
        {
            // An in-flight refresh may have read the previous grant before the
            // app went away. It cannot restore the view.
            return;
        }
        match update {
            Update::Status {
                account,
                personal_tasks,
                devices,
                computers,
                drafts,
                picture_drafts,
                membership_saved,
                recovery_failed,
            } => {
                #[cfg(target_os = "android")]
                log::info!("Native workspace loaded");
                #[cfg(target_os = "ios")]
                eprintln!("Native workspace loaded");
                self.drafts.clear();
                self.outgoing.clear();
                self.drafts_scope = drafts.map(|drafts| {
                    for (host, task, text) in drafts.drafts.into_iter().take(DRAFT_LIMIT) {
                        if text.len() <= 4000
                            && (1..=200).contains(&task.len())
                            && devices.iter().any(|(id, _)| *id == host)
                        {
                            self.drafts.insert((host, task), text);
                        }
                    }
                    self.outgoing = drafts
                        .outgoing
                        .into_iter()
                        .take(DRAFT_LIMIT)
                        .filter(|reply| {
                            !reply.text.trim().is_empty()
                                && reply.text.len() <= 4000
                                && reply.id.len() == 24
                                && reply.id.bytes().all(|byte| byte.is_ascii_hexdigit())
                                && devices.iter().any(|(id, _)| *id == reply.host)
                        })
                        .collect();
                    drafts.scope
                });
                self.account = account;
                self.personal_tasks = personal_tasks;
                if self.account.is_some() {
                    self.onboarding.signed_in();
                } else {
                    self.account_open = false;
                    self.chat = None;
                    self.picture = None;
                    self.resume_view = None;
                    self.geni.open = false;
                }
                self.picture_drafts = picture_drafts;
                self.geni.configure(
                    &Vault::new(self.store.clone()),
                    self.drafts_scope.as_ref(),
                    computers,
                );
                self.devices = devices;
                if !self.devices.is_empty() {
                    self.onboarding.paired();
                }
                self.earlier_chat = None;
                self.replacing_group = false;
                self.membership_saved = membership_saved;
                if recovery_failed {
                    self.error = Some(
                        "Could not restore the saved Beta pairing. Pair this phone again.".into(),
                    );
                }
                if self
                    .active
                    .as_ref()
                    .is_none_or(|active| !self.devices.iter().any(|(id, _)| active == id))
                {
                    let home = self.active.is_none();
                    self.active = self.devices.first().map(|(id, _)| id.clone());
                    self.resume_view = self.active.as_ref().map(|_| {
                        if home {
                            ResumeView::Home
                        } else {
                            ResumeView::Agents
                        }
                    });
                    self.tasks.clear();
                    self.project = None;
                    self.project_allowed = [false; 3];
                    self.new_session = false;
                    self.agent_setup_allowed = false;
                    self.agent_setup = None;
                    self.setup_form = AgentSetup::default();
                }
                #[cfg(all(target_os = "ios", target_abi = "sim"))]
                ios_dev_workspace::ready(self);
            }
            Update::CodeSent => self.onboarding.code_sent(),
            Update::GeniDiscovery(results) => self
                .geni
                .discovered(&Vault::new(self.store.clone()), results),
            Update::Geni(host, request, reply) => self.geni.received(host, request, reply),
            Update::Sessions(report) => self.apply_sessions(report),
            Update::Project(project) => {
                if project.page() == ProjectPage::Tasks {
                    log::info!("Paired project Tasks loaded");
                } else if project.page() == ProjectPage::Meetings {
                    log::info!("Paired project Meetings loaded");
                }
                self.project = Some(project);
                self.project_check = Some(Instant::now());
            }
            Update::MeetingPreparation(result) => match result {
                DeviceMeetingResult::Preparing => self.project_check = None,
                DeviceMeetingResult::Unavailable => {
                    self.error =
                        Some("This device cannot use the meeting’s preparation sources.".into());
                }
                DeviceMeetingResult::Error(error) => self.error = Some(error),
            },
            Update::Agent(result) => match result {
                DeviceAgentResult::Setup(setup) => {
                    log::info!("Paired agent setup loaded");
                    self.agent_setup = Some(setup);
                    self.setup_form.inventory_received();
                }
                DeviceAgentResult::Started(_) => {
                    self.new_session = false;
                    if self.resume_view.is_none()
                        && let Some(host) = self.active.clone()
                    {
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
                    self.reconcile_outgoing(&chat);
                    self.reconcile_picture(&chat);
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
                    if !background {
                        log::info!("Paired Chat loaded");
                    }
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
            Update::Picture(request, image) => {
                if let Some(viewer) = &mut self.picture {
                    viewer.load(ctx, &request, image);
                }
            }
            Update::PictureSent(attempt, outcome) => {
                self.picture_upload = None;
                self.apply_picture_submission(attempt, outcome);
                self.last_chat_check = None;
            }
            Update::Committed { host, task, reply } => {
                let open = self.active.as_deref() == Some(&host)
                    && self.chat.as_ref().is_some_and(|chat| chat.task == task);
                if let Some(id) = reply
                    && let Some(index) = self
                        .outgoing
                        .iter()
                        .position(|local| local.belongs_to(&host, &task) && local.id == id)
                {
                    if open
                        && self
                            .chat
                            .as_ref()
                            .is_some_and(|chat| chat.receipts.is_none())
                    {
                        self.outgoing.remove(index);
                    } else {
                        self.outgoing[index].acknowledged = true;
                    }
                    self.checkpoint_drafts();
                }
                if open && self.resume_view.is_none() {
                    self.run(Operation::Chat(host, task));
                }
            }
            Update::Resumed {
                sessions,
                view,
                terminal,
            } => {
                self.apply_sessions(sessions);
                if matches!(view_request, Some(ResumeView::Home)) {
                    self.open_phone_tasks();
                    return;
                }
                let checked = match view {
                    Some(ResumedView::Project(project)) => {
                        let label = ProjectPage::ALL[project.page() as usize].1;
                        self.project = Some(project);
                        self.project_check = Some(Instant::now());
                        label
                    }
                    Some(ResumedView::Chat(chat)) => {
                        let read_only = chat.can_send == Some(false)
                            && chat.pending.as_ref().is_some_and(Vec::is_empty)
                            && !chat.history_allowed;
                        self.reconcile_outgoing(&chat);
                        self.reconcile_picture(&chat);
                        self.chat = Some(chat);
                        self.last_chat_check = Some(Instant::now());
                        self.needs_refresh = false;
                        if read_only { "read-only Chat" } else { "Chat" }
                    }
                    None => "Agents",
                };
                let checked = if terminal.is_some() {
                    "Terminal"
                } else {
                    checked
                };
                log::info!("Paired view checked after returning: {checked}");
                if let Some((task, pane)) = terminal
                    && let Some(host) = self.active.clone()
                {
                    self.open_terminal(host, task, pane);
                }
            }
        }
    }

    fn apply_sessions(&mut self, report: DeviceTasks) {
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
        if let Some(project) = &self.project
            && !self.project_allowed[project.page() as usize]
        {
            self.project = (project.page() == ProjectPage::Tasks).then(Project::local_tasks);
        }
    }

    fn open_phone_tasks(&mut self) {
        self.project = Some(Project::local_tasks());
        self.project_check = None;
        self.new_session = false;
        if self.project_allowed[ProjectPage::Tasks as usize]
            && let Some(host) = self.active.clone()
        {
            self.run(Operation::Project(host, ProjectPage::Tasks));
        }
    }

    fn show_phone_tasks(&mut self, ui: &mut egui::Ui) {
        let report = match &self.project {
            Some(Project::Tasks(report)) if self.project_allowed[ProjectPage::Tasks as usize] => {
                Some(report)
            }
            _ => None,
        };
        if self.active.is_none() && ui.link("Connect this phone").clicked() {
            self.project = None;
            return;
        }
        let vault = Vault::new(self.store.clone());
        let active = self.active.as_deref();
        let sessions = &self.tasks;
        let can_open = |link: &task_list::SessionLink| {
            active == Some(link.host.as_str())
                && sessions
                    .iter()
                    .any(|row| row.key == link.session && row.can_read)
        };
        let navigation =
            task_list::show(ui, report, self.personal_tasks.as_mut(), can_open, |data| {
                vault.save(Record::PersonalTasks, data).is_ok()
            });
        match navigation {
            Some(task_list::Navigation::Retry) => {
                if let Some(tasks) = &mut self.personal_tasks {
                    restore_personal_tasks(&vault, tasks);
                }
            }
            Some(task_list::Navigation::OpenSession(link))
                if self.pending.is_none() && can_open(&link) =>
            {
                self.run(Operation::Chat(link.host, link.session));
                return;
            }
            _ => {}
        }
        let refresh = Duration::from_secs(5);
        if self.project_allowed[ProjectPage::Tasks as usize] {
            if self.pending.is_none()
                && self
                    .project_check
                    .is_none_or(|last| last.elapsed() >= refresh)
                && let Some(host) = self.active.clone()
            {
                self.run(Operation::Project(host, ProjectPage::Tasks));
                self.refresh_in_background = self.pending.is_some();
            }
            ui.ctx().request_repaint_after(refresh);
        }
    }

    fn checkpoint_drafts(&mut self) -> bool {
        self.drafts_changed = None;
        let Some(scope) = self.drafts_scope.clone() else {
            return false;
        };
        let drafts = self
            .drafts
            .iter()
            .filter(|(_, text)| !text.is_empty())
            .map(|((host, task), text)| (host.clone(), task.clone(), text.clone()))
            .take(DRAFT_LIMIT)
            .collect();
        let result = serde_json::to_string(&Drafts {
            scope,
            drafts,
            outgoing: self.outgoing.clone(),
        })
        .map(Zeroizing::new)
        .map_err(anyhow::Error::from)
        .and_then(|data| Vault::new(self.store.clone()).save(Record::Drafts, &data));
        if result.is_err() {
            self.error =
                Some("The draft is available here, but could not be saved on this phone.".into());
        }
        result.is_ok()
    }

    fn reconcile_outgoing(&mut self, chat: &DeviceChat) {
        let (Some(host), Some(receipts)) = (&self.active, &chat.receipts) else {
            return;
        };
        let previous = self.outgoing.len();
        let mut changed = false;
        self.outgoing.retain_mut(|local| {
            if !local.belongs_to(host, &chat.task) {
                return true;
            }
            let receipt = receipts.iter().find(|receipt| receipt.id == local.id);
            if receipt.is_none() && local.acknowledged {
                local.acknowledged = false;
                changed = true;
            }
            !receipt.is_some_and(|receipt| {
                receipt.state == DeviceReplyState::Delivered
                    && receipt.cursor.as_ref().is_some_and(|cursor| {
                        chat.activity
                            .iter()
                            .any(|line| line.cursor.as_ref() == Some(cursor))
                    })
            })
        });
        if changed || previous != self.outgoing.len() {
            self.checkpoint_drafts();
        }
    }

    fn start_chat_action(&mut self, host: String, task: String, action: DeviceAction) {
        if let DeviceAction::Send { id, text } = &action {
            if self.outgoing.len() >= DRAFT_LIMIT {
                self.error = Some("Review an earlier reply before sending again.".into());
                return;
            }
            let key = (host.clone(), task.clone());
            let saved = self.drafts.remove(&key);
            self.outgoing.push(OutgoingReply {
                host: host.clone(),
                task: task.clone(),
                id: id.clone(),
                text: text.clone(),
                acknowledged: false,
            });
            if !self.checkpoint_drafts() {
                self.outgoing.pop();
                if let Some(saved) = saved {
                    self.drafts.insert(key, saved);
                }
                self.error =
                    Some("Could not save this reply on the phone. The draft is still open.".into());
                return;
            }
        }
        self.needs_refresh = true;
        self.run(Operation::Act(host, task, action));
    }

    fn recover_reply_draft(&mut self, host: String, task: String, id: &str) {
        let key = (host, task);
        if self
            .drafts
            .get(&key)
            .is_some_and(|text| !text.trim().is_empty())
        {
            return;
        }
        if let Some(index) = self
            .outgoing
            .iter()
            .position(|reply| reply.belongs_to(&key.0, &key.1) && reply.id == id)
        {
            let reply = self.outgoing.remove(index);
            self.drafts.insert(key.clone(), reply.text.clone());
            if !self.checkpoint_drafts() {
                self.drafts.remove(&key);
                self.outgoing.insert(index, reply);
            }
        }
    }

    fn poll_picker(&mut self, ctx: &egui::Context) {
        let Some(picker) = &self.picker else { return };
        let Some(result) = picker.take() else {
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        };
        let picker = self.picker.take().expect("picker supplied this result");
        if self.active.as_ref() != Some(&picker.host)
            || self.drafts_scope.as_ref() != Some(&picker.scope)
        {
            return;
        }
        let result = result.and_then(|picked| {
            if let (Some((name, data)), Some(drafts)) = (picked, &mut self.picture_drafts) {
                let image = attachment::Attachment::new(
                    picker.host.clone(),
                    picker.task.clone(),
                    &name,
                    &data,
                )?;
                drafts.set(&self.store, image)?;
                log::info!("Paired Chat image draft saved");
            }
            Ok(())
        });
        if let Err(error) = result {
            self.error = Some(error.to_string());
        }
    }

    fn submit_picture(&mut self, host: String, task: String, text: String) -> Result<()> {
        ensure!(
            self.pending.is_none()
                && self.picture_upload.is_none()
                && self.active.as_ref() == Some(&host)
                && self.chat.as_ref().is_some_and(|chat| chat.task == task
                    && chat.native_image_upload
                    && chat.can_send == Some(true)),
            "Refresh Chat before sending this image"
        );
        ensure!(
            self.checkpoint_drafts(),
            "The reply draft could not be saved"
        );
        let drafts = self
            .picture_drafts
            .as_mut()
            .context("Image draft storage is unavailable")?;
        let image = drafts
            .get(&host, &task)
            .context("The image draft changed")?;
        ensure!(
            image.pending.is_none(),
            "Check delivery before sending this image again"
        );
        let bytes = image.bytes()?;
        let name = image.name.clone();
        let DeviceAction::Send { id, .. } = DeviceAction::reply(text.clone())? else {
            unreachable!()
        };
        let attempt = attachment::Attempt::new(host, task, id);
        drafts.pending(
            &self.store,
            &attempt.host,
            &attempt.task,
            Some(attachment::Pending {
                id: attempt.id.clone(),
                text: text.clone(),
                acknowledged: false,
            }),
        )?;
        self.run(Operation::SendPicture(attachment::Submission {
            attempt: attempt.clone(),
            text,
            name,
            bytes,
        }));
        if self.pending.is_some() {
            self.picture_upload = Some(attempt);
        } else {
            self.apply_picture_submission(
                attempt,
                PictureSubmission::Rejected("Could not start the image upload".into()),
            );
        }
        Ok(())
    }

    fn apply_picture_submission(
        &mut self,
        attempt: attachment::Attempt,
        outcome: PictureSubmission,
    ) {
        let Some(drafts) = &mut self.picture_drafts else {
            return;
        };
        let Some(pending) = drafts
            .get(&attempt.host, &attempt.task)
            .and_then(|draft| draft.pending.as_ref())
            .filter(|pending| pending.id == attempt.id)
        else {
            return;
        };
        let next = match outcome {
            PictureSubmission::Queued => {
                let mut pending = pending.clone();
                pending.acknowledged = true;
                Some(pending)
            }
            PictureSubmission::Rejected(message) => {
                self.error = Some(message);
                None
            }
            PictureSubmission::Unconfirmed => {
                self.error = Some("Check Chat for image delivery before sending again.".into());
                return;
            }
        };
        if let Err(error) = drafts.pending(&self.store, &attempt.host, &attempt.task, next) {
            self.error = Some(error.to_string());
        }
    }

    fn reconcile_picture(&mut self, chat: &DeviceChat) {
        let (Some(host), Some(drafts), Some(receipts)) =
            (&self.active, &mut self.picture_drafts, &chat.receipts)
        else {
            return;
        };
        let Some(pending) = drafts
            .get(host, &chat.task)
            .and_then(|draft| draft.pending.as_ref())
        else {
            return;
        };
        let Some(receipt) = receipts.iter().find(|receipt| receipt.id == pending.id) else {
            return;
        };
        if receipt.state == DeviceReplyState::Delivered {
            self.remove_picture_draft(host.clone(), chat.task.clone());
        } else {
            let acknowledged = receipt.state == DeviceReplyState::Queued;
            if acknowledged != pending.acknowledged {
                let mut pending = pending.clone();
                pending.acknowledged = acknowledged;
                if let Err(error) = drafts.pending(&self.store, host, &chat.task, Some(pending)) {
                    self.error = Some(error.to_string());
                }
            }
        }
    }

    fn remove_picture_draft(&mut self, host: String, task: String) {
        let Some(drafts) = &mut self.picture_drafts else {
            return;
        };
        let pending = drafts
            .get(&host, &task)
            .and_then(|draft| draft.pending.clone());
        if let Err(error) = drafts.remove(&self.store, &host, &task) {
            self.error = Some(error.to_string());
            return;
        }
        let key = (host, task);
        if pending.is_some_and(|pending| self.drafts.get(&key) == Some(&pending.text)) {
            self.drafts.remove(&key);
            self.checkpoint_drafts();
        }
    }

    fn compose_picture(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        host: String,
        task: String,
        action: attachment::Compose,
    ) -> Result<()> {
        match action {
            attachment::Compose::Pick => {
                let scope = self
                    .drafts_scope
                    .clone()
                    .context("Image draft storage is unavailable")?;
                #[cfg(target_os = "android")]
                let platform = {
                    let _ = frame;
                    attachment::PlatformPicker::open(&self.android)?
                };
                #[cfg(target_os = "ios")]
                let platform = attachment::PlatformPicker::open(frame)?;
                self.picker = Some(attachment::Picker::new(host, task, scope, platform));
                ctx.request_repaint_after(Duration::from_millis(250));
            }
            attachment::Compose::Preview => {
                let image = self
                    .picture_drafts
                    .as_ref()
                    .and_then(|drafts| drafts.get(&host, &task))
                    .context("The image draft changed")?;
                let preview = image.preview()?;
                self.picture = Some(picture::Viewer::draft(
                    ctx,
                    host,
                    task,
                    image.name.clone(),
                    preview,
                ));
            }
            attachment::Compose::Remove => self.remove_picture_draft(host, task),
            attachment::Compose::Cancel => {
                if let Some(attempt) = &self.picture_upload {
                    attempt.cancel();
                }
            }
            attachment::Compose::Send(text) => self.submit_picture(host, task, text)?,
        }
        Ok(())
    }

    fn show_onboarding(&mut self, ui: &mut egui::Ui) {
        #[cfg(target_os = "android")]
        let bottom = navigation::android_bottom_inset(&self.android) / ui.ctx().pixels_per_point();
        #[cfg(target_os = "ios")]
        let bottom = 0.0;
        let screen = if self.account.is_none() {
            onboarding::Screen::SignIn {
                configured: ACCOUNT.is_some() && PUBLIC.is_some() && RELAY.is_some(),
                development: device_channel() == "dev",
                local_mailbox: ACCOUNT == Some("http://127.0.0.1:55431"),
            }
        } else {
            onboarding::Screen::Pair {
                replacement: self.membership_saved,
                back_to_devices: !self.devices.is_empty(),
                local_tasks: self.devices.is_empty() && self.personal_tasks.is_some(),
            }
        };
        match self
            .onboarding
            .show(ui, workspace_name(), screen, bottom, &mut self.error)
        {
            Some(onboarding::Action::SendCode(email)) => self.run(Operation::Code(email)),
            Some(onboarding::Action::VerifyCode(email, code)) => {
                self.run(Operation::SignIn(email, code))
            }
            Some(onboarding::Action::Pair(invitation, name)) => {
                self.run(Operation::Pair(invitation, name, self.membership_saved));
            }
            Some(onboarding::Action::Paste(field)) => {
                #[cfg(target_os = "android")]
                let clipboard = clipboard::Clipboard(&self.android);
                #[cfg(target_os = "ios")]
                let clipboard = clipboard::Clipboard;
                self.onboarding.paste(
                    field,
                    clipboard.paste().ok().map(Zeroizing::new),
                    |text| Invitation::parse(text).is_ok(),
                    &mut self.error,
                );
            }
            Some(onboarding::Action::BackToDevices) => {
                self.replacing_group = false;
                self.error = None;
            }
            Some(onboarding::Action::RetryAccount) => self.run(Operation::Status),
            Some(onboarding::Action::OpenTasks) => {
                self.replacing_group = false;
                self.open_phone_tasks();
            }
            None => {}
        }
    }

    fn show_chat(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let Some(host) = self.active.clone() else {
            return;
        };
        let Some(chat) = &self.chat else { return };
        let task = chat.task.clone();
        let summary = self.tasks.iter().find(|row| row.key == task);
        let title = summary.map_or("Conversation", |row| row.title.as_str());
        let mut refresh = false;
        let mut terminal = false;
        let mut make_task = false;
        ui.horizontal_wrapped(|ui| {
            let back = if matches!(self.project, Some(Project::Tasks(_))) {
                "Back to Tasks"
            } else {
                "Back to Agents"
            };
            if ui.button(back).clicked() {
                if let Some(attempt) = &self.picture_upload {
                    attempt.cancel();
                }
                self.picture = None;
                self.chat = None;
                self.earlier_chat = None;
                self.view_request = None;
                return;
            }
            ui.strong(title);
            refresh = ui
                .add_enabled(self.pending.is_none(), egui::Button::new("Refresh"))
                .clicked();
            if summary.is_some_and(|row| row.can_read)
                && self
                    .personal_tasks
                    .as_ref()
                    .is_some_and(task_list::PersonalTasks::available)
            {
                make_task = ui
                    .add_enabled(self.pending.is_none(), egui::Button::new("Make task"))
                    .clicked();
            }
            if summary.is_some_and(|row| row.remote_terminal) {
                terminal = ui
                    .add_enabled(self.pending.is_none(), egui::Button::new("Terminal"))
                    .clicked();
            }
        });
        if make_task {
            let vault = Vault::new(self.store.clone());
            let link = task_list::SessionLink {
                host: host.clone(),
                session: task.clone(),
            };
            if self.personal_tasks.as_mut().is_some_and(|personal| {
                personal.link_session(title, link, |data| {
                    vault.save(Record::PersonalTasks, data).is_ok()
                })
            }) {
                if self.drafts_changed.is_some() {
                    self.checkpoint_drafts();
                }
                self.chat = None;
                self.earlier_chat = None;
                self.picture = None;
                self.open_phone_tasks();
            } else {
                self.error = Some("Could not save the task on this phone. Try again.".into());
            }
            return;
        }
        if terminal && let Some(summary) = summary.cloned() {
            self.open_terminal(host, summary, None);
            return;
        }
        let Some(chat) = &self.chat else { return };
        let can_send = chat
            .can_send
            .unwrap_or_else(|| summary.is_some_and(|row| row.can_send));
        let image = self
            .picture_drafts
            .as_ref()
            .and_then(|drafts| drafts.get(&host, &task))
            .map(|draft| (draft.name.clone(), draft.pending.clone()));
        let image_pending = image.as_ref().is_some_and(|(_, pending)| pending.is_some());
        let can_attach = can_send && chat.native_image_upload && self.picture_drafts.is_some();
        let has_draft_image = image.is_some();
        let can_send_image = has_draft_image && can_attach && !image_pending;
        let mut picture_action = None;
        let pending = chat
            .pending
            .as_deref()
            .or_else(|| summary.map(|row| row.pending.as_slice()))
            .unwrap_or_default();
        let mut action = None;
        egui::TopBottomPanel::bottom("phone-chat-composer").show_inside(ui, |ui| {
            if let Some((name, pending)) = &image {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(name).clicked() {
                        picture_action = Some(attachment::Compose::Preview);
                    }
                    if let Some(pending) = pending {
                        if let Some(attempt) = self
                            .picture_upload
                            .as_ref()
                            .filter(|attempt| attempt.id == pending.id)
                        {
                            if attempt
                                .committing
                                .load(std::sync::atomic::Ordering::Acquire)
                            {
                                ui.label("Sending image…");
                            } else {
                                ui.label("Uploading image…");
                                if ui.button("Cancel upload").clicked() {
                                    picture_action = Some(attachment::Compose::Cancel);
                                }
                            }
                        } else {
                            ui.weak(if pending.acknowledged {
                                "Queued"
                            } else {
                                "Delivery unconfirmed"
                            });
                            if ui.button("Discard local image").clicked() {
                                picture_action = Some(attachment::Compose::Remove);
                            }
                        }
                    } else if ui.button("Remove image").clicked() {
                        picture_action = Some(attachment::Compose::Remove);
                    }
                });
            } else if can_attach && self.picker.is_none() && ui.button("Attach image").clicked() {
                picture_action = Some(attachment::Compose::Pick);
            }
            if can_send && !image_pending {
                let key = (host.clone(), task.clone());
                if !self.drafts.contains_key(&key) && self.drafts.len() >= DRAFT_LIMIT {
                    self.drafts.retain(|_, text| !text.is_empty());
                    if self.drafts.len() >= DRAFT_LIMIT {
                        ui.label("Send or clear a saved draft to make space.");
                        return;
                    }
                }
                let draft = self.drafts.entry(key).or_default();
                let row_size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(
                    row_size,
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let send = ui
                            .add_enabled(
                                self.pending.is_none()
                                    && !self.needs_refresh
                                    && (can_send_image
                                        || (!has_draft_image && !draft.trim().is_empty()))
                                    && draft.len() <= 4000,
                                egui::Button::new("Send"),
                            )
                            .clicked();
                        if ui
                            .add(
                                egui::TextEdit::singleline(draft)
                                    .char_limit(1000)
                                    .desired_width((ui.available_width() - 8.0).max(20.0))
                                    .hint_text("Reply"),
                            )
                            .changed()
                        {
                            self.drafts_changed = Some(Instant::now());
                            ui.ctx().request_repaint_after(Duration::from_millis(300));
                        }
                        if send {
                            if can_send_image {
                                picture_action = Some(attachment::Compose::Send(draft.clone()));
                                return;
                            }
                            match DeviceAction::reply(draft.clone()) {
                                Ok(reply) => action = Some(reply),
                                Err(error) => self.error = Some(error.to_string()),
                            }
                        }
                    },
                );
            }
        });
        let mut earlier = None;
        let mut recover = None;
        let mut open_picture = None;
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
                        prompts.push((
                            phone_user_message(ui, Some(true), None, |ui| {
                                if !row.text.is_empty() {
                                    ui.label(&row.text);
                                }
                                for photo in &row.attachments {
                                    if let Some(picture) = &photo.picture {
                                        let name = if photo.name.trim().is_empty() {
                                            "Image"
                                        } else {
                                            &photo.name
                                        };
                                        if ui
                                            .add_enabled(
                                                self.pending.is_none()
                                                    || self.refresh_in_background,
                                                egui::Button::new(name),
                                            )
                                            .clicked()
                                        {
                                            open_picture = Some((name.to_owned(), picture.clone()));
                                        }
                                    }
                                }
                            }),
                            row.text.as_str(),
                        ));
                    } else {
                        ui.label(&row.text);
                    }
                    ui.add_space(8.0);
                }
                if can_send || chat.receipts.is_some() {
                    let receipts = chat.receipts.as_deref().unwrap_or_default();
                    let drafts_empty = self
                        .drafts
                        .get(&(host.clone(), task.clone()))
                        .is_none_or(|text| text.trim().is_empty());
                    for receipt in receipts {
                        let local = self
                            .outgoing
                            .iter()
                            .find(|reply| reply.belongs_to(&host, &task) && reply.id == receipt.id);
                        let Some(text) = local
                            .map(|reply| reply.text.as_str())
                            .or(receipt.text.as_deref())
                        else {
                            continue;
                        };
                        let (tick, label) = match receipt.state {
                            DeviceReplyState::Queued => (Some(false), Some("Queued")),
                            DeviceReplyState::Unconfirmed => (None, Some("Delivery unconfirmed")),
                            DeviceReplyState::Delivered if local.is_some() => (Some(true), None),
                            DeviceReplyState::Delivered => continue,
                        };
                        prompts.push((
                            phone_user_message(ui, tick, label, |ui| {
                                ui.label(text);
                            }),
                            text,
                        ));
                        if receipt.state == DeviceReplyState::Unconfirmed
                            && local.is_some()
                            && ui
                                .add_enabled(
                                    drafts_empty && self.pending.is_none(),
                                    egui::Button::new("Keep as draft"),
                                )
                                .clicked()
                        {
                            recover = Some(receipt.id.clone());
                        }
                        ui.add_space(8.0);
                    }
                    for local in self.outgoing.iter().filter(|reply| {
                        reply.belongs_to(&host, &task)
                            && !receipts.iter().any(|receipt| receipt.id == reply.id)
                    }) {
                        let (tick, label) = if local.acknowledged {
                            (Some(false), "Queued")
                        } else {
                            (None, "Delivery unconfirmed")
                        };
                        prompts.push((
                            phone_user_message(ui, tick, Some(label), |ui| {
                                ui.label(&local.text);
                            }),
                            local.text.as_str(),
                        ));
                        if !local.acknowledged
                            && ui
                                .add_enabled(
                                    drafts_empty && self.pending.is_none(),
                                    egui::Button::new("Keep as draft"),
                                )
                                .clicked()
                        {
                            recover = Some(local.id.clone());
                        }
                        ui.add_space(8.0);
                    }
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
        if let Some(picture_action) = picture_action {
            if let Err(error) = self.compose_picture(ui.ctx(), frame, host, task, picture_action) {
                self.error = Some(error.to_string());
            }
            return;
        }
        if let Some((name, picture)) = open_picture {
            self.picture = Some(picture::Viewer::new(host, task, name, picture));
        } else if let Some(action) = action {
            self.start_chat_action(host, task, action);
        } else if let Some(id) = recover {
            self.recover_reply_draft(host, task, &id);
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

    fn open_terminal(&mut self, host: String, task: DeviceTask, pane: Option<String>) {
        self.picture = None;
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
                pane,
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

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(target_os = "android")]
        let theme = {
            use winit::platform::android::activity::ndk::configuration::UiModeNight;
            match self.android.config().ui_mode_night() {
                UiModeNight::Yes => Some(egui::Theme::Dark),
                UiModeNight::No => Some(egui::Theme::Light),
                _ => None,
            }
        };
        #[cfg(target_os = "ios")]
        let theme = ios_appearance(frame);
        if let Some(theme) = theme
            && theme != ctx.theme()
        {
            ctx.set_theme(theme);
        }
        let active = self.observe_foreground(ctx);
        if active {
            self.poll_picker(ctx);
        }
        self.poll(ctx);
        let resume = if active && self.pending.is_none() {
            self.resume_view.take()
        } else {
            None
        };
        if let (Some(view), Some(host)) = (resume, self.active.clone()) {
            self.run(Operation::Resume(host, view));
        }
        if let Some(terminal) = &self.terminal
            && (self.terminal_visible || self.chat.is_some())
        {
            terminal.keep_view(self.terminal_visible);
        }
        if active
            && self.account.is_some()
            && self.active.is_some()
            && !self.replacing_group
            && self.chat.is_none()
            && !self.terminal_visible
        {
            let selected = if self.geni.open {
                navigation::Tab::Geni
            } else {
                match self.view_request {
                    Some(ResumeView::Project(page)) => navigation::Tab::Project(page),
                    _ => self
                        .project
                        .as_ref()
                        .map_or(navigation::Tab::Agents, |project| {
                            navigation::Tab::Project(project.page())
                        }),
                }
            };
            #[cfg(target_os = "android")]
            let bottom = navigation::android_bottom_inset(&self.android) / ctx.pixels_per_point();
            #[cfg(target_os = "ios")]
            let bottom = 0.0; // egui positions panels within UIKit's safe area.
            let mut available = self.project_allowed;
            available[ProjectPage::Tasks as usize] |= self.personal_tasks.is_some();
            let tab = self
                .navigation
                .get_or_insert_with(|| navigation::Navigation::new(ctx))
                .show(
                    ctx,
                    bottom,
                    selected,
                    self.pending.is_none(),
                    available,
                    self.geni.available(),
                );
            if tab.is_some_and(|tab| tab != navigation::Tab::Geni) {
                self.geni.open = false;
            }
            match tab {
                Some(navigation::Tab::Agents) => {
                    self.project = None;
                    self.new_session = false;
                }
                Some(navigation::Tab::Project(ProjectPage::Tasks)) => self.open_phone_tasks(),
                Some(navigation::Tab::Project(page)) => {
                    if let Some(host) = self.active.clone() {
                        self.new_session = false;
                        self.run(Operation::Project(host, page));
                    }
                }
                Some(navigation::Tab::Geni) if !self.geni.open => self.geni.open(),
                Some(navigation::Tab::Geni) => {}
                None => {}
            }
        }
        if active
            && self.account.is_some()
            && self.geni.available()
            && self.geni.open
            && self.pending.is_none()
            && !self.replacing_group
        {
            if let Some(command) = self.geni.next() {
                self.run_geni(command);
            }
            ctx.request_repaint_after(Duration::from_millis(250));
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
        let first_use = !self.terminal_visible
            && (self.account.is_none()
                || self.replacing_group
                || self.devices.is_empty() && !matches!(self.project, Some(Project::Tasks(_))));
        let mut panel = egui::CentralPanel::default();
        if first_use {
            let colors = togle_native_terminal::theme::palette(&ctx.style().visuals);
            panel = panel.frame(egui::Frame::NONE.fill(colors.bg));
        }
        panel.show(ctx, |ui| {
            ui.add_space(top.max(24.0));
            if !active {
                return;
            }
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
                        let pane = terminal.selected_pane();
                        self.open_terminal(host, task, pane);
                    }
                    None => {}
                }
                return;
            }
            if first_use {
                self.show_onboarding(ui);
                return;
            }
            if self
                .onboarding
                .workspace_header(ui, workspace_name(), self.account.as_deref())
            {
                self.account_open = true;
            }
            if self.account_open
                && let Some(email) = &self.account
            {
                let dialog = egui::Modal::new(egui::Id::new("phone-account"))
                    .area(
                        egui::Modal::default_area(egui::Id::new("phone-account"))
                            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -22.0)),
                    )
                    .show(ui.ctx(), |ui| {
                        ui.set_width((ui.ctx().content_rect().width() - 50.0).clamp(190.0, 414.0));
                        onboarding::workspace_title(ui, "Togle account");
                        ui.add_space(8.0);
                        ui.label("Email");
                        ui.label(egui::RichText::new(email).strong());
                        if let Some(error) = &self.error {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let sign_out = ui
                                .add_enabled(
                                    self.pending.is_none(),
                                    egui::Button::new(if self.signing_out {
                                        "Signing out…"
                                    } else {
                                        "Sign out"
                                    })
                                    .min_size(egui::vec2(96.0, 42.0)),
                                )
                                .clicked();
                            let close = ui
                                .add_enabled(
                                    !self.signing_out,
                                    egui::Button::new("Close").min_size(egui::vec2(80.0, 42.0)),
                                )
                                .clicked();
                            (sign_out, close)
                        })
                        .inner
                    });
                if dialog.inner.0 {
                    self.run(Operation::SignOut);
                }
                if !self.signing_out && (dialog.inner.1 || dialog.should_close()) {
                    self.account_open = false;
                }
            }
            if self.geni.open {
                let vault = Vault::new(self.store.clone());
                if let Some(command) = self.geni.show(ui, &vault, self.pending.is_some()) {
                    self.run_geni(command);
                }
                return;
            }
            if ACCOUNT.is_none() || PUBLIC.is_none() || RELAY.is_none() {
                ui.label("This build needs the account and relay configuration.");
                return;
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if self.pending.is_some() && !self.refresh_in_background {
                ui.spinner();
            }
            let interactive =
                self.pending.is_none() || (self.refresh_in_background && self.chat.is_some());
            let interactive = interactive
                || (self.refresh_in_background && matches!(self.project, Some(Project::Tasks(_))));
            let interactive = interactive || (self.picture_upload.is_some() && self.chat.is_some());
            ui.add_enabled_ui(interactive, |ui| {
                if self.chat.is_some() {
                    self.show_chat(ui, frame);
                } else if matches!(self.project, Some(Project::Tasks(_))) {
                    self.show_phone_tasks(ui);
                } else {
                    if self.project.is_none()
                        && !matches!(self.view_request, Some(ResumeView::Project(_)))
                    {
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
                                        ui.selectable_value(
                                            &mut self.active,
                                            Some(id.clone()),
                                            label,
                                        );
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
                            ui.menu_button("Device group", |ui| {
                                if ui.button("Pair with replacement").clicked() {
                                    self.replacing_group = true;
                                    ui.close();
                                }
                            });
                        });
                    }
                    if self.new_session && self.agent_setup_allowed {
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
                        if let Some(meeting) = request
                            && self.pending.is_none()
                            && let Some(host) = self.active.clone()
                        {
                            self.run(Operation::PrepareMeeting(host, meeting));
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
                        self.open_terminal(host, task, None);
                    } else if let (Some(host), Some(task)) = (self.active.clone(), selected) {
                        self.run(Operation::Chat(host, task));
                    }
                }
            });
        });
        if let Some(viewer) = &mut self.picture {
            let request = &viewer.request;
            let offered = self.chat.iter().chain(&self.earlier_chat).any(|page| {
                page.task == request.task
                    && page.activity.iter().any(|row| {
                        row.attachments
                            .iter()
                            .any(|attachment| attachment.picture.as_ref() == Some(&request.picture))
                    })
            });
            let offered = offered
                || (request.picture.is_empty()
                    && self
                        .chat
                        .as_ref()
                        .is_some_and(|chat| chat.task == request.task)
                    && self
                        .picture_drafts
                        .as_ref()
                        .is_some_and(|drafts| drafts.get(&request.host, &request.task).is_some()));
            if !active
                || self.active.as_ref() != Some(&request.host)
                || !offered
                || viewer.show(ctx)
            {
                self.picture = None;
            } else if self.pending.is_none()
                && let Some(request) = viewer.start()
            {
                self.run(Operation::Picture(request));
            }
        }
    }
}

#[cfg(target_os = "ios")]
fn ios_appearance(frame: &eframe::Frame) -> Option<egui::Theme> {
    use objc2::MainThreadMarker;
    use objc2_ui_kit::{UITraitEnvironment, UIUserInterfaceStyle, UIView};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let _main = MainThreadMarker::new()?;
    let handle = frame.window_handle().ok()?;
    let RawWindowHandle::UiKit(view) = handle.as_raw() else {
        return None;
    };
    // SAFETY: The frame's handle borrows Winit's live UIView on the UIKit main thread.
    let view = unsafe { view.ui_view.cast::<UIView>().as_ref() };
    // SAFETY: We read the appearance from that view's traits on the main thread.
    match unsafe { view.traitCollection().userInterfaceStyle() } {
        UIUserInterfaceStyle::Dark => Some(egui::Theme::Dark),
        UIUserInterfaceStyle::Light => Some(egui::Theme::Light),
        _ => None,
    }
}

fn execute(root: PathBuf, operation: Operation) -> Result<Update> {
    if let Operation::GeniDiscover(hosts) = operation {
        let results = hosts
            .into_iter()
            .map(|host| {
                let result = connect_device(root.clone(), host.clone())
                    .and_then(|mut reader| {
                        reader.geni(serde_json::to_value(
                            togle_session::DeviceGeniRequest::Status,
                        )?)
                    })
                    .and_then(|reply| Ok(serde_json::from_value(reply)?))
                    .unwrap_or(togle_session::DeviceGeniResult::Unavailable);
                (host, result)
            })
            .collect();
        return Ok(Update::GeniDiscovery(results));
    }
    let origin = ACCOUNT.context("This build has no account endpoint")?;
    let relay_url = RELAY.context("This build has no relay endpoint")?;
    let account = Account::new(origin, PUBLIC.context("This build has no account key")?)?;
    let relay = RelayEndpoint::parse(relay_url)?;
    let scope = device_scope(origin, relay_url);
    let vault = Vault::new(root.clone());
    let data = vault.read(Record::Account)?;
    let mut session = data
        .as_ref()
        .map(|data| account.restore(data))
        .transpose()?;
    let mut recovery_failed = false;
    match operation {
        Operation::Code(email) => {
            account.send_code(&email)?;
            return Ok(Update::CodeSent);
        }
        Operation::SignIn(email, code) => {
            let at = now()?;
            let verified = account.verify(&email, code.trim(), at)?;
            vault.save(Record::Account, &verified.store_payload()?)?;
            recovery_failed = vault.recover_expo_pairing(&verified, &scope, at).is_err();
            session = Some(verified);
        }
        Operation::SignOut => {
            if let Some(previous) = session.take() {
                let at = now()?;
                let current = if previous.access(at).is_some() {
                    Some(previous)
                } else {
                    let renewed = account.refresh(&previous, at)?;
                    if let Some(renewed) = &renewed {
                        vault.save(Record::Account, &renewed.store_payload()?)?;
                    }
                    renewed
                };
                if let Some(current) = current {
                    account.sign_out(&current)?;
                }
            }
            vault.forget_account()?;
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
        Operation::SendPicture(..) => unreachable!("Device connection operation"),
        Operation::Sessions(_)
        | Operation::Project(..)
        | Operation::Agent(..)
        | Operation::PrepareMeeting(..)
        | Operation::GeniDiscover(..)
        | Operation::Geni(..)
        | Operation::Chat(..)
        | Operation::EarlierChat(..)
        | Operation::Picture(..)
        | Operation::Act(..)
        | Operation::Resume(..) => {
            unreachable!("Device connection operation")
        }
        Operation::Status => {}
    }
    let mut drafts = None;
    let mut computers = Vec::new();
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
                        outgoing: Vec::new(),
                    }),
            );
            joined
                .roster
                .devices(time)
                .filter(|pass| matches!(pass.role, DeviceKind::Computer | DeviceKind::Server))
                .map(|pass| {
                    let entry = (pass.keys.device.clone(), pass.name.clone());
                    if pass.role == DeviceKind::Computer {
                        computers.push(entry.clone());
                    }
                    entry
                })
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    let personal_tasks = session.as_ref().map(|account| {
        let mut tasks = task_list::PersonalTasks::new(scope.clone(), account.user().into());
        restore_personal_tasks(&vault, &mut tasks);
        tasks
    });
    Ok(Update::Status {
        account: session.map(|session| session.email().into()),
        personal_tasks,
        devices,
        computers,
        picture_drafts: drafts
            .as_ref()
            .and_then(|drafts| attachment::Drafts::restore(&root, &drafts.scope).ok()),
        drafts,
        membership_saved: membership.is_some(),
        recovery_failed,
    })
}

fn restore_personal_tasks(vault: &Vault, tasks: &mut task_list::PersonalTasks) {
    match vault.read(Record::PersonalTasks) {
        Ok(stored) => tasks.load(stored.as_deref().map(String::as_str)),
        Err(_) => tasks.read_failed(),
    }
    let (scope, user) = tasks.scope();
    if !tasks.needs_import() || scope != EXPO_BETA_SCOPE {
        return;
    }
    let legacy = (|| -> Result<_> {
        let (Some(origin), Some(public)) = (ACCOUNT, PUBLIC) else {
            return Ok(None);
        };
        let Some(saved) = vault.read(Record::Account)? else {
            return Ok(None);
        };
        let session = Account::new(origin, public)?.restore(&saved)?;
        if session.user() != user || session.access(now()?).is_none() {
            return Ok(None);
        }
        Vault::expo_personal_tasks(scope, user)
    })();
    match legacy {
        Ok(Some(source)) => match std::str::from_utf8(&source) {
            Ok(json) => {
                tasks.import_expo(json, |data| vault.save(Record::PersonalTasks, data).is_ok())
            }
            Err(_) => tasks.import_failed(),
        },
        Ok(None) => {}
        Err(_) => tasks.import_failed(),
    }
}

fn remote_operation(reader: &mut DeviceReader, operation: Operation) -> Result<Update> {
    match operation {
        Operation::Sessions(_) => Ok(Update::Sessions(reader.tasks()?)),
        Operation::Project(_, page) => Ok(Update::Project(read_project(reader, page)?)),
        Operation::Agent(_, operation) => {
            let response = reader.agent_setup(serde_json::to_value(operation)?)?;
            Ok(Update::Agent(serde_json::from_value(response)?))
        }
        Operation::PrepareMeeting(_, meeting) => {
            let response = reader.prepare_meeting(meeting)?;
            Ok(Update::MeetingPreparation(serde_json::from_value(
                response,
            )?))
        }
        Operation::Geni(host, request) => {
            let result = reader.geni(serde_json::to_value(&request)?)?;
            Ok(Update::Geni(host, request, serde_json::from_value(result)?))
        }
        Operation::Chat(_, task) => Ok(Update::Chat(reader.chat(&task)?)),
        Operation::EarlierChat(_, task, cursor) => {
            Ok(Update::EarlierChat(reader.earlier_chat(&task, &cursor)?))
        }
        Operation::Picture(request) => {
            let picture = reader.picture(&request.task, &request.picture, || request.canceled());
            if picture
                .as_ref()
                .is_err_and(|error| error.is::<togle_native_reach::DeviceUpdateRequired>())
            {
                return Err(picture.err().expect("a protocol update was required"));
            }
            let image = picture
                .ok()
                .filter(|_| !request.canceled())
                .and_then(|picture| picture::decode(picture).ok());
            Ok(Update::Picture(request, image))
        }
        Operation::SendPicture(request) => {
            let attempt = &request.attempt;
            let outcome = reader.send_picture(
                PictureReply {
                    task: &attempt.task,
                    id: &attempt.id,
                    text: &request.text,
                    name: &request.name,
                    bytes: &request.bytes,
                },
                || attempt.canceled(),
                || attempt.mark_committing(),
            );
            Ok(Update::PictureSent(request.attempt, outcome))
        }
        Operation::Act(host, task, action) => {
            let reply = match &action {
                DeviceAction::Send { id, .. } => Some(id.clone()),
                _ => None,
            };
            reader.act(&task, action)?;
            Ok(Update::Committed { host, task, reply })
        }
        Operation::Resume(_, view) => {
            let sessions = reader.tasks()?;
            let mut terminal = None;
            let view = match view {
                ResumeView::Project(page)
                    if match page {
                        ProjectPage::Tasks => sessions.project_tasks,
                        ProjectPage::Inbox => sessions.project_inbox,
                        ProjectPage::Meetings => sessions.project_calendar,
                    } =>
                {
                    Some(ResumedView::Project(read_project(reader, page)?))
                }
                ResumeView::Chat(task)
                    if sessions
                        .tasks
                        .iter()
                        .any(|row| row.key == task && row.can_read) =>
                {
                    Some(ResumedView::Chat(reader.chat(&task)?))
                }
                ResumeView::Terminal {
                    task,
                    pane,
                    return_to_chat,
                } => {
                    let shared = sessions.tasks.iter().find(|row| row.key == task);
                    terminal = shared
                        .filter(|row| row.remote_terminal)
                        .cloned()
                        .map(|row| (row, pane));
                    if return_to_chat && shared.is_some_and(|row| row.can_read) {
                        Some(ResumedView::Chat(reader.chat(&task)?))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            Ok(Update::Resumed {
                sessions,
                view,
                terminal,
            })
        }
        _ => unreachable!("Expected a paired device action"),
    }
}

fn read_project(reader: &mut DeviceReader, page: ProjectPage) -> Result<Project> {
    Ok(match page {
        ProjectPage::Tasks => Project::Tasks(reader.project_tasks()?),
        ProjectPage::Inbox => Project::Inbox(reader.project_inbox()?),
        ProjectPage::Meetings => Project::Meetings(reader.project_calendar()?),
    })
}

fn phone_user_message(
    ui: &mut egui::Ui,
    receipt: Option<bool>,
    status: Option<&str>,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    egui::Frame::new()
        .fill(ui.visuals().selection.bg_fill.gamma_multiply(0.38))
        .inner_margin(8)
        .corner_radius(6)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.small("You");
                if let Some(delivered) = receipt {
                    togle_native_terminal::canvas::draw_receipt(ui, delivered);
                }
                if let Some(status) = status {
                    ui.small(status);
                }
            });
            contents(ui);
        })
        .response
        .rect
}

fn reconnect_device(root: PathBuf, host: &str, generation: u32) -> Result<DeviceReader> {
    let mut retries = 2;
    loop {
        ensure!(
            crate::foreground::generation() == generation,
            "The app went to the background"
        );
        match connect_device(root.clone(), host.to_owned()) {
            // The host presence may briefly disappear while the old relay connection closes.
            Err(error) if retries > 0 && error.to_string() == "This host is offline" => {
                retries -= 1;
                std::thread::sleep(Duration::from_secs(2));
            }
            result => return result,
        }
    }
}

fn connect_device(root: PathBuf, peer: String) -> Result<DeviceReader> {
    let origin = ACCOUNT.context("This build has no account endpoint")?;
    let relay_url = RELAY.context("This build has no relay endpoint")?;
    let account = Account::new(origin, PUBLIC.context("This build has no account key")?)?;
    let relay = RelayEndpoint::parse(relay_url)?;
    let scope = device_scope(origin, relay_url);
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
    let options = crate::android_options(app.clone());
    if let Err(error) = eframe::run_native(
        window_name(),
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
