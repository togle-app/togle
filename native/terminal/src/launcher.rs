use crate::{
    Window,
    notes::{self, Tone},
};
use anyhow::{Result, bail};
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    mishap::{Mishap, Next},
    pages::tree::Filter,
    ui::Symbol,
    view::{self, Look, btn, col, empty, icon},
};
use togle_session::{Action, AgentDirectory, LocalSetup, Reply, Session};

mod account_agent;
mod accounts;
mod agent;
mod agent_settings;
mod agents;
mod around;
pub(crate) mod asked;
mod automation;
mod chrome;
mod computers;
mod desk;
mod dev_reload;
mod devices;
mod focus;
mod geni;
mod goals;
mod install_lines;
mod jump;
pub(crate) mod keys;
mod mishap;
mod new_session;
mod over;
mod person;
mod places;
mod plans;
mod previous;
mod recover;
pub(crate) mod refresh;
mod services;
mod sessions;
mod settings;
mod shortcuts;
pub(crate) mod steady;
mod task_agent;
mod tasks;
mod team;
mod today;
#[cfg(test)]
mod tour;
#[cfg(test)]
pub(crate) use tour::listen;
mod unseen;
mod usage;
use desk::Desk;
pub(crate) use unseen::raise_open_window;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Page {
    Today,
    Tasks,
    Inbox,
    Meetings,
    Devices,
    Teams,
    /// The terminal of an agent.
    Agents,
    /// The same with the list of all sessions beside it. In a narrow window
    /// there is only the list.
    Sessions,
    /// The settings. They lie over the page that was open before.
    AiConnection,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    General,
    Connection,
    Tools,
    Devices,
    Geni,
    Agents,
    Terminals,
    Usage,
    Voice,
    Keys,
    Updates,
}

/// How often the list of sessions is read again.
const LISTS: Duration = Duration::from_secs(2);
const LOOKS_ONLY: &str =
    "An agent opened this window, so it can only look. Open Togle yourself to make changes.";

pub struct Launcher {
    client: Client,
    generation: u64,
    sessions: Vec<Session>,
    desk: Desk,
    /// The agent that was in front when the app closed.
    last: desk::Last,
    /// Which sessions the wide list shows.
    filter: Filter,
    session_search: String,
    agents: agents::AgentList,
    usage: usage::UsagePane,
    page: Page,
    /// The last page that was not the settings.
    behind: Page,
    around: around::Around,
    /// Geni sessions, their page and their dialogs.
    leading: team::Leading,
    partners: sessions::Partners,
    jump: Option<jump::Open>,
    plans: crate::plans::Plans,
    keys: keys::Keys,
    /// The edge of the window that someone took hold of.
    #[cfg(windows)]
    edge: Option<egui::ResizeDirection>,
    tasks: crate::tasks::TaskPanel,
    previous_tasks: previous::PreviousTasks,
    host_update: crate::host_update::HostUpdate,
    geni: crate::geni::Geni,
    inbox: crate::services::ServicePanel,
    meetings: crate::services::ServicePanel,
    preparation: crate::meetings::Preparation,
    /// What an Inbox agent said before, on its way to its chat.
    past: Option<accounts::PastRead>,
    /// An "Open terminal" that is on its way, or whose conversation is gone.
    asked_account: Option<recover::Asked>,
    /// The account agent that the window opened.
    account_agents: account_agent::AccountAgents,
    /// Why "Open terminal" opened nothing, until someone closes the line.
    check_note: Option<String>,
    quick_task: crate::quick_task::QuickTask,
    shortcuts: shortcuts::Shortcuts,
    devices: crate::devices::Devices,
    paired: crate::devices::PairedSessions,
    voice: Option<crate::voice::Voice>,
    voice_started: bool,
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
    #[cfg(windows)]
    window_lifecycle: crate::tray::WindowLifecycle,
    #[cfg(target_os = "linux")]
    desktop_alerts: Option<crate::desktop_linux::DesktopAlerts>,
    #[cfg(target_os = "macos")]
    desktop_menu: Option<crate::desktop_macos::DesktopMenu>,
    settings: settings::Settings,
    settings_jump: Option<SettingsSection>,
    reload_request: Option<PathBuf>,
    reload_after: Option<Instant>,
    geometry: Option<dev_reload::Geometry>,
    refreshed: Option<Instant>,
    /// When the window asked a host that waits whether it goes on.
    asked_host: Option<Instant>,
    reads: refresh::Window,
    session_read: refresh::Pending,
    /// The setup and the other agents, while one installs.
    install_reads: (refresh::Watch, refresh::Watch),
    /// Smooths what an older host says about its agents.
    steady: steady::Steady,
    looks: task_agent::Looks,
    today: today::TodayPage,
    goals: goals::GoalsState,
    /// The computer that someone came to Devices for.
    device_in_front: Option<String>,
    /// What the host still works on for this window.
    asked: asked::Asked,
    /// What the window keeps while nobody sees it.
    sight: unseen::Sight,
    /// When it last looked for a request of another program.
    looked: Option<Instant>,
    wanted: refresh::Pending,
    checked_compatibility: Option<Instant>,
    setup: LocalSetup,
    directory: AgentDirectory,
    agent_settings: agent_settings::AgentSettings,
    program: String,
    arguments: String,
    folder: String,
    error: Option<String>,
    mishap: Mishap,
}

