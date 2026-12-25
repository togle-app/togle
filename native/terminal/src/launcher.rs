use crate::Window;
use anyhow::{Result, bail};
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, AgentDirectory, LocalSetup, Provider, Reply, Session};

mod agent_settings;
mod agents;
mod chrome;
mod desk;
mod dev_reload;
mod geni;
mod install_lines;
mod new_session;
mod previous;
pub(crate) mod refresh;
mod shortcuts;
pub(crate) mod steady;
mod task_agent;
mod unseen;
mod usage;
use desk::Desk;
pub(crate) use unseen::raise_open_window;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Page {
    Agents,
    Tasks,
    Inbox,
    Meetings,
    AiConnection,
}

use togle_native_terminal::ui::SessionFilter;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    Agents,
    Connection,
    Devices,
    Terminals,
    Voice,
    Keys,
}

fn settings_card(ui: &egui::Ui) -> egui::Frame {
    let palette = togle_native_terminal::theme::palette(ui.visuals());
    egui::Frame::NONE
        .fill(palette.bg)
        .stroke(egui::Stroke::new(1.0_f32, palette.line))
        .corner_radius(14)
        .inner_margin(egui::Margin {
            left: 14,
            right: 14,
            top: 12,
            bottom: 9,
        })
        .outer_margin(egui::Margin {
            bottom: 10,
            ..Default::default()
        })
}

