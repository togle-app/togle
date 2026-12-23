#[path = "phone/chat.rs"]
mod chat;
mod chat_draft;
use chat::Contact;
use chat_draft::{ChatDraft, Drafts, OutgoingReply};
#[path = "phone/connection.rs"]
mod connection;
#[path = "phone/dispatch.rs"]
mod dispatch;
#[path = "phone/drafts.rs"]
mod drafts;
#[path = "phone/first_use.rs"]
mod first_use;
#[path = "phone/session_bar.rs"]
mod session_bar;
#[path = "phone/task_page.rs"]
mod task_page;
#[path = "phone/task_review.rs"]
mod task_review;
use connection::{connect_device, remote_operation};
#[path = "phone/agents.rs"]
mod agents;
#[path = "phone/attachment.rs"]
mod attachment;
mod badges;
mod clipboard;
#[cfg(target_os = "android")]
#[path = "phone/dev_reload.rs"]
mod dev_reload;
#[path = "phone/geni.rs"]
mod geni;
#[path = "phone/inbox.rs"]
mod inbox;
#[path = "phone/invite.rs"]
mod invite;
mod meetings;
#[cfg(target_os = "ios")]
#[path = "phone/presenter.rs"]
mod presenter;
#[path = "phone/projects.rs"]
mod projects;
#[path = "phone/share.rs"]
mod share;
use projects::{Project, ProjectPage, read_project};
#[path = "live_terminal.rs"]
mod live_terminal;
#[path = "phone/navigation.rs"]
mod navigation;
#[path = "phone/onboarding.rs"]
mod onboarding;
#[path = "phone/pairing.rs"]
mod pairing;
#[path = "phone/picture.rs"]
mod picture;
#[cfg(target_os = "android")]
#[path = "phone/scanner.rs"]
mod scanner;
#[path = "phone/task_feeds.rs"]
mod task_feeds;
#[path = "phone/tasks.rs"]
mod task_list;
#[cfg(target_os = "android")]
mod vault;
#[cfg(target_os = "ios")]
#[path = "phone/vault_ios.rs"]
mod vault;