impl Launcher {
    pub fn connect(
        ghostty: PathBuf,
        endpoint: PathBuf,
        update_record: Option<PathBuf>,
    ) -> Result<Self> {
        let mut client = Client::connect(&endpoint)?;
        let setup = match client.call(Action::LocalSetup) {
            Ok(Reply::LocalSetup(setup)) => setup,
            Err(_) if client.update_required() => LocalSetup::default(),
            Err(error) => return Err(error.into()),
            _ => bail!("Could not read local agents and profiles"),
        };
        let mut geni = crate::geni::Geni::default();
        geni.load_dock();
        let mut window = Self {
            client,
            generation: 0,
            sessions: Vec::new(),
            desk: Desk::new(ghostty, endpoint),
            last: desk::Last::load(),
            filter: Filter::All,
            session_search: String::new(),
            agents: agents::AgentList::load(),
            usage: usage::UsagePane::default(),
            page: Page::Today,
            behind: Page::Today,
            around: around::Around::load(),
            leading: team::Leading::default(),
            partners: sessions::Partners::default(),
            jump: None,
            plans: crate::plans::Plans::default(),
            keys: keys::Keys::default(),
            #[cfg(windows)]
            edge: None,
            tasks: crate::tasks::TaskPanel::default(),
            previous_tasks: previous::PreviousTasks::default(),
            host_update: crate::host_update::HostUpdate::new(update_record),
            geni,
            inbox: crate::services::ServicePanel::default(),
            meetings: crate::services::ServicePanel::default(),
            preparation: crate::meetings::Preparation::default(),
            past: None,
            asked_account: None,
            account_agents: Default::default(),
            check_note: None,
            quick_task: crate::quick_task::QuickTask::load(),
            shortcuts: shortcuts::Shortcuts::load(),
            devices: crate::devices::Devices::default(),
            paired: crate::devices::PairedSessions::default(),
            voice: None,
            voice_started: false,
            #[cfg(windows)]
            tray: None,
            #[cfg(windows)]
            window_lifecycle: crate::tray::WindowLifecycle::default(),
            #[cfg(target_os = "linux")]
            desktop_alerts: None,
            #[cfg(target_os = "macos")]
            desktop_menu: None,
            settings: settings::Settings::default(),
            settings_jump: None,
            reload_request: dev_reload::request(),
            reload_after: None,
            geometry: None,
            refreshed: None,
            asked_host: None,
            reads: Default::default(),
            session_read: Default::default(),
            install_reads: Default::default(),
            steady: steady::Steady::default(),
            looks: Default::default(),
            today: today::TodayPage::default(),
            goals: goals::GoalsState::default(),
            device_in_front: None,
            asked: Default::default(),
            sight: unseen::Sight::default(),
            looked: None,
            wanted: Default::default(),
            checked_compatibility: None,
            setup,
            directory: AgentDirectory::default(),
            agent_settings: agent_settings::AgentSettings::default(),
            program: String::new(),
            arguments: String::new(),
            folder: std::env::current_dir()?.display().to_string(),
            error: None,
            mishap: Mishap::default(),
        };
        window.restore_view();
        window.reload_directory();
        Ok(window)
    }