pub struct Launcher {
    client: Client,
    generation: u64,
    sessions: Vec<Session>,
    desk: Desk,
    /// The agent that was in front when the app closed.
    last: desk::Last,
    filter: SessionFilter,
    session_search: String,
    agents: agents::AgentList,
    usage: usage::UsagePane,
    page: Page,
    navigation: chrome::Navigation,
    tasks: crate::tasks::TaskPanel,
    previous_tasks: previous::PreviousTasks,
    host_update: crate::host_update::HostUpdate,
    geni: crate::geni::Geni,
    inbox: crate::services::ServicePanel,
    meetings: crate::services::ServicePanel,
    preparation: crate::meetings::Preparation,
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
    settings_jump: Option<SettingsSection>,
    reload_request: Option<PathBuf>,
    reload_after: Option<Instant>,
    geometry: Option<dev_reload::Geometry>,
    refreshed: Option<Instant>,
    session_read: refresh::Pending,
    /// Smooths what an older host says about its agents.
    steady: steady::Steady,
    looks: task_agent::Looks,
    /// What the window keeps while nobody sees it.
    sight: unseen::Sight,
    /// When it last looked for a request of another program.
    looked: Option<Instant>,
    checked_compatibility: Option<Instant>,
    setup: LocalSetup,
    directory: AgentDirectory,
    agent_settings: agent_settings::AgentSettings,
    local: bool,
    provider: Option<Provider>,
    /// The chosen agent that runs in a terminal without a Chat.
    terminal_agent: Option<String>,
    custom_program: bool,
    program: String,
    arguments: String,
    profile: Option<String>,
    edit: Option<(Option<String>, String)>,
    folder: String,
    error: Option<String>,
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
            filter: SessionFilter::All,
            session_search: String::new(),
            agents: agents::AgentList::load(),
            usage: usage::UsagePane::default(),
            page: Page::Tasks,
            navigation: chrome::Navigation::load(),
            tasks: crate::tasks::TaskPanel::default(),
            previous_tasks: previous::PreviousTasks::default(),
            host_update: crate::host_update::HostUpdate::new(update_record),
            geni,
            inbox: crate::services::ServicePanel::default(),
            meetings: crate::services::ServicePanel::default(),
            preparation: crate::meetings::Preparation::default(),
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
            settings_jump: None,
            reload_request: dev_reload::request(),
            reload_after: None,
            geometry: None,
            refreshed: None,
            session_read: Default::default(),
            steady: steady::Steady::default(),
            looks: Default::default(),
            sight: unseen::Sight::default(),
            looked: None,
            checked_compatibility: None,
            setup,
            directory: AgentDirectory::default(),
            agent_settings: agent_settings::AgentSettings::default(),
            local: true,
            provider: None,
            terminal_agent: None,
            custom_program: false,
            program: String::new(),
            arguments: String::new(),
            profile: None,
            edit: None,
            folder: std::env::current_dir()?.display().to_string(),
            error: None,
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
        if self.setup.agents.iter().any(|agent| agent.installing) {
            self.reload_setup()?;
        }
        Ok(())
    }

    fn apply_sessions(&mut self, reply: Reply) -> Result<()> {
        let Reply::Sessions(mut sessions) = reply else {
            bail!("Could not read running sessions")
        };
        if !self.client.knows_agent_states() {
            self.steady.settle(&mut sessions, Instant::now());
        }
        self.desk.follow(&sessions);
        self.sessions = sessions;
        self.see();
        self.refreshed = Some(Instant::now());
        Ok(())
    }

    fn show_protocol_update(&mut self, ctx: &egui::Context) {
        let retry = egui::CentralPanel::default()
            .show(ctx, |ui| {
                ui.heading(togle_session::UPDATE_REQUIRED);
                ui.label(
                    "Update Togle Native Dev so the app and host use the same session protocol.",
                );
                ui.button("Check again").clicked()
            })
            .inner;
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
                self.error = self.reload_setup().err().map(|error| error.to_string());
                ctx.request_repaint();
            }
        }
    }

    /// The task box opens over any app, or closes with its draft in it.
    fn toggle_quick_task(&mut self) {
        self.quick_task.toggle();
        if self.quick_task.is_open() {
            self.error = self.refresh().err().map(|error| error.to_string());
        }
    }

    fn show_quick_task(&mut self, ctx: &egui::Context) -> Option<crate::quick_task::Destination> {
        self.quick_task.show(
            ctx,
            &mut self.client,
            &self.sessions,
            &self.agents.names,
            &mut self.setup,
            &self.folder,
        )
    }

    fn suspend_local(&mut self) {
        self.desk.suspend();
    }

    fn open(&mut self, requested: u64) -> Result<&mut Window> {
        crate::pane_sync::requested_pane(&self.sessions, requested)?;
        self.paired.show_local();
        self.desk.open(&self.sessions, requested)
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

    /// Keeps the sessions current behind a page that doesn't list them.
    fn refresh_sessions(&mut self, ctx: &egui::Context) {
        let every = Duration::from_secs(2);
        if self.refreshed.is_none_or(|at| at.elapsed() >= every)
            && let Err(error) = self.refresh()
        {
            self.error = Some(error.to_string());
            self.refreshed = Some(Instant::now());
        }
        ctx.request_repaint_after(every);
    }

    fn show_settings(&mut self, ctx: &egui::Context) {
        let jump = self.settings_jump.take();
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("settings-sections")
                .show(ui, |ui| {
                    if ui.available_width() >= 630.0 {
                        ui.columns(2, |columns| {
                            self.show_account_settings(&mut columns[0], jump);
                            self.show_device_settings(&mut columns[1], jump);
                        });
                    } else {
                        self.show_account_settings(ui, jump);
                        self.show_device_settings(ui, jump);
                    }
                });
        });
    }

    fn show_account_settings(&mut self, ui: &mut egui::Ui, jump: Option<SettingsSection>) {
        #[cfg(target_os = "linux")]
        if let Some(alerts) = &mut self.desktop_alerts {
            settings_card(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.heading("Keys");
                alerts.quick_task_settings(ui);
            });
        }
        let agents = settings_card(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            self.host_update.show(ui, &mut self.client);
            self.agent_settings(ui);
        });
        if jump == Some(SettingsSection::Agents) {
            agents.response.scroll_to_me(Some(egui::Align::TOP));
        }
        settings_card(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if self.previous_tasks.show(ui, &mut self.client) {
                self.tasks.refresh(ui.ctx(), &mut self.client);
            }
        });
        let connection = settings_card(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let wish = self.geni.settings(ui, &mut self.client);
            self.agents
                .sorting_preference(ui, &mut self.client, self.geni.sorting_connection());
            wish
        });
        if let Some(wish) = connection.inner
            && let Err(error) = self.sign_in_for_geni(wish)
        {
            self.geni.account_failed(error.to_string());
        }
        if jump == Some(SettingsSection::Connection) {
            connection.response.scroll_to_me(Some(egui::Align::TOP));
        }
        self.show_voice_settings(ui, jump);
    }

    fn show_voice_settings(&mut self, ui: &mut egui::Ui, jump: Option<SettingsSection>) {
        use crate::voice::Voice;
        type Section = fn(&mut Voice, &mut egui::Ui);
        let Some(voice) = &mut self.voice else {
            return;
        };
        let cards: [(_, _, Section); 2] = [
            (SettingsSection::Voice, "Voice", Voice::settings),
            (SettingsSection::Keys, "Keys", Voice::key_settings),
        ];
        for (section, title, show) in cards {
            let card = settings_card(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.heading(title);
                show(voice, ui);
            });
            if jump == Some(section) {
                card.response.scroll_to_me(Some(egui::Align::TOP));
            }
        }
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
        #[cfg(not(windows))]
        voice.bar(ctx);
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

    /// ChatGPT signs in through Codex, in a terminal on the Agents page.
    fn sign_in_for_geni(&mut self, wish: togle_native_terminal::ui::assistant::Wish) -> Result<()> {
        use togle_native_terminal::ui::assistant::Wish;
        let id = match wish {
            Wish::SignIn(id) => id,
            Wish::Add { name, default } => {
                let provider = togle_session::Provider::Codex;
                let id = None;
                match self
                    .client
                    .call(Action::SaveProfile { provider, id, name })?
                {
                    Reply::Profile(profile) => {
                        self.reload_setup()?;
                        if default {
                            self.geni.use_account(profile.id.clone());
                        }
                        profile.id
                    }
                    Reply::Error(error) => bail!("{error}"),
                    _ => bail!("Unexpected response from the local host"),
                }
            }
        };
        self.request(Action::SignInCodex {
            id,
            device_code: false,
        })?;
        self.page = Page::Agents;
        Ok(())
    }

    fn show_device_settings(&mut self, ui: &mut egui::Ui, jump: Option<SettingsSection>) {
        let devices = settings_card(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            self.devices
                .show(ui, &mut self.client, jump == Some(SettingsSection::Devices));
        });
        if jump == Some(SettingsSection::Devices) {
            devices.response.scroll_to_me(Some(egui::Align::TOP));
        }
        settings_card(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            togle_native_terminal::theme::show_appearance(ui);
            self.shortcuts.settings(ui);
        });
        let show_program = jump == Some(SettingsSection::Terminals);
        let terminals = settings_card(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            self.local_terminals(ui, show_program);
            if let Some(selection) = self.paired.standalone_terminals(ui) {
                self.paired.enter(ui.ctx(), &mut self.client, selection);
                if self.paired.in_use() {
                    self.suspend_local();
                    self.page = Page::Agents;
                    ui.ctx().request_repaint();
                }
            }
        });
        if show_program {
            terminals.response.scroll_to_me(Some(egui::Align::TOP));
        }
    }

    /// A fresh interactive launch can acquire its own keyboard once.
    /// A reply to an existing conversation must leave its writer alone.
    fn show_delivered(&mut self, id: u64, pid: u32, focus_cli: bool) -> Result<()> {
        self.refresh()?;
        if !self
            .sessions
            .iter()
            .any(|row| row.id == id && row.pid == pid && row.parent.is_none())
        {
            bail!("The session changed. Check Agents before opening it again.")
        }
        let window = self.open(id)?;
        if focus_cli && window.master_process() == Some((pid, false)) {
            window.focus_cli();
        }
        self.last.keep(self.desk.shown());
        Ok(())
    }

    fn request(&mut self, action: Action) -> Result<()> {
        match self.client.call(action)? {
            Reply::Started(session) => {
                let focus = session.cli.is_some() || session.program.is_some();
                self.show_delivered(session.id, session.pid, focus)?;
            }
            Reply::Profile(profile) => {
                self.profile = Some(profile.id);
                self.edit = None;
                self.reload_setup()?;
            }
            Reply::Ok => self.reload_setup()?,
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Unexpected response from the local host"),
        }
        Ok(())
    }

    fn reload_setup(&mut self) -> Result<()> {
        match self.client.call(Action::LocalSetup)? {
            Reply::LocalSetup(setup) => {
                self.setup = setup;
                self.reload_directory();
                Ok(())
            }
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not read local agents and profiles"),
        }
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
        if let Some(voice) = &mut self.voice {
            voice.hook(ctx, input);
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(geometry) = self.geometry.take() {
            geometry.apply(ctx);
        }
        self.desk.next_frame(ctx);
        self.paired.next_frame();
        self.looks.next_frame();
        #[cfg(any(windows, target_os = "macos"))]
        crate::desktop_motion::refresh(ctx);
        #[cfg(windows)]
        chrome::window_resize(ctx);
        let unseen = self.is_unseen(ctx, frame);
        let terminal_page = self.page == Page::Agents && !self.covered();
        if !self.client.update_required() && (!terminal_page || unseen) {
            self.geni.refresh(ctx, &mut self.client, terminal_page);
            if !terminal_page {
                self.paired
                    .finish_pending(ctx, &mut self.client, &self.desk.ghostty);
            }
        }
        // An answer that waits must not depend on the page that shows.
        self.preparation.collect(ctx, &mut self.client);
        self.meetings.settle(&self.client);
        self.inbox.settle(&self.client);
        if !unseen && self.reload_when_clean(ctx) {
            return;
        }
        self.update_voice(ctx, frame);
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
                    tray.poll(ctx, self.geni.unread())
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
                    return;
                }
                crate::tray::Closing::StopRecording => {
                    if self.preparation.release_microphone(&mut self.client) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        return;
                    }
                }
            }
            (events.review, events.quick, tray_available)
        };
        if self.client.update_required() {
            #[cfg(windows)]
            chrome::titlebar(ctx, None, 0, tray_available, |_| {});
            self.show_protocol_update(ctx);
            return;
        }
        if self.generation != self.client.generation() {
            self.generation = self.client.generation();
            self.desk.clear();
            self.refreshed = None;
            self.agents.reconnected();
            self.host_update.reset();
            self.geni.host_reconnected();
            self.error = self.reload_setup().err().map(|error| error.to_string());
        }
        #[cfg(target_os = "linux")]
        let (review, quick) = self
            .desktop_alerts
            .get_or_insert_with(|| crate::desktop_linux::DesktopAlerts::new(ctx.clone()))
            .poll(ctx, self.geni.unread());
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
        if let Some(destination) = self.show_quick_task(ctx) {
            self.geni.reveal_destination(ctx);
            self.page = Page::Agents;
            match destination {
                crate::quick_task::Destination::Created { id, pid, task } => {
                    self.error = self
                        .open_created_task(id, pid, task)
                        .err()
                        .map(|error| error.to_string());
                }
                crate::quick_task::Destination::Local { id, pid, launched } => {
                    self.error = self
                        .show_delivered(id, pid, launched)
                        .err()
                        .map(|error| error.to_string());
                }
                crate::quick_task::Destination::Paired {
                    device,
                    task,
                    receipt,
                } => self.open_delivered_remote(device, task, receipt),
            }
            ctx.request_repaint();
        }
        if unseen {
            return;
        }
        let previous = self.page;
        if chrome::titlebar(
            ctx,
            (!self.geni.open).then(|| self.geni.mark()),
            self.geni.unread(),
            #[cfg(windows)]
            tray_available,
            |ui| self.preparation.recording_indicator(ui, &mut self.client),
        ) {
            self.geni.open = true;
        }
        if self.covered() {
            self.tasks.refresh(ctx, &mut self.client);
        } else if self.page == Page::Agents {
            self.tasks.refresh_terminal(ctx, &mut self.client);
        }
        let mut waiting_tasks = 0;
        let mut waiting_agents = 0;
        for session in self.sessions.iter().filter(|session| {
            session.waiting > 0 && session.parent.is_none() && session.background_job.is_none()
        }) {
            if self.tasks.has_open_linked_task(session.id) {
                waiting_tasks += 1;
            } else {
                waiting_agents += 1;
            }
        }
        self.paired.refresh_directory(ctx, &mut self.client);
        let shared_updates = self.inbox.group_unread(&self.paired);
        let inbox_updates = self
            .inbox
            .unread_count(ctx, &mut self.client)
            .saturating_add(shared_updates);
        let chosen = chrome::navigation(
            ctx,
            &mut self.navigation,
            &mut self.page,
            waiting_tasks,
            waiting_agents,
            inbox_updates,
            self.preparation.is_recording(),
        );
        if self.page != previous {
            self.geni.reveal_destination(ctx);
            match self.page {
                Page::Agents => self.show_agents(),
                _ => self.turned_page(),
            }
        }
        self.show_geni(ctx, chosen);
        self.tasks.sync_schedules(
            ctx,
            &mut self.client,
            &self.paired,
            self.page == Page::Tasks,
        );
        self.inbox.sync_group(
            ctx,
            &mut self.client,
            &self.paired,
            togle_session::group_reports::Page::Inbox,
            self.page == Page::Inbox,
        );
        self.meetings.sync_group(
            ctx,
            &mut self.client,
            &self.paired,
            togle_session::group_reports::Page::Meetings,
            self.page == Page::Meetings,
        );
        let covered = self.covered();
        if covered {
            self.show_geni_page(ctx);
            return;
        }
        if self.page == Page::AiConnection {
            self.refresh_sessions(ctx);
            self.show_settings(ctx);
            return;
        }
        if matches!(self.page, Page::Inbox | Page::Meetings) {
            let workers = self.setup.background_profiles();
            let calendar = self.page == Page::Meetings;
            let destination = if calendar {
                let destination = self
                    .preparation
                    .header(ctx, &mut self.client, &mut self.meetings)
                    .then(|| {
                        self.preparation
                            .show(ctx, &mut self.client, &workers, &self.folder)
                    })
                    .flatten()
                    .map(crate::services::ServiceDestination::Run);
                self.meetings
                    .show_calendar_settings(ctx, &mut self.client, &workers, &self.folder)
                    .or(destination)
            } else {
                self.inbox
                    .show_inbox(ctx, &mut self.client, &workers, &self.folder)
            };
            match destination {
                Some(crate::services::ServiceDestination::AskGeni(suggestion)) => {
                    self.geni.suggest_service(suggestion);
                    ctx.request_repaint();
                }
                Some(crate::services::ServiceDestination::Profiles) => {
                    self.page = Page::Agents;
                    self.desk.put_back();
                    self.local = true;
                    self.paired.show_local();
                }
                Some(crate::services::ServiceDestination::Task(id)) => {
                    self.page = Page::Tasks;
                    self.tasks.open_task(id);
                }
                Some(crate::services::ServiceDestination::Schedule(id)) => {
                    self.page = Page::Tasks;
                    self.tasks.reveal_schedule(id);
                }
                Some(crate::services::ServiceDestination::Run(id)) => {
                    self.page = Page::Agents;
                    self.error = self
                        .refresh()
                        .and_then(|()| self.open(id).map(drop))
                        .err()
                        .map(|error| error.to_string());
                }
                None => {}
            }
            return;
        }
        if self.page == Page::Tasks {
            if self
                .refreshed
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
            {
                self.error = self.refresh().err().map(|error| error.to_string());
            }
            let before = self
                .desk
                .window()
                .and_then(|window| window.master_process());
            let target = self.tasks.show(
                ctx,
                &mut self.client,
                &self.setup.background_profiles(),
                &self.folder,
                crate::tasks::SessionSources {
                    local: &self.sessions,
                    names: &self.agents.names,
                    paired: &mut self.paired,
                },
                self.geni.attention(),
                &mut task_agent::TaskAgent {
                    desk: &mut self.desk,
                    sessions: &self.sessions,
                },
            );
            let reads = self.tasks.in_sight().and_then(|id| {
                let row = self.sessions.iter().find(|row| row.id == id)?;
                Some((id, row.pid))
            });
            self.mark_seen(ctx, self.in_sight().or(reads));
            self.follow_process(ctx, before);
            if let Some(target) = target {
                self.geni.reveal_destination(ctx);
                self.error = match target {
                    crate::tasks::AgentTarget::NewTask(prompt) => {
                        self.quick_task.open_from_tasks(prompt, &self.setup);
                        ctx.request_repaint();
                        return;
                    }
                    crate::tasks::AgentTarget::Scheduled(link) => self
                        .open_scheduled_session(link)
                        .err()
                        .map(|error| error.to_string()),
                    crate::tasks::AgentTarget::Local(id) => self
                        .open_task_terminal(ctx, id)
                        .err()
                        .map(|error| error.to_string()),
                    crate::tasks::AgentTarget::Shared(selection) => {
                        self.suspend_local();
                        self.paired
                            .open_task_agent(ctx, &mut self.client, selection);
                        None
                    }
                };
                self.page = Page::Agents;
            }
            if let Some(meeting) = self.tasks.take_suggested_meeting() {
                self.preparation.select(meeting);
                self.page = Page::Meetings;
                ctx.request_repaint();
            }
            return;
        }
        // Reading agent notices can scan the same journals as the session list.
        if !self.client.update_required() {
            self.geni.refresh(ctx, &mut self.client, true);
        }
        let interval = Duration::from_secs(1);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval)
            && let Err(error) = self.poll_sessions(ctx)
        {
            self.error = Some(error.to_string());
            self.refreshed = Some(Instant::now());
        }
        self.agents
            .poll_groups(ctx, &mut self.client, &self.sessions);
        ctx.request_repaint_after(interval);
        let session_list_max = (ctx.available_rect().width() - 320.0).clamp(140.0, 560.0);
        let palette = togle_native_terminal::theme::palette(&ctx.style().visuals);
        let mut review_update = false;
        let panel = egui::SidePanel::left("native-sessions")
            .default_width(256.0_f32.min(session_list_max))
            .width_range(256.0_f32.min(session_list_max)..=session_list_max)
            .show_separator_line(false)
            .frame(
                egui::Frame::NONE
                    .fill(palette.surface)
                    .inner_margin(egui::Margin::symmetric(16, 18)),
            )
            .show(ctx, |ui| {
                review_update = self.host_update.indicator(ui);
                self.agents.show(
                    ui,
                    &mut self.client,
                    agents::View {
                        rows: &self.sessions,
                        can_start: !self.setup.background_profiles().is_empty(),
                        paired: &mut self.paired,
                        active: self.desk.shown(),
                        filter: &mut self.filter,
                        search: &mut self.session_search,
                        usage: &mut self.usage,
                    },
                )
            });
        let divider = ctx.layer_painter(panel.response.layer_id);
        divider.vline(
            panel.response.rect.right() - 0.5,
            panel.response.rect.y_range(),
            egui::Stroke::new(1.0_f32, palette.line),
        );
        divider.rect_filled(
            egui::Rect::from_center_size(panel.response.rect.right_center(), egui::vec2(4., 36.)),
            2.,
            palette.muted.gamma_multiply(0.55),
        );
        if review_update {
            self.geni.reveal_destination(ctx);
            self.page = Page::AiConnection;
            self.settings_jump = Some(SettingsSection::Agents);
            ctx.request_repaint();
            return;
        }
        if let Some(next) = panel.inner {
            use agents::Destination;
            self.geni.reveal_destination(ctx);
            ctx.request_repaint();
            match next {
                Destination::Settings => {
                    self.page = Page::AiConnection;
                    self.settings_jump = Some(SettingsSection::Devices);
                    return;
                }
                Destination::Paired(selection) => {
                    self.paired.enter(ctx, &mut self.client, selection);
                    if self.paired.in_use() {
                        self.suspend_local();
                    }
                }
                Destination::New => {
                    self.paired.show_local();
                    self.desk.put_back();
                    self.last.keep(None);
                    self.local = true;
                    self.error = None;
                }
                Destination::Group(picker) => self.quick_task.open_group(picker, &self.setup),
                Destination::PairedGroup(target) => self.quick_task.open_paired_group(target),
                Destination::QuickTask => {
                    self.quick_task.open_from_tasks(String::new(), &self.setup);
                }
                Destination::Session(id) => {
                    self.error = self.enter(ctx, id).err().map(|e| e.to_string());
                }
                Destination::TakeOver(id) => {
                    let opened = self.open(id).map(|window| {
                        if let Some(chat) = window.chat() {
                            chat.ask_take_over();
                        }
                    });
                    self.error = opened.err().map(|e| e.to_string());
                }
            }
        }
        if let Some(error) = &self.error {
            egui::TopBottomPanel::bottom("native-error").show(ctx, |ui| {
                ui.colored_label(ui.visuals().error_fg_color, error);
            });
        } else if self.session_read.stale() {
            egui::TopBottomPanel::bottom("stale-sessions").show(ctx, |ui| {
                ui.weak("Reconnecting to the host. Showing the last session list.");
            });
        }
        match self.paired.show(
            ctx,
            &mut self.client,
            &self.desk.ghostty,
            self.tasks.paired_tasks(),
        ) {
            crate::devices::PairedPage::Local => {}
            crate::devices::PairedPage::Shared => return,
            crate::devices::PairedPage::Task(host, id) => {
                self.tasks.open_shared_task(host, id);
                self.page = Page::Tasks;
                ctx.request_repaint();
                return;
            }
        }
        // The agent that was open when the app closed comes back as it was.
        if self.desk.active.is_none()
            && !self.sessions.is_empty()
            && let Some(id) = self.last.take()
            && self
                .sessions
                .iter()
                .any(|row| row.id == id && row.agent_item())
        {
            self.error = self.enter(ctx, id).err().map(|error| error.to_string());
        }
        self.desk.stay();
        self.desk.draw();
        self.mark_seen(ctx, self.in_sight());
        if let Some((_, window)) = &mut self.desk.active {
            if let Some(workspace) = &mut window.workspace
                && let Some(session) = self
                    .sessions
                    .iter()
                    .find(|session| session.id == workspace.master.id)
            {
                workspace.heading = self.agents.heading(session);
                workspace.heading.tasks = self.tasks.linked_to(session.id);
            }
            let before = window.master_process();
            window.update(ctx, frame);
            if let Some(workspace) = &mut window.workspace
                && let Some(archived) = workspace.archive_session.take()
            {
                self.agents
                    .set_archived(&mut self.client, workspace.master.id, archived);
                self.refreshed = None;
                ctx.request_repaint();
            }
            if let Some(task) = window
                .workspace
                .as_mut()
                .and_then(|workspace| workspace.open_task.take())
            {
                self.tasks.open_task(task);
                self.page = Page::Tasks;
                ctx.request_repaint();
            }
            self.follow_process(ctx, before);
        } else if let Some(action) = egui::CentralPanel::default()
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .show(ui, |ui| self.form(ui))
                    .inner
            })
            .inner
        {
            self.geni.reveal_destination(ctx);
            self.error = self.request(action).err().map(|error| error.to_string());
        }
    }
}