use anyhow::{Context, Result};
use eframe::egui;
use live_terminal::{LiveTerminal, ViewAction};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use togle_native_reach::PictureSubmission;
use togle_native_reach::{
    DeviceAction, DeviceChat, DeviceKind, DeviceReader, DeviceTask, DeviceTasks, Invitation,
    ProjectInboxItem, ProjectTasks,
};
use togle_native_terminal::agent_setup::{
    AgentSetup, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup,
};
use togle_native_terminal::ui::{
    Answer as Pressed, Answers, Density, Edges, dialog,
    page::{ButtonStyle, Words},
    set_edges,
    thread::thread_page,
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

enum Operation {
    Status,
    Code(String),
    SignIn(String, Zeroizing<String>),
    SignOut,
    Pair(pairing::Request),
    Sessions(String),
    Project(String, ProjectPage),
    Inbox(String, togle_session::DeviceInboxRequest),
    TaskFeed(String, bool, Option<String>),
    TaskChange(String, task_feeds::Edit),
    Agent(String, DeviceAgentRequest),
    PrepareMeeting(String, togle_session::group_reports::Preparation),
    GeniDiscover(String),
    Geni(String, togle_session::DeviceGeniRequest),
    GeniPage(String, geni::Page),
    ServiceSetup(togle_native_terminal::ui::assistant::setup::Query),
    Chat(String, String),
    EarlierChat(String, String, String),
    Picture(picture::Request),
    SendPicture(attachment::Submission),
    Act(String, String, Option<String>, DeviceAction),
    Resume(String, ResumeView),
    /// Holds the invitation open to add another device.
    Invite(String, invite::Invitation),
}

impl Operation {
    fn target(&self) -> Option<&str> {
        match self {
            Self::Sessions(host)
            | Self::Project(host, _)
            | Self::Inbox(host, _)
            | Self::TaskFeed(host, ..)
            | Self::TaskChange(host, _)
            | Self::Agent(host, _)
            | Self::PrepareMeeting(host, _)
            | Self::GeniDiscover(host)
            | Self::Geni(host, _)
            | Self::GeniPage(host, _)
            | Self::Chat(host, _)
            | Self::EarlierChat(host, _, _)
            | Self::Act(host, ..)
            | Self::Resume(host, _)
            | Self::Invite(host, _) => Some(host),
            Self::ServiceSetup(query) => Some(&query.host.id),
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
    Sessions(String, DeviceTasks),
    Project(
        String,
        DeviceTasks,
        Option<togle_session::group_reports::Report>,
    ),
    TaskFeed(
        String,
        DeviceTasks,
        Option<ProjectTasks>,
        Option<Vec<ProjectInboxItem>>,
    ),
    TaskSaved(String, bool),
    ScheduleDraft(
        String,
        togle_session::schedules::Managed,
        Box<togle_session::schedules::Create>,
        Box<ProjectTasks>,
    ),
    TaskStarted(String, togle_session::task_launch::Receipt),
    Inbox(
        String,
        togle_session::DeviceInboxRequest,
        togle_session::DeviceInboxResult,
    ),
    Agent(DeviceAgentResult),
    MeetingPreparation(String, DeviceMeetingResult),
    GeniDiscovery(String, togle_session::DeviceGeniResult),
    GeniPage(String, geni::Page, DeviceTasks),
    ServiceSetup(
        togle_native_terminal::ui::assistant::setup::Query,
        togle_session::service_agents::Response,
    ),
    Geni(
        String,
        togle_session::DeviceGeniRequest,
        togle_session::DeviceGeniResult,
    ),
    Chat(String, Box<DeviceChat>),
    EarlierChat(String, Box<DeviceChat>),
    ChatUnshared(String, String),
    Picture(picture::Request, Option<picture::Picked>),
    PictureSent(attachment::Attempt, PictureSubmission),
    /// The computer answered a press, with its reason when it said no.
    Acted(Option<String>),
    /// The invitation sheet closed without adding a device.
    InviteClosed,
    Resumed {
        sessions: DeviceTasks,
        view: Option<Box<DeviceChat>>,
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
    #[cfg(target_os = "ios")]
    keyboard: crate::foreground::Keyboard,
    foreground_generation: u32,
    resume_view: Option<ResumeView>,
    store: PathBuf,
    pending: Option<Receiver<Answer>>,
    /// The device that the running request goes to.
    asked: Option<String>,
    pairing: Option<pairing::Attempt>,
    refresh_in_background: bool,
    last_chat_check: Option<Instant>,
    open_after_chat: Option<(String, String, Instant)>,
    connection: Option<Box<Connection>>,
    account: Option<String>,
    personal_tasks: Option<task_list::PersonalTasks>,
    devices: Vec<(String, String)>,
    active: Option<String>,
    tasks: Vec<DeviceTask>,
    services: projects::Services,
    task_feeds: task_feeds::Feeds,
    agents: agents::Agents,
    project: Option<Project>,
    inbox: inbox::Inbox,
    meetings: meetings::Agenda,
    navigation: Option<navigation::Navigation>,
    geni: geni::Panel,
    geni_generation: Option<u32>,
    view_request: Option<ResumeView>,
    /// The computer and the session that the running request is about.
    chat_request: Option<(String, String)>,
    checking_agent_setup: bool,
    agent_setup_allowed: bool,
    new_session: bool,
    agent_setup: Option<DeviceAgentSetup>,
    setup_form: AgentSetup,
    chat: Option<DeviceChat>,
    history: chat::History,
    contact: Contact,
    outbox: chat::Outbox,
    /// Replies that wait on this phone for their computers.
    queue: chat::Queue,
    picture: Option<picture::Viewer>,
    /// The small pictures of the open conversation.
    pictures: chat::Pictures,
    /// The request whose app someone opened to sign in.
    signing: Option<String>,
    picture_drafts: Option<attachment::Drafts>,
    picker: Option<attachment::Picker>,
    #[cfg(target_os = "android")]
    scanner: Option<scanner::Scanner>,
    picture_upload: Option<attachment::Attempt>,
    drafts: chat_draft::DraftMap,
    drafts_scope: Option<[String; 3]>,
    outgoing: Vec<OutgoingReply>,
    /// Messages that someone took off the screen while a computer listed them.
    dismissed: Vec<String>,
    drafts_changed: Option<Instant>,
    /// This phone changed something in the conversation since its last report.
    needs_refresh: bool,
    terminal: Option<LiveTerminal>,
    terminal_visible: bool,
    onboarding: onboarding::Forms,
    account_open: bool,
    invite: Option<invite::Invitation>,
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
            #[cfg(target_os = "ios")]
            keyboard: Default::default(),
            foreground_generation: crate::foreground::generation(),
            resume_view: None,
            store,
            pending: None,
            asked: None,
            pairing: None,
            refresh_in_background: false,
            last_chat_check: None,
            open_after_chat: None,
            connection: None,
            account: None,
            personal_tasks: None,
            devices: Vec::new(),
            active: None,
            tasks: Vec::new(),
            services: Default::default(),
            task_feeds: task_feeds::Feeds::default(),
            agents: agents::Agents::default(),
            project: None,
            inbox: inbox::Inbox::default(),
            meetings: meetings::Agenda::default(),
            navigation: None,
            geni: geni::Panel::default(),
            geni_generation: None,
            view_request: None,
            chat_request: None,
            checking_agent_setup: false,
            agent_setup_allowed: false,
            new_session: false,
            agent_setup: None,
            setup_form: AgentSetup::default(),
            chat: None,
            history: Default::default(),
            contact: Default::default(),
            outbox: Default::default(),
            queue: Default::default(),
            picture: None,
            pictures: Default::default(),
            signing: None,
            picture_drafts: None,
            picker: None,
            #[cfg(target_os = "android")]
            scanner: None,
            picture_upload: None,
            drafts: BTreeMap::new(),
            drafts_scope: None,
            outgoing: Vec::new(),
            dismissed: Vec::new(),
            drafts_changed: None,
            needs_refresh: false,
            terminal: None,
            terminal_visible: false,
            onboarding: onboarding::Forms::new(phone_name()),
            account_open: false,
            invite: None,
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

    fn terminal_view(&self) -> Option<ResumeView> {
        let terminal = self.terminal.as_ref().filter(|_| self.terminal_visible)?;
        let (host, task) = terminal.session();
        if self.active.as_ref() != Some(&host) {
            return None;
        }
        Some(ResumeView::Terminal {
            return_to_chat: self.contact.is_with(&host, &task.key),
            task: task.key,
            pane: terminal.selected_pane(),
        })
    }

    fn observe_foreground(&mut self, ctx: &egui::Context) -> bool {
        let generation = crate::foreground::generation();
        if generation != self.foreground_generation {
            self.foreground_generation = generation;
            let unsent = self.outbox.away();
            self.unsent(unsent);
            self.open_after_chat = None;
            self.inbox.close();
            self.meetings = Default::default();
            self.task_feeds.reset();
            self.agents.ask_again();
            if let Some(navigation) = self.navigation.as_mut() {
                navigation.clear_pending();
            }
            self.geni.suspend();
            self.picture = None;
            if self.active.is_some() {
                if self.resume_view.is_none() && !self.geni.open && !self.replacing_group {
                    self.resume_view = Some(
                        self.terminal_view()
                            .or_else(|| {
                                matches!(self.project, Some(Project::Tasks))
                                    .then_some(ResumeView::Project(ProjectPage::Tasks))
                            })
                            .or_else(|| self.view_request.clone())
                            .or_else(|| {
                                let open = self.contact.of();
                                open.map(|(_, task)| ResumeView::Chat(task.to_owned()))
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
                // Someone reads on where they were, and the page asks for what
                // changed since then.
                self.contact.remembered();
                self.project = None;
                self.services = Default::default();
                self.agent_setup_allowed = false;
            }
        }
        generation.is_multiple_of(2)
    }

    /// A conversation, a terminal or the page of a task that an agent works
    /// on is open.
    fn shows_session(&self, ctx: &egui::Context) -> bool {
        let tasks = matches!(self.project, Some(Project::Tasks));
        self.terminal_visible
            || !self.geni.open && (self.contact.is_open() && !tasks || self.reviewed(ctx).is_some())
    }

    fn leave_terminal(&mut self) {
        if let Some(terminal) = &mut self.terminal {
            let (host, task) = terminal.session();
            self.agents
                .remember_pane(&host, &task, terminal.selected_pane());
            terminal.hide();
        }
        self.terminal_visible = false;
    }

    fn open_terminal(&mut self, host: String, task: DeviceTask, pane: Option<String>) {
        self.picture = None;
        if let Some(terminal) = self
            .terminal
            .as_mut()
            .filter(|terminal| terminal.matches(&host, &task.key))
        {
            terminal.update_summary(task, pane);
        } else {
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

impl Phone {
    /// What the phone's own bars cover of the place that egui draws in.
    fn edges(&self, ctx: &egui::Context, typing: bool) -> Edges {
        #[cfg(target_os = "android")]
        let (top, bottom) = {
            let pixels = ctx.pixels_per_point();
            let top = self.android.content_rect().top as f32 / pixels;
            let keys = navigation::android_bottom_inset(&self.android) / pixels;
            (top.max(24.0), if typing { 0.0 } else { keys })
        };
        // egui leaves out the safe area of an iPhone as soon as it knows it.
        #[cfg(target_os = "ios")]
        let (top, bottom) = {
            let known = ctx.content_rect().top() > ctx.viewport_rect().top();
            (if known { 0.0 } else { 54.0 }, 0.0)
        };
        Edges {
            top,
            bottom,
            typing,
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        if let Some(attempt) = self.pairing.take() {
            attempt.cancel();
        }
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
        crate::android_back::apply(ctx, input);
    }

    #[cfg(target_os = "ios")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.keyboard.apply(ctx, input);
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(target_os = "android")]
        let theme = crate::android_appearance::theme().or_else(|| {
            use winit::platform::android::activity::ndk::configuration::UiModeNight;
            match self.android.config().ui_mode_night() {
                UiModeNight::Yes => Some(egui::Theme::Dark),
                UiModeNight::No => Some(egui::Theme::Light),
                _ => None,
            }
        });
        #[cfg(target_os = "ios")]
        let theme = ios_appearance(frame);
        #[cfg(target_os = "android")]
        let reduced = crate::android_appearance::reduced_motion();
        #[cfg(target_os = "ios")]
        let reduced = objc2_ui_kit::UIAccessibilityIsReduceMotionEnabled();
        togle_native_terminal::theme::set_reduced_motion(ctx, reduced);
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
        self.next_request();
        if active {
            self.send_waiting(ctx);
        }
        self.start_invitation();
        if !self.contact.is_open() || self.terminal_visible {
            self.open_after_chat = None;
        }
        let resume = if active && self.pending.is_none() {
            self.resume_view.take()
        } else {
            None
        };
        match resume {
            // Show local Tasks immediately, even during a VPS rebuild. Each
            // project will recheck its own current grants in the background.
            Some(ResumeView::Home | ResumeView::Project(ProjectPage::Tasks)) => {
                self.open_phone_tasks()
            }
            Some(ResumeView::Project(page)) => self.open_services(page, true),
            Some(view @ ResumeView::Terminal { .. }) => {
                if let Some(host) = self.active.clone() {
                    self.run(Operation::Resume(host, view));
                }
            }
            // The page shows what this phone kept, and stays usable.
            Some(view) => {
                if let Some(host) = self.active.clone() {
                    self.run_quietly(Operation::Resume(host, view));
                }
            }
            _ => {}
        }
        if let Some(terminal) = &self.terminal
            && (self.terminal_visible || self.contact.is_open())
        {
            terminal.keep_view(self.terminal_visible);
        }
        // The keyboard covers the tabs, so a page has the room above it.
        #[cfg(target_os = "android")]
        let typing = navigation::android_keyboard_open(&self.android);
        #[cfg(target_os = "ios")]
        let typing = self.keyboard.is_open();
        let edges = self.edges(ctx, typing);
        set_edges(ctx, edges);
        if active
            && !typing
            && self.account.is_some()
            && self.active.is_some()
            && !self.replacing_group
        {
            let selected = if self.terminal_visible {
                navigation::Tab::Agents
            } else if self.geni.open {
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
            let available = self.project_access(Instant::now());
            let input = self.tab_input(ctx);
            let state = navigation::TabState {
                projects: available,
                geni: self.geni.available(),
                counts: badges::Counts::current(self),
            };
            let tab = self
                .navigation
                .get_or_insert_with(|| navigation::Navigation::new(ctx))
                .show(ctx, edges.bottom, selected, input, state);
            if let Some(tab) = tab {
                self.select_tab(ctx, tab);
            }
        } else if let Some(navigation) = self.navigation.as_mut() {
            navigation.clear_pending();
        }
        let mut status = ctx.viewport_rect();
        status.max.y = ctx.content_rect().top() + edges.top;
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("status-bar"),
        ))
        .with_clip_rect(status)
        .rect_filled(status, 0.0, egui::Color32::from_rgb(39, 40, 62));
        let first_use = !self.terminal_visible
            && (self.account.is_none()
                || self.replacing_group
                || self.devices.is_empty() && !matches!(self.project, Some(Project::Tasks)));
        let colors = togle_native_terminal::theme::palette(&ctx.style().visuals);
        let session = self.shows_session(ctx);
        let fill = if !first_use && (session || self.geni.open) {
            colors.surface
        } else {
            colors.bg
        };
        // Every page keeps its own space at both sides.
        let panel = egui::CentralPanel::default().frame(egui::Frame::NONE.fill(fill));
        panel.show(ctx, |ui| {
            ui.add_space(edges.top);
            if !active {
                return;
            }
            if let Some(terminal) = self.terminal.as_mut().filter(|_| self.terminal_visible) {
                #[cfg(target_os = "android")]
                let clipboard = clipboard::Clipboard(&self.android);
                #[cfg(target_os = "ios")]
                let clipboard = clipboard::Clipboard;
                let host_name = self.agents.host(terminal.device());
                let task_action = if self.pending.is_none() || self.refresh_in_background {
                    terminal.task_action(ctx, self.personal_tasks.as_ref())
                } else {
                    None
                };
                let from_chat = self.contact.is_open();
                let pressed = thread_page(ui, |ui| {
                    terminal.show(ui, clipboard, host_name, from_chat, task_action)
                });
                match pressed {
                    Some(ViewAction::Ended) => {
                        let (host, task) = terminal.session();
                        self.leave_terminal();
                        self.leave_chat();
                        if self.active.as_ref() == Some(&host) {
                            let view = if task.can_read {
                                ResumeView::Chat(task.key)
                            } else {
                                ResumeView::Agents
                            };
                            self.run(Operation::Resume(host, view));
                        }
                    }
                    Some(ViewAction::Task(action)) => {
                        let (host, task) = terminal.session();
                        self.session_task(ctx, host, task, action);
                    }
                    Some(ViewAction::Chat) => {
                        let (host, task) = terminal.session();
                        self.leave_terminal();
                        self.open_conversation(&host, &task.key);
                        ctx.request_repaint();
                    }
                    Some(ViewAction::Back) => self.leave_terminal(),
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
            // Keep the account switcher on top-level pages. A session and
            // Ask Geni each provide their own navigation and identity bar.
            if !session
                && !self.geni.open
                && self
                    .onboarding
                    .workspace_header(ui, workspace_name(), self.account.as_deref())
            {
                self.account_open = true;
            }
            if self.account_open
                && let Some(email) = &self.account
            {
                let density = Density::Touch;
                let id = egui::Id::new("phone-account");
                let sheet = dialog(ui.ctx(), id, density, |ui| {
                    Words::Heading.show(ui, density, "Togle account");
                    Words::Note.show(ui, density, "Email");
                    Words::Title.show(ui, density, email);
                    if let Some(error) = &self.error {
                        Words::Problem.show(ui, density, error);
                    }
                    let label = if self.signing_out {
                        "Signing out…"
                    } else {
                        "Sign out"
                    };
                    let ready = self.pending.is_none();
                    let answers = Answers::new(label, ButtonStyle::Secondary).cancel("Close");
                    answers.enabled(ready).show(ui, density)
                });
                if sheet.inner == Some(Pressed::Confirm) {
                    self.run(Operation::SignOut);
                }
                let close = sheet.inner == Some(Pressed::Cancel) || sheet.should_close();
                if close && !self.signing_out {
                    self.account_open = false;
                }
            }
            if self.geni.open {
                let vault = Vault::new(self.store.clone());
                if let Some(command) =
                    self.geni
                        .show(ui, &vault, &self.agents, self.pending.is_some())
                {
                    self.run_geni(ctx, command);
                } else if self.account.is_some()
                    && !self.account_open
                    && !self.replacing_group
                    && self.geni.available()
                    && self.pending.is_none()
                    && !ctx.input(|input| input.pointer.any_down() || input.pointer.any_released())
                {
                    // The user's control gets the first opportunity to use the
                    // connection. A scheduled refresh must not swallow the tap.
                    if let Some(command) = self.geni.next() {
                        self.run_geni(ctx, command);
                    } else if let Some(host) = self.geni.live_host()
                        && let Some(device) = self.agents.poll_host(host, Instant::now())
                    {
                        self.refresh_agent_report(device);
                    }
                }
                ctx.request_repaint_after(Duration::from_millis(250));
                return;
            }
            if ACCOUNT.is_none() || PUBLIC.is_none() || RELAY.is_none() {
                ui.label("This build needs the account and relay configuration.");
                return;
            }
            if session {
                thread_page(ui, |ui| {
                    if let Some(error) = &self.error {
                        task_review::page_problem(ui, error);
                    }
                    if matches!(self.project, Some(Project::Tasks)) {
                        self.show_phone_tasks(ui, frame);
                    } else {
                        self.show_chat(ui, frame);
                    }
                });
                return;
            }
            let interactive = self.pending.is_none() || self.refresh_in_background;
            let opens = matches!(self.view_request, Some(ResumeView::Project(_)));
            let starts = self.new_session && self.agent_setup_allowed;
            if self.project.is_none() && !opens && !starts {
                ui.add_enabled_ui(interactive, |ui| self.show_agents(ui));
                return;
            }
            egui::Frame::NONE.inner_margin(8).show(ui, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                let has_form = self.new_session && self.agent_setup.is_some();
                if !interactive && !has_form {
                    ui.spinner();
                }
                ui.add_enabled_ui(interactive, |ui| {
                    if matches!(self.project, Some(Project::Tasks)) {
                        self.show_phone_tasks(ui, frame);
                    } else if self.project.is_some() {
                        self.show_project(ui);
                    } else if !opens {
                        self.show_agents(ui);
                    }
                });
                // Keep profile buttons stationary while the host refreshes.
                if !interactive && has_form {
                    ui.spinner();
                }
            });
        });
        if let Some(viewer) = &mut self.picture {
            if !active
                || !viewer.offered(
                    self.active.as_deref(),
                    self.chat.as_ref(),
                    self.history.page(),
                    self.picture_drafts.as_ref(),
                )
                || viewer.show(ctx)
            {
                self.picture = None;
            } else if let Some(wanted) = viewer.wants() {
                if let Some(picture) = self.pictures.source(wanted) {
                    viewer.take(ctx, picture);
                } else if self.pending.is_none()
                    && let Some(request) = viewer.start()
                {
                    self.run_quietly(Operation::Picture(request));
                }
            }
        }
        if let Some(text) = clipboard::take_text(ctx) {
            #[cfg(target_os = "android")]
            let board = clipboard::Clipboard(&self.android);
            #[cfg(target_os = "ios")]
            let board = clipboard::Clipboard;
            if active && let Err(error) = board.copy(&text) {
                self.error = Some(error.to_string());
            }
        }
        // Drawing can submit a new operation after poll() has consumed the
        // previous result. Keep polling even when that frame had no new touch
        // input, e.g. a queued action just released by a background refresh.
        if active {
            self.show_invitation(ctx, frame);
        }
        if self.pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        #[cfg(target_os = "android")]
        {
            if active && togle_native_terminal::ui::take_back(ctx) {
                self.leave_tab(ctx);
            }
            self.keyboard.show_again(&self.android, ctx);
            self.report_reload_state(ctx);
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
            crate::android_appearance::register(&context.egui_ctx);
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
