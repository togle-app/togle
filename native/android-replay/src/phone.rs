#[path = "phone/chat.rs"]
mod chat;
mod chat_draft;
mod checks;
use chat::Contact;
use chat_draft::{ChatDraft, Drafts, OutgoingReply};
#[path = "phone/connection.rs"]
mod connection;
#[path = "phone/dispatch.rs"]
mod dispatch;
#[path = "phone/drafts.rs"]
mod drafts;
mod failed;
#[path = "phone/first_use.rs"]
mod first_use;
mod focus;
#[path = "phone/look.rs"]
mod look;
#[path = "phone/session_bar.rs"]
mod session_bar;
#[path = "phone/task_page.rs"]
mod task_page;
mod team;
#[path = "phone/terminal_page.rs"]
mod terminal_page;
use connection::{chat_update, connect_device, remote_operation};
#[path = "phone/accounts.rs"]
mod accounts;
#[path = "phone/agents.rs"]
mod agents;
#[path = "phone/attachment.rs"]
mod attachment;
mod clipboard;
mod computers;
#[cfg(target_os = "android")]
#[path = "phone/dev_reload.rs"]
mod dev_reload;
mod devices;
#[path = "phone/geni.rs"]
mod geni;
mod goals;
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
use projects::{ProjectPage, read_project};
#[path = "phone/device_name.rs"]
mod device_name;
#[path = "live_terminal.rs"]
mod live_terminal;
#[path = "phone/navigation.rs"]
mod navigation;
#[cfg(target_os = "android")]
mod network;
#[path = "phone/new_session.rs"]
mod new_session;
#[path = "phone/onboarding.rs"]
mod onboarding;
#[path = "phone/pairing.rs"]
mod pairing;
#[path = "phone/picture.rs"]
mod picture;
mod plan;
#[cfg(target_os = "android")]
#[path = "phone/scanner.rs"]
mod scanner;
mod services;
#[path = "phone/settings.rs"]
mod settings;
#[path = "phone/task_feeds.rs"]
mod task_feeds;
#[path = "phone/tasks.rs"]
mod task_list;
mod today;
#[cfg(all(test, target_os = "android"))]
mod tour;
#[cfg(target_os = "android")]
mod vault;
#[cfg(target_os = "ios")]
#[path = "phone/vault_ios.rs"]
mod vault;

use anyhow::{Context, Result};
use eframe::egui;
use live_terminal::LiveTerminal;
use std::collections::BTreeMap;
#[cfg(target_os = "android")]
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use togle_native_reach::PictureSubmission;
use togle_native_reach::{
    DeviceAction, DeviceChat, DeviceKind, DeviceReader, DeviceTask, DeviceTasks, Invitation,
    ProjectInboxItem, ProjectTasks, Way,
};
use togle_native_terminal::{
    mishap::Mishap,
    theme::Palette,
    ui::{Edges, set_edges, thread::thread_page},
    view,
};
use togle_session::{DeviceAgentRequest, DeviceAgentResult, DeviceMeetingResult, group_reports};
use vault::{Record, Vault};
#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;
use zeroize::Zeroizing;