    fn refresh(&mut self) -> Result<()> {
        self.session_read.cancel();
        let reply = self.client.call(Action::List)?;
        self.apply_sessions(reply)?;
        self.agents.refresh(&mut self.client, &self.sessions);
        Ok(())
    }

    /// Opening a new session needs a current list. An already visible
    /// terminal can keep drawing while the host scans archived sessions.
    fn poll_sessions(&mut self, ctx: &egui::Context) -> Result<()> {
        self.follow_install();
        if let Some(last) = self.refreshed {
            let Some(result) =
                self.session_read
                    .poll(ctx, &mut self.client, last, refresh::Query::Sessions)
            else {
                return Ok(());
            };
            self.apply_sessions(result?)?;
            self.agents.observe(&self.sessions);
        } else {
            self.refresh()?;
        }
        Ok(())
    }

    /// While an agent installs, its progress comes with the setup.
    pub(super) fn follow_install(&mut self) {
        let (setup, directory) = &mut self.install_reads;
        if !self.setup.agents.iter().any(|agent| agent.installing) {
            setup.pause();
            directory.pause();
            return;
        }
        let every = std::time::Duration::from_secs(1);
        if let Some(Ok(Reply::LocalSetup(latest))) =
            setup.read(&mut self.client, every, || Action::LocalSetup)
        {
            self.setup = latest;
        }
        if self.client.supports_agent_directory()
            && let Some(Ok(Reply::AgentDirectory(latest))) =
                directory.read(&mut self.client, every, || Action::AgentDirectory)
        {
            self.directory = latest;
        }
    }

    fn apply_sessions(&mut self, reply: Reply) -> Result<()> {
        let Reply::Sessions(mut sessions) = reply else {
            bail!("Could not read running sessions")
        };
        if !self.client.knows_agent_states() {
            self.steady.settle(&mut sessions, Instant::now());
        }
        let all = self.with_account_agents(&sessions);
        self.desk.follow(&all);
        self.sessions = sessions;
        self.see();
        self.refreshed = Some(Instant::now());
        Ok(())
    }

    fn show_protocol_update(&mut self, ctx: &egui::Context) {
        let retry = view::page(ctx, |ui| {
            let p = view::colors(ui);
            let words = "Update Togle on this computer, then check again.";
            let mark = icon(Symbol::Refresh, 29.);
            let page = empty(p, mark, togle_session::UPDATE_REQUIRED, words)
                .kid(btn(p, Look::Primary, "Check again").on(()));
            let page = col().fill(p.paper).ink(p.body).kid(page);
            !view::show(ui, ui.max_rect(), page).actions.is_empty()
        });
        let interval = Duration::from_secs(2);
        ctx.request_repaint_after(interval);
        if retry
            || self
                .checked_compatibility
                .is_none_or(|last| last.elapsed() >= interval)
        {
            self.checked_compatibility = Some(Instant::now());
            if self.client.call(Action::HostInfo).is_ok() && !self.client.update_required() {
                self.checked_compatibility = None;
                self.desk.clear();
                self.refreshed = None;
                self.error = None;
                self.reload_setup();
                ctx.request_repaint();
            }
        }
    }

    /// The task box opens over any app, or closes with its draft in it.
    fn toggle_quick_task(&mut self) {
        self.quick_task.toggle();
        if self.quick_task.is_open() {
            self.error = None;
            self.reload_sessions();
        }
    }

    fn show_quick_task(&mut self, ctx: &egui::Context) -> Option<crate::quick_task::Destination> {
        let done = self.quick_task.show(
            ctx,
            &mut self.client,
            &self.sessions,
            &self.agents.names,
            &mut self.setup,
            &self.folder,
        );
        if self.quick_task.took_setup() {
            self.setup_is_new();
        }
        done
    }