const ACCOUNT: Option<&str> = option_env!("TOGLE_NATIVE_ACCOUNT_URL");
const PUBLIC: Option<&str> = option_env!("TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY");
const RELAY: Option<&str> = option_env!("TOGLE_NATIVE_RELAY_URL");
const DRAFT_LIMIT: usize = 32;
// The earlier Beta app, made with Expo, saved its pairing for these two services.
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
    Project(String, group_reports::Page),
    Inbox(String, togle_session::DeviceInboxRequest),
    TaskFeed(String, bool, Option<String>),
    TaskChange(String, task_feeds::Edit),
    Agent(String, DeviceAgentRequest),
    /// Reads or changes the goals of a computer.
    Plans(String, Box<togle_session::plans::Command>),
    /// The agents of a computer, for the review of a new goal.
    PlanSetup(String),
    PrepareMeeting(String, togle_session::group_reports::Preparation),
    ChangeMeeting(String, togle_session::planner::phone::DeviceMeetingChange),
    GeniDiscover(String),
    Geni(String, togle_session::DeviceGeniRequest),
    GeniPage(String, geni::Page),
    ServiceSetup(togle_native_terminal::ui::assistant::setup::Query),
    Chat(String, String),
    EarlierChat(String, String, String),
    /// The runs of a schedule before the ones in the last report.
    EarlierRuns(String, togle_session::schedules::RunsQuery),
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
            | Self::Plans(host, _)
            | Self::PlanSetup(host)
            | Self::PrepareMeeting(host, _)
            | Self::ChangeMeeting(host, _)
            | Self::GeniDiscover(host)
            | Self::Geni(host, _)
            | Self::GeniPage(host, _)
            | Self::Chat(host, _)
            | Self::EarlierChat(host, _, _)
            | Self::EarlierRuns(host, _)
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
        /// What another Togle service has on this phone.
        elsewhere: Option<togle_session::Elsewhere>,
        recovery_failed: bool,
    },
    CodeSent,
    /// Someone needed the connection for another device.
    GaveWay,
    Sessions(String, DeviceTasks),
    Project(
        String,
        group_reports::Page,
        DeviceTasks,
        Option<group_reports::Report>,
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
    /// A computer answered what this phone asked it to add.
    TaskAdded(
        String,
        Box<togle_session::ProjectTaskAdd>,
        togle_session::ProjectTaskAddResult,
    ),
    Inbox(
        String,
        togle_session::DeviceInboxRequest,
        togle_session::DeviceInboxResult,
    ),
    Agent(DeviceAgentResult),
    Plans(String, Box<togle_session::plans::Answer>),
    PlanSetup(String, Box<DeviceAgentResult>),
    MeetingPreparation(String, DeviceMeetingResult),
    MeetingChange(String, togle_session::planner::phone::DeviceMeetingChanged),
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
    EarlierRuns(String, u64, Option<togle_session::schedules::Runs>),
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
    #[cfg(target_os = "android")]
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
    /// When the running request started. Its answer may rest on rights that
    /// ended while the app was away.
    request_generation: u32,
    resume_view: Option<ResumeView>,
    store: PathBuf,
    pending: Option<Receiver<Answer>>,
    /// The device that the running request goes to.
    asked: Option<String>,
    /// Since when it looks at a list there, and how it gives way.
    look: Option<(Instant, Way)>,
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
    /// The checks of background agents, which Scheduled lists.
    checks: checks::Checks,
    task_feeds: task_feeds::Feeds,
    agents: agents::Agents,
    /// The open page. Without one the phone shows the list of sessions. A
    /// conversation or a terminal can stand over either of them.
    project: Option<ProjectPage>,
    today: today::TodayPage,
    goals: goals::Goals,
    /// The computer that someone chose on Today comes first on Devices.
    device_in_front: Option<String>,
    inbox: inbox::Inbox,
    meetings: meetings::Agenda,
    navigation: navigation::Navigation,
    #[cfg(target_os = "android")]
    network: network::Network,
    geni: geni::Panel,
    geni_generation: Option<u32>,
    /// The Geni sessions of the computer that Ask Geni asks.
    team: team::Team,
    /// Ask Geni over the Inbox or the Calendar as a whole.
    accounts: accounts::Accounts,
    view_request: Option<ResumeView>,
    /// The computer and the session that the running request is about.
    chat_request: Option<(String, String)>,
    checking_agent_setup: bool,
    /// The running request sends a calendar change.
    changing_meeting: bool,
    /// The sheet that starts an agent, over the list of sessions.
    new_session: Option<new_session::NewSession>,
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
    /// The output of a terminal on its way into a draft.
    terminal_output: chat::Handing,
    /// This phone changed something in the conversation since its last report.
    needs_refresh: bool,
    terminal: Option<LiveTerminal>,
    terminal_visible: bool,
    focus: Option<focus::Focus>,
    /// The streams that end. The next one waits for them.
    leaving: Vec<live_terminal::Stream>,
    onboarding: onboarding::Forms,
    account_open: bool,
    /// The page that the settings show.
    settings: togle_native_terminal::pages::settings::Place,
    settings_show: settings::Whose,
    prefs: settings::Prefs,
    /// What the Togle account includes, while its page is open.
    plan: plan::Plan,
    invite: Option<invite::Invitation>,
    signing_out: bool,
    replacing_group: bool,
    membership_saved: bool,
    error: Option<String>,
    mishap: Mishap,
}

impl Phone {
    #[cfg(target_os = "android")]
    fn new(android: AndroidApp, ctx: &egui::Context) -> Result<Self> {
        let store = android
            .internal_data_path()
            .context("Android did not provide app storage")?
            .join(if device_channel() == "dev" {
                "devices"
            } else {
                "native-devices"
            });
        look::restore(&store, ctx);
        Ok(Self::restore(store, android))
    }