    /// An agent of another computer comes to the front.
    fn suspend_local(&mut self) {
        self.leave_over();
        self.desk.suspend();
    }

    fn open(&mut self, requested: u64) -> Result<&mut Window> {
        crate::pane_sync::requested_pane(&self.sessions, requested)?;
        self.leave_over();
        self.paired.show_local();
        let window = self.desk.open(&self.sessions, requested)?;
        window.follow_archive(&self.agents.groups);
        Ok(window)
    }

    /// Someone chose this agent. Its terminal opens and takes the keyboard.
    fn enter(&mut self, ctx: &egui::Context, requested: u64) -> Result<()> {
        self.open(requested)?.enter(ctx, true);
        self.last.keep(self.desk.shown());
        Ok(())
    }

    fn open_task_terminal(&mut self, ctx: &egui::Context, id: u64) -> Result<()> {
        self.refresh()?;
        if !self
            .sessions
            .iter()
            .any(|row| row.id == id && row.agent_item())
        {
            bail!("The linked agent is no longer available.");
        }
        self.enter(ctx, id)
    }

    fn open_scheduled_session(&mut self, link: crate::jobs::RunSession) -> Result<()> {
        self.refresh()?;
        if !self.sessions.iter().any(|row| link.matches(row)) {
            bail!("This scheduled session is no longer available.");
        }
        if let Some(workspace) = &mut self.open(link.session)?.workspace {
            workspace.show_chat = true;
        }
        Ok(())
    }

    /// Reads the list again now. The last one stays until the new one is
    /// there, so no frame waits for it.
    fn list_again(&mut self) {
        self.refreshed = self.refreshed.and_then(|at| at.checked_sub(LISTS));
    }

    /// Keeps the sessions current behind a page that doesn't list them.
    fn refresh_sessions(&mut self, ctx: &egui::Context) {
        let every = LISTS;
        if self.refreshed.is_none_or(|at| at.elapsed() >= every)
            && let Err(error) = self.poll_sessions(ctx)
        {
            self.error = Some(error.to_string());
            self.refreshed = Some(Instant::now());
        }
        ctx.request_repaint_after(every);
    }

    /// Voice typing starts with the window and does what its keys ask for.
    fn update_voice(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        use crate::voice::{Open, Page as Voice};
        if !std::mem::replace(&mut self.voice_started, true) {
            #[cfg(windows)]
            let window = crate::tray::WorkspaceWindow::of(frame);
            #[cfg(not(windows))]
            let window = Some(());
            #[cfg(not(windows))]
            let _ = frame;
            self.voice = window.and_then(|window| {
                crate::voice::Voice::start(ctx, self.desk.endpoint.clone(), window)
            });
        }
        let Some(voice) = &mut self.voice else {
            return;
        };
        let mut opens = voice.update(ctx, self.preparation.is_recording());
        opens.extend(voice.offer(ctx));
        for open in opens {
            match open {
                Open::QuickTask => self.toggle_quick_task(),
                Open::Settings(page) => {
                    self.geni.reveal_destination(ctx);
                    self.page = Page::AiConnection;
                    self.settings_jump = Some(match page {
                        Voice::Keys => SettingsSection::Keys,
                        Voice::Speech | Voice::Microphone => SettingsSection::Voice,
                    });
                }
            }
            ctx.request_repaint();
        }
    }

    /// Opens a session that the list has now. A fresh interactive launch can
    /// acquire its own keyboard once. A reply to an existing conversation must
    /// leave its writer alone.
    fn show_listed(
        &mut self,
        ctx: &egui::Context,
        id: u64,
        pid: u32,
        focus_cli: bool,
    ) -> Result<()> {
        if !self
            .sessions
            .iter()
            .any(|row| row.id == id && row.pid == pid && row.parent.is_none())
        {
            bail!("The session changed. Check Sessions before opening it again.")
        }
        let window = self.open(id)?;
        if focus_cli && window.master_process() == Some((pid, false)) {
            window.focus_cli();
            window.wants_keys.hold(ctx);
        }
        self.last.keep(self.desk.shown());
        Ok(())
    }

    /// The other agents of this computer. An older host doesn't know them.
    fn reload_directory(&mut self) {
        if self.client.supports_agent_directory()
            && let Ok(Reply::AgentDirectory(directory)) = self.client.call(Action::AgentDirectory)
        {
            self.directory = directory;
        }
    }
}

impl eframe::App for Launcher {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let comes = self.keys.begin(input);
        togle_native_terminal::view::pass_begins(ctx);
        // Dictated words wait too when the events do.
        if comes && let Some(voice) = &mut self.voice {
            voice.hook(ctx, input);
        }
        #[cfg(windows)]
        if let Some(edge) = chrome::take_edge(input) {
            self.edge = Some(edge);
        }
        // What someone typed right after they closed a dialog is for the
        // terminal that they see now. No other place gets it.
        togle_native_terminal::view::after_dialog(ctx, input, || {
            let focused = ctx.memory(|memory| memory.focused());
            let drawn = focused.is_some_and(|id| ctx.read_response(id).is_some());
            drawn && keys::terminal_types(ctx)
                || self.desk.expects_words(ctx)
                || self.paired.expects_words(ctx)
        });
        self.keys.watch(ctx, input);
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        togle_native_terminal::view::pass_begins(ctx);
        if self.keys.arrived() {
            ctx.request_repaint();
        }
        self.draw(ctx, frame);
        self.mishap.show(ctx);
        #[cfg(windows)]
        chrome::edge_cursor(ctx);
        togle_native_terminal::view::pass_is_whole(ctx);
    }

    fn frame_failed(&mut self, ctx: &egui::Context, in_a_row: u32) -> bool {
        self.keys.frame_failed(ctx, in_a_row, Instant::now());
        match self.mishap.next(in_a_row, Instant::now()) {
            Next::GoOn => {}
            Next::LeavePage => {
                self.leave_failing_page();
                self.keys.leave_page();
            }
            Next::End => {
                // The host still gets what was on its way.
                crate::parting::finish(Duration::from_secs(2));
                return false;
            }
        }
        true
    }
}