    #[cfg(target_os = "ios")]
    pub fn new(ctx: &egui::Context) -> Result<Self> {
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
        look::restore(&store, ctx);
        Ok(Self::restore(store, observer))
    }

    fn restore(
        store: PathBuf,
        #[cfg(target_os = "android")] android: AndroidApp,
        #[cfg(target_os = "ios")] activity_observer: crate::foreground::Observer,
    ) -> Self {
        #[cfg(target_os = "android")]
        device_name::detect(&android);
        #[cfg(target_os = "ios")]
        device_name::detect();
        let prefs = settings::Prefs::read(&store);
        // A new activity starts with the look of the phone.
        #[cfg(target_os = "android")]
        if prefs.app != Default::default() {
            prefs.app.apply(&android);
        }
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
            request_generation: 0,
            resume_view: None,
            store,
            pending: None,
            asked: None,
            look: None,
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
            checks: Default::default(),
            task_feeds: task_feeds::Feeds::default(),
            agents: agents::Agents::default(),
            project: Some(ProjectPage::Today),
            today: Default::default(),
            goals: Default::default(),
            device_in_front: None,
            inbox: inbox::Inbox::default(),
            meetings: meetings::Agenda::default(),
            navigation: Default::default(),
            #[cfg(target_os = "android")]
            network: Default::default(),
            geni: geni::Panel::default(),
            geni_generation: None,
            team: Default::default(),
            accounts: Default::default(),
            view_request: None,
            chat_request: None,
            checking_agent_setup: false,
            changing_meeting: false,
            new_session: None,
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
            terminal_output: Default::default(),
            needs_refresh: false,
            terminal: None,
            terminal_visible: false,
            focus: None,
            leaving: Vec::new(),
            onboarding: onboarding::Forms::new(phone_name()),
            account_open: false,
            settings: Self::first_settings(),
            settings_show: Default::default(),
            prefs,
            plan: Default::default(),
            invite: None,
            signing_out: false,
            replacing_group: false,
            membership_saved: false,
            error: None,
            mishap: Mishap::default(),
        };
        if ACCOUNT.is_some() && PUBLIC.is_some() && RELAY.is_some() {
            app.run(Operation::Status);
        }
        app
    }

    fn observe_foreground(&mut self, ctx: &egui::Context) -> bool {
        let generation = crate::foreground::generation();
        if generation != self.foreground_generation {
            let unsent = self.outbox.away();
            self.unsent(unsent);
            self.open_after_chat = None;
            self.inbox.away();
            self.meetings.leave();
            self.task_feeds.ask_again();
            self.agents.ask_again();
            self.services.returns();
            self.navigation.clear_pending();
            self.geni.suspend();
            self.picture = None;
            if self.active.is_some() {
                if self.resume_view.is_none() && !self.geni.open && !self.replacing_group {
                    // Every page reads its computers again by itself.
                    self.resume_view = self.terminal_view().or_else(|| {
                        let open = self.contact.of();
                        let open = open.filter(|_| self.project != Some(ProjectPage::Tasks));
                        let open = open.map(|(_, task)| ResumeView::Chat(task.to_owned()));
                        self.view_request.clone().or(open)
                    });
                }
                if self.terminal_visible {
                    self.rest_terminal(ctx);
                }
                if self.drafts_changed.is_some() {
                    self.checkpoint_drafts();
                }
                // Someone reads on where they were, and the page asks for what
                // changed since then.
                self.contact.remembered();
            }
            // A frame that fails before this does all of it once more.
            self.foreground_generation = generation;
        }
        generation.is_multiple_of(2)
    }

    /// A conversation, a terminal or the page of a task that an agent works
    /// on is open.
    fn shows_session(&self, ctx: &egui::Context) -> bool {
        let tasks = self.project == Some(ProjectPage::Tasks);
        self.terminal_visible
            || !self.geni.open && (self.contact.is_open() && !tasks || self.reviewed(ctx).is_some())
    }

    /// A private conversation of the Inbox is open, which looks like Ask Geni
    /// and takes the whole screen too.
    fn asks_agent(&self, ctx: &egui::Context) -> bool {
        self.project == Some(ProjectPage::Inbox)
            && self.inbox.talks()
            && !self.geni.open
            && !self.shows_session(ctx)
            && !self.shows_geni_session()
    }

    /// Ask Geni, the choice of a Geni session for a task or a private
    /// conversation of the Inbox takes the whole screen.
    fn covered(&self, ctx: &egui::Context) -> bool {
        let chooses = self.project == Some(ProjectPage::Tasks)
            && !self.terminal_visible
            && self.team.chooses();
        self.geni.open || chooses || self.asks_agent(ctx)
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

impl Phone {
    /// What the page has at its top, which goes on behind the clock.
    fn top_color(&self, ctx: &egui::Context, p: &Palette) -> egui::Color32 {
        let list = match self.project {
            None => true,
            Some(ProjectPage::Inbox) => !self.inbox.reading() && self.inbox.selected().is_none(),
            Some(ProjectPage::Tasks) => !task_list::opened(ctx, self.personal_tasks.as_ref()),
            Some(_) => false,
        };
        if list { p.list } else { p.paper }
    }

    /// The pages say what went wrong in a note, because no line of theirs has
    /// a place for it. The sessions have one.
    fn show_problem(&mut self, ctx: &egui::Context, covered: bool) {
        if covered || self.geni.open || self.account_open {
            return;
        }
        if self.project.is_none() {
            self.team.show_notice(ctx);
            return;
        }
        if let Some(problem) = &self.error {
            let seen = view::toast(ctx, true, problem, None, ());
            if !seen.actions.is_empty() {
                self.error = None;
            }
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
        view::pass_begins(ctx);
        self.keyboard
            .apply(&self.android, ctx, input, self.terminal_visible);
        crate::android_back::apply(ctx, input);
    }

    #[cfg(target_os = "ios")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        view::pass_begins(ctx);
        self.keyboard.apply(ctx, input);
    }

    fn frame_failed(&mut self, ctx: &egui::Context, in_a_row: u32) -> bool {
        self.goes_on(ctx, in_a_row)
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // egui can draw a frame twice, and the hook comes before both.
        view::pass_begins(ctx);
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
        if let Some(theme) = self.prefs.app.theme().or(theme)
            && theme != ctx.theme()
        {
            ctx.set_theme(theme);
        }
        let active = self.observe_foreground(ctx);
        if active {
            self.poll_picker(ctx);
        }
        self.check_hidden_terminal();
        self.poll(ctx);
        self.follow_new_session();
        // It asks seldom, so the reads of every frame don't crowd it out.
        if active {
            self.follow_geni_sessions();
        }
        self.next_request();
        if active {
            self.follow_schedule(ctx);
            self.follow_todos(ctx);
            self.follow_message(ctx);
            self.follow_goals(ctx);
            self.follow_profiles();
            self.send_waiting(ctx);
        }
        self.start_invitation();
        if !self.contact.is_open() || (self.terminal_visible && !self.awaits_terminal()) {
            self.open_after_chat = None;
        }
        let resume = if active && self.pending.is_none() {
            self.resume_view.take()
        } else {
            None
        };
        if self.resume_view.is_some()
            && let Some(host) = &self.active
        {
            self.needs_connection(host);
        }
        match resume {
            // A page shows what this phone knows at once, and reads its
            // computers meanwhile.
            Some(ResumeView::Home) => self.open_page(ProjectPage::Today),
            #[cfg(target_os = "android")]
            Some(ResumeView::Project(page)) => self.open_page(page),
            // The page shows what this phone kept, and stays usable.
            Some(view) => {
                if let Some(host) = self.active.clone() {
                    self.run_quietly(Operation::Resume(host, view));
                }
            }
            _ => {}
        }
        self.settle_terminal();
        self.follow_focus();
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
        #[cfg(target_os = "android")]
        let offline = self.is_offline(ctx);
        #[cfg(target_os = "ios")]
        let offline = false;
        if active
            && !typing
            && !offline
            && self.account.is_some()
            && self.active.is_some()
            && !self.replacing_group
        {
            self.count_requests();
            // Ask Geni and the pages like it take the whole screen, and so does
            // a terminal in the focus mode. The button of each leads back.
            let clicked = match self.covered(ctx) || self.focused() {
                true => None,
                false => self.show_strip(ctx, edges.bottom),
            };
            let input = self.tab_input(ctx);
            if let Some(tab) = self.navigation.resolve(input, clicked) {
                self.select_tab(ctx, tab);
            }
        } else {
            self.navigation.clear_pending();
        }
        let first_use = !self.terminal_visible
            && (self.account.is_none()
                || self.replacing_group
                || self.devices.is_empty() && self.project != Some(ProjectPage::Tasks));
        let colors = togle_native_terminal::theme::palette(&ctx.style().visuals);
        let session = self.shows_session(ctx);
        let on_today = self.project == Some(ProjectPage::Today)
            && !(session || self.geni.open || self.account_open);
        let dialogs = !self.mishap.hides_dialogs(on_today);
        let fill = if first_use || offline {
            colors.paper
        } else if self.covered(ctx) {
            colors.list
        } else if session || self.shows_geni_session() {
            colors.surface
        } else {
            self.top_color(ctx, colors)
        };
        // The page goes on behind the clock of the phone. The strip there
        // covers what scrolls up, and a dialog dims both.
        let mut status = ctx.viewport_rect();
        status.max.y = ctx.content_rect().top() + edges.top;
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("status-bar"),
        ))
        .with_clip_rect(status)
        .rect_filled(status, 0., fill);
        // Every page keeps its own space at both sides.
        let panel = egui::CentralPanel::default().frame(egui::Frame::NONE.fill(fill));
        panel.show(ctx, |ui| {
            ui.add_space(edges.top);
            if !active {
                return;
            }
            #[cfg(target_os = "android")]
            if offline {
                self.show_offline(ui);
                return;
            }
            if self.terminal_visible && self.terminal.is_some() {
                self.show_terminal(ui);
                return;
            }
            if first_use {
                self.show_onboarding(ui);
                return;
            }
            if self.account_open {
                self.show_settings(ui.ctx());
            }
            if self.geni.open || self.saw_decisions() {
                self.count_decisions();
            }
            // It ends above the phone's own bar.
            let mut room;
            let ui = if self.covered(ui.ctx()) {
                let mut place = ui.available_rect_before_wrap();
                place.max.y -= edges.bottom;
                room = ui.new_child(egui::UiBuilder::new().max_rect(place));
                &mut room
            } else {
                ui
            };
            if self.show_library(ui) || self.show_accounts(ui) {
                return;
            }
            if self.geni.open {
                let around = self.around_geni(ctx);
                let working = self.pending.is_some();
                let asked = self
                    .geni
                    .show(ui, &self.store, &self.agents, working, around);
                if let Some(command) = asked {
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
                self.show_overview(ctx);
                ctx.request_repaint_after(Duration::from_millis(250));
                return;
            }
            if ACCOUNT.is_none() || PUBLIC.is_none() || RELAY.is_none() {
                ui.label("This build of Togle can’t sign in or connect devices.");
                return;
            }
            if !session && self.shows_geni_session() {
                self.show_geni_session(ui);
                return;
            }
            if session {
                thread_page(ui, |ui| {
                    if let Some(error) = &self.error {
                        task_page::page_problem(ui, error);
                    }
                    if self.project == Some(ProjectPage::Tasks) {
                        self.show_phone_tasks(ui, frame);
                    } else {
                        self.show_chat(ui, frame);
                    }
                });
                return;
            }
            let interactive = self.pending.is_none() || self.refresh_in_background;
            match self.project {
                Some(ProjectPage::Today) => self.show_today(ui),
                Some(ProjectPage::Devices) => self.show_devices(ui),
                Some(ProjectPage::Inbox | ProjectPage::Meetings) => self.show_project(ui),
                Some(ProjectPage::Tasks) => {
                    ui.add_enabled_ui(interactive, |ui| self.show_phone_tasks(ui, frame));
                }
                None => {
                    ui.add_enabled_ui(interactive, |ui| self.show_agents(ui));
                }
            }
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
            // Both notes have the same place.
            if !self.mishap.show(ctx) {
                self.show_problem(ctx, session || first_use || offline);
            }
            if dialogs {
                self.show_invitation(ctx, frame);
            }
            if !offline {
                self.read_on(ctx);
            }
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
        view::pass_is_whole(ctx);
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
    failed::log_places();
    let options = crate::android_options(app.clone());
    let run = || {
        eframe::run_native(
            window_name(),
            options,
            Box::new(move |context| {
                context.egui_ctx.set_theme(egui::Theme::Light);
                togle_native_terminal::theme::apply(&context.egui_ctx);
                crate::android_appearance::register(&context.egui_ctx);
                Ok(Box::new(Phone::new(app, &context.egui_ctx)?))
            }),
        )
    };
    // The last panic ends here. The activity would write its text into the log,
    // and that can hold what someone wrote. It finishes either way.
    if let Ok(Err(error)) = catch_unwind(AssertUnwindSafe(run)) {
        log::error!("Could not open the native workspace: {error}");
    }
}

fn phone_name() -> &'static str {
    device_name::name()
}