impl Launcher {
    fn draw(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.reads.prepare(ctx, &self.client);
        if let Some(geometry) = self.geometry.take() {
            geometry.apply(ctx);
        }
        #[cfg(windows)]
        if let Some(edge) = self.edge.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(edge));
        }
        if self.page != Page::AiConnection {
            self.behind = self.page;
            self.settings.open = false;
        }
        let quick = self.quick_task.is_open();
        self.settings.general.tell_windows(ctx, quick);
        self.desk.next_frame(ctx);
        self.paired.next_frame();
        self.looks.next_frame();
        #[cfg(any(windows, target_os = "macos"))]
        crate::desktop_motion::refresh(ctx);
        let unseen = self.is_unseen(ctx, frame);
        let terminal = self.in_view().has_terminal() && !self.covered();
        if !self.client.update_required() {
            self.geni.refresh(ctx, &mut self.client);
            if !terminal {
                self.paired
                    .finish_pending(ctx, &mut self.client, &self.desk.ghostty);
            }
        }
        // An answer that waits must not depend on the page that shows.
        self.preparation.collect(ctx, &mut self.client);
        self.meetings.settle(ctx, &mut self.client);
        self.inbox.settle(ctx, &mut self.client);
        self.serve_terminals(ctx);
        self.follow_account_agents(ctx);
        self.settle_asked(ctx);
        self.take_chosen();
        if !unseen && self.reload_when_clean(ctx) {
            return;
        }
        self.update_voice(ctx, frame);
        #[cfg(not(windows))]
        let tray_available = false;
        #[cfg(windows)]
        let (review, quick, tray_available) = {
            if self.tray.is_none() {
                let voice = self.voice.as_ref().map(crate::voice::Voice::remote);
                self.tray = crate::tray::Tray::new(ctx.clone(), frame, voice);
            }
            let tray_available = self.tray.as_ref().is_some_and(crate::tray::Tray::can_hide);
            let events = self
                .tray
                .as_mut()
                .map_or_else(crate::tray::Events::default, |tray| {
                    let general = &self.settings.general;
                    let about = general
                        .previews()
                        .then(|| self.geni.first_unread(&self.agents.names));
                    tray.poll(ctx, general.alerts(self.geni.unread()), about.flatten())
                });
            let capture = self.preparation.is_recording();
            if let Some(tray) = &mut self.tray {
                tray.recording(capture);
            }
            let requested = ctx.input(|input| input.viewport().close_requested());
            let leaving =
                events.quit || self.window_lifecycle.confirming || (requested && !tray_available);
            let warnings = crate::tray::QuitWarnings {
                capture,
                drafts: leaving && self.unfinished_area().is_some(),
                agents: leaving
                    && self
                        .sessions
                        .iter()
                        .any(|session| session.working && !session.ended),
                saving: match leaving {
                    true => self.saving(),
                    false => Vec::new(),
                },
            };
            let closing = self
                .window_lifecycle
                .update(ctx, tray_available, events.quit, warnings);
            match closing {
                crate::tray::Closing::Stay => {}
                crate::tray::Closing::Leave => {
                    if requested {
                        // A key held for dictation is released outside this window.
                        let _ = self.client.call(Action::ReleaseMicrophone);
                    }
                    self.look_away(ctx, true);
                    return;
                }
                crate::tray::Closing::StopRecording => {
                    if self.preparation.release_microphone(&mut self.client) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        self.look_away(ctx, true);
                        return;
                    }
                }
            }
            (events.review, events.quick, tray_available)
        };
        if self.client.update_required() {
            self.show_bare_bar(ctx, tray_available);
            self.show_protocol_update(ctx);
            return;
        }
        if self.generation != self.client.generation() {
            self.generation = self.client.generation();
            self.desk.clear();
            self.refreshed = None;
            self.agents.reconnected();
            self.partners = sessions::Partners::default();
            self.host_update.reset();
            self.geni.host_reconnected();
            self.error = None;
            self.reload_setup();
        }
        #[cfg(target_os = "linux")]
        let (review, quick) = self
            .desktop_alerts
            .get_or_insert_with(|| crate::desktop_linux::DesktopAlerts::new(ctx.clone()))
            .poll(ctx, self.settings.general.alerts(self.geni.unread()));
        #[cfg(target_os = "macos")]
        let (review, quick) = {
            if self.desktop_menu.is_none() {
                self.desktop_menu = crate::desktop_macos::DesktopMenu::new(ctx.clone());
            }
            self.desktop_menu
                .as_mut()
                .map_or((false, false), |menu| menu.poll(ctx, self.geni.unread()))
        };
        #[cfg(any(windows, target_os = "linux"))]
        self.notification(ctx, review);
        #[cfg(target_os = "macos")]
        if review {
            self.geni.open = true;
        }
        self.agents
            .poll_group_edit(ctx, &mut self.client, &mut self.paired);
        if quick
            || ctx.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::F10,
                )
            })
        {
            self.toggle_quick_task();
        }
        self.take_requests(ctx);
        self.agents
            .poll_groups(ctx, &mut self.client, &self.sessions);
        if let Some(destination) = self.show_quick_task(ctx) {
            self.geni.reveal_destination(ctx);
            self.page = Page::Agents;
            self.error = None;
            match destination {
                crate::quick_task::Destination::Created { id, pid, task } => {
                    self.open_created_task(ctx, id, pid, task);
                }
                crate::quick_task::Destination::Local { id, pid, launched } => {
                    let visit = asked::Visit {
                        id,
                        pid,
                        focus: launched,
                        chat: None,
                    };
                    self.visit(ctx, visit);
                }
                crate::quick_task::Destination::Paired {
                    device,
                    task,
                    receipt,
                } => self.open_delivered_remote(device, task, receipt),
            }
            ctx.request_repaint();
        }
        if !unseen {
            if self.client.looks_only() {
                notes::below(ctx, "looks-only", Tone::Warn, LOOKS_ONLY, notes::NONE);
            }
            self.show_window(ctx, tray_available);
        }
    }
}
