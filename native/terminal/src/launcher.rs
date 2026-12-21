use crate::Window;
use anyhow::{Result, bail};
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, LocalSetup, Provider, Reply, Session};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Agents,
    Tasks,
    Inbox,
    Meetings,
    AiConnection,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionFilter {
    All,
    Waiting,
    Working,
}

pub struct Launcher {
    ghostty: PathBuf,
    endpoint: PathBuf,
    client: Client,
    generation: u64,
    sessions: Vec<Session>,
    active: Option<(u64, Window)>,
    filter: SessionFilter,
    page: Page,
    tasks: crate::tasks::TaskPanel,
    geni: crate::geni::Geni,
    inbox: crate::services::ServicePanel,
    meetings: crate::services::ServicePanel,
    preparation: crate::meetings::Preparation,
    quick_task: crate::quick_task::QuickTask,
    devices: crate::devices::Devices,
    paired: crate::devices::PairedSessions,
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
    #[cfg(target_os = "linux")]
    desktop_alerts: Option<crate::desktop_linux::DesktopAlerts>,
    #[cfg(target_os = "macos")]
    desktop_menu: Option<crate::desktop_macos::DesktopMenu>,
    device_settings: bool,
    refreshed: Option<Instant>,
    checked_compatibility: Option<Instant>,
    setup: LocalSetup,
    local: bool,
    provider: Option<Provider>,
    custom_program: bool,
    acp_program: bool,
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
        geni.set_host_update_record(update_record);
        Ok(Self {
            ghostty,
            endpoint,
            client,
            generation: 0,
            sessions: Vec::new(),
            active: None,
            filter: SessionFilter::All,
            page: Page::Agents,
            tasks: crate::tasks::TaskPanel::default(),
            geni,
            inbox: crate::services::ServicePanel::default(),
            meetings: crate::services::ServicePanel::default(),
            preparation: crate::meetings::Preparation::default(),
            quick_task: crate::quick_task::QuickTask::default(),
            devices: crate::devices::Devices::default(),
            paired: crate::devices::PairedSessions::default(),
            #[cfg(windows)]
            tray: None,
            #[cfg(target_os = "linux")]
            desktop_alerts: None,
            #[cfg(target_os = "macos")]
            desktop_menu: None,
            device_settings: false,
            refreshed: None,
            checked_compatibility: None,
            setup,
            local: false,
            provider: None,
            custom_program: false,
            acp_program: false,
            program: String::new(),
            arguments: String::new(),
            profile: None,
            edit: None,
            folder: std::env::current_dir()?.display().to_string(),
            error: None,
        })
    }

    fn refresh(&mut self) -> Result<()> {
        let Reply::Sessions(sessions) = self.client.call(Action::List)? else {
            bail!("Could not read running sessions")
        };
        self.sessions = sessions;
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
                self.active = None;
                self.refreshed = None;
                self.error = self.reload_setup().err().map(|error| error.to_string());
                ctx.request_repaint();
            }
        }
    }

    fn open(&mut self, id: u64) -> Result<()> {
        self.paired.show_local();
        if self
            .active
            .as_ref()
            .is_some_and(|(active, _)| *active == id)
        {
            return Ok(());
        }
        let window = Window::open(&self.ghostty, &self.endpoint, &self.sessions, id)?;
        self.active = Some((id, window));
        Ok(())
    }

    fn request(&mut self, action: Action) -> Result<()> {
        match self.client.call(action)? {
            Reply::Started(session) => {
                self.refresh()?;
                if !session.acp
                    && self
                        .active
                        .as_ref()
                        .is_some_and(|(id, _)| *id == session.id)
                {
                    self.active = None;
                }
                self.open(session.id)?;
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
                Ok(())
            }
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not read local agents and profiles"),
        }
    }

    fn form(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        ui.heading("New session");
        ui.label("Choose a device");
        if ui.selectable_label(self.local, "This computer").clicked() {
            self.local = true;
        }
        if !self.local {
            return None;
        }
        ui.add_space(8.0);
        ui.label("Project folder");
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(340.0));
            if ui.button("Browse").clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                self.folder = path.display().to_string();
            }
        });
        let folder = PathBuf::from(self.folder.trim());
        if ui.button("Open project shell").clicked() {
            return Some(Action::StartProjectShell { folder });
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.strong("Agent");
            if ui.button("Refresh installed agents").clicked() {
                self.error = self.reload_setup().err().map(|error| error.to_string());
            }
        });
        ui.horizontal_wrapped(|ui| {
            for agent in &self.setup.agents {
                let provider = agent.provider;
                let label = provider.label();
                let label = if agent.executable.is_some() {
                    label.to_owned()
                } else {
                    format!("{label} · Setup")
                };
                if ui
                    .selectable_label(self.provider == Some(provider), label)
                    .clicked()
                {
                    self.provider = Some(provider);
                    self.custom_program = false;
                    self.profile = self
                        .setup
                        .profiles
                        .iter()
                        .find(|profile| profile.provider == provider)
                        .map(|profile| profile.id.clone());
                    self.edit = None;
                    self.error = None;
                }
            }
            if ui
                .selectable_label(self.custom_program, "Other program")
                .clicked()
            {
                self.custom_program = true;
                self.provider = None;
                self.error = None;
            }
        });
        if self.custom_program {
            ui.checkbox(&mut self.acp_program, "Agent Client Protocol");
            ui.label("Executable");
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.program).desired_width(340.0));
                if ui.button("Browse").clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_file()
                {
                    self.program = path.display().to_string();
                }
            });
            ui.add(
                egui::TextEdit::multiline(&mut self.arguments)
                    .hint_text("Optional arguments, one per line")
                    .desired_rows(3)
                    .char_limit(8192),
            );
            let program = PathBuf::from(self.program.trim());
            let label = if self.acp_program {
                "Start agent"
            } else {
                "Run in Terminal"
            };
            if ui
                .add_enabled(
                    program.is_absolute() && folder.is_dir(),
                    egui::Button::new(label),
                )
                .clicked()
            {
                let args = self.arguments.lines().map(str::to_owned).collect();
                return Some(if self.acp_program {
                    Action::StartAcp {
                        program,
                        args,
                        folder,
                    }
                } else {
                    Action::Start {
                        program,
                        args,
                        folder,
                    }
                });
            }
            return None;
        }
        let provider = self.provider?;
        let agent = self
            .setup
            .agents
            .iter()
            .find(|agent| agent.provider == provider)?;
        if agent.executable.is_none() {
            if agent.installing {
                ui.label(format!("Installing {}…", provider.label()));
                return None;
            }
            if let Some(error) = &agent.install_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if agent.can_install && ui.button(format!("Install {}", provider.label())).clicked() {
                return Some(Action::InstallAgent { provider });
            }
            ui.label(format!(
                "Install {} on this computer, then refresh.",
                provider.label()
            ));
            let (label, url) = match provider {
                Provider::Codex => (
                    "Codex installation",
                    "https://developers.openai.com/codex/cli/",
                ),
                Provider::Claude => (
                    "Claude Code installation",
                    "https://code.claude.com/docs/en/setup",
                ),
                Provider::Hermes => (
                    "Hermes installation",
                    "https://hermes-agent.nousresearch.com/docs/getting-started/quickstart",
                ),
            };
            ui.hyperlink_to(label, url);
            return None;
        }
        ui.add_space(10.0);
        ui.strong("Profile");
        let selected = self.setup.profiles.iter().find(|profile| {
            profile.provider == provider && Some(&profile.id) == self.profile.as_ref()
        });
        let current_name = selected.map(|profile| profile.name.clone());
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("agent-profile")
                .selected_text(current_name.as_deref().unwrap_or("Choose a profile"))
                .show_ui(ui, |ui| {
                    for profile in self
                        .setup
                        .profiles
                        .iter()
                        .filter(|profile| profile.provider == provider)
                    {
                        if ui
                            .selectable_value(
                                &mut self.profile,
                                Some(profile.id.clone()),
                                &profile.name,
                            )
                            .clicked()
                        {
                            self.edit = None;
                            self.error = None;
                        }
                    }
                });
            if ui.button("Add profile").clicked() {
                self.edit = Some((None, String::new()));
            }
            if let Some(name) = current_name
                && ui.button("Rename").clicked()
            {
                self.edit = Some((self.profile.clone(), name));
            }
        });
        if let Some((id, name)) = &mut self.edit {
            let mut action = None;
            let mut cancel = false;
            ui.horizontal(|ui| {
                ui.label("Profile name");
                ui.text_edit_singleline(name);
                if ui
                    .add_enabled(!name.trim().is_empty(), egui::Button::new("Save"))
                    .clicked()
                {
                    action = Some(Action::SaveProfile {
                        provider,
                        id: id.clone(),
                        name: name.clone(),
                    });
                }
                cancel = ui.button("Cancel").clicked();
            });
            if cancel {
                self.edit = None;
            }
            return action;
        }
        let id = self.profile.clone()?;
        let profile_chat = self
            .setup
            .agents
            .iter()
            .any(|agent| agent.provider == provider && agent.profile_chat);
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if provider == Provider::Codex {
                if ui.button("Sign in with ChatGPT").clicked() {
                    action = Some(Action::SignInCodex {
                        id: id.clone(),
                        device_code: false,
                    });
                }
                if ui.button("Use a device code").clicked() {
                    action = Some(Action::SignInCodex {
                        id: id.clone(),
                        device_code: true,
                    });
                }
            } else if ui
                .button(if provider == Provider::Hermes {
                    "Set up Hermes"
                } else {
                    "Sign in to Claude"
                })
                .clicked()
            {
                action = Some(Action::SignInProfile {
                    provider,
                    id: id.clone(),
                });
            }
            if profile_chat && ui.button("Start in Chat").clicked() {
                action = Some(Action::LaunchProfileChat {
                    provider,
                    id: id.clone(),
                    folder: folder.clone(),
                });
            }
            if ui
                .button(if profile_chat {
                    "Start in Terminal"
                } else {
                    "Start session"
                })
                .clicked()
            {
                action = Some(Action::LaunchProfile {
                    provider,
                    id,
                    folder,
                });
            }
        });
        action
    }
}

impl eframe::App for Launcher {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !self.client.update_required() {
            self.geni.refresh(ctx, &mut self.client);
        }
        if self.client.update_required() {
            self.show_protocol_update(ctx);
            return;
        }
        if self.generation != self.client.generation() {
            self.generation = self.client.generation();
            self.active = None;
            self.refreshed = None;
            self.geni.host_reconnected();
            self.error = self.reload_setup().err().map(|error| error.to_string());
        }
        #[cfg(windows)]
        let (review, quick) = self
            .tray
            .get_or_insert_with(|| crate::tray::Tray::new(ctx.clone()))
            .poll(ctx, self.geni.unread());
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
        if review {
            self.geni.open = true;
        }
        if quick
            || ctx.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::F10,
                )
            })
        {
            self.quick_task.open = !self.quick_task.open;
            if self.quick_task.open {
                self.error = self.refresh().err().map(|error| error.to_string());
            }
        }
        if let Some(id) = self.quick_task.show(
            ctx,
            &mut self.client,
            &self.sessions,
            &self.setup.profiles,
            &self.folder,
        ) {
            self.page = Page::Agents;
            self.error = self
                .refresh()
                .and_then(|()| self.open(id))
                .err()
                .map(|error| error.to_string());
        }
        let previous = self.page;
        egui::TopBottomPanel::top("native-navigation").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.page, Page::Tasks, "Tasks");
                ui.selectable_value(&mut self.page, Page::Agents, "Agents");
                ui.selectable_value(&mut self.page, Page::Inbox, "Inbox");
                ui.selectable_value(&mut self.page, Page::Meetings, "Meetings");
                ui.selectable_value(&mut self.page, Page::AiConnection, "Settings");
                self.preparation.recording_indicator(ui, &mut self.client);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let unread = self.geni.unread();
                    let label = if unread == 0 {
                        "Ask Geni".to_owned()
                    } else {
                        format!("Ask Geni · {unread}")
                    };
                    if ui.selectable_label(self.geni.open, label).clicked() {
                        self.geni.open = !self.geni.open;
                        if !self.geni.open {
                            self.geni.suppress_navigation();
                        }
                    }
                });
            });
        });
        if self.page != previous {
            self.geni.suppress_navigation();
        }
        if let Some(destination) = self.geni.show(ctx, &mut self.client) {
            match destination {
                crate::geni::Destination::Agents => self.page = Page::Agents,
                crate::geni::Destination::Tasks => self.page = Page::Tasks,
                crate::geni::Destination::Inbox => self.page = Page::Inbox,
                crate::geni::Destination::Meetings => self.page = Page::Meetings,
                crate::geni::Destination::AiConnection => {
                    self.page = Page::AiConnection;
                    self.device_settings = false;
                }
                crate::geni::Destination::Profiles => {
                    self.page = Page::Agents;
                    self.active = None;
                    self.local = true;
                    self.paired.show_local();
                }
                crate::geni::Destination::Service(service) => {
                    if service == togle_session::Service::Calendar {
                        self.page = Page::Meetings;
                        self.preparation.show_agenda();
                        self.meetings.configure(service);
                    } else {
                        self.page = Page::Inbox;
                        self.inbox.configure(service);
                    }
                }
                crate::geni::Destination::Scheduled => {
                    self.page = Page::Tasks;
                    self.tasks.open_scheduled();
                }
                crate::geni::Destination::Review(review) => {
                    self.page = Page::Agents;
                    self.geni.suppress_navigation();
                    self.error = self
                        .refresh()
                        .and_then(|()| self.open(review.session))
                        .err()
                        .map(|error| error.to_string());
                    if let Some((active, window)) = &mut self.active
                        && *active == review.session
                        && let Some(workspace) = &mut window.workspace
                        && let Some(chat) = &mut workspace.codex
                    {
                        chat.review(review.request);
                        workspace.show_chat = true;
                    }
                }
            }
        }
        if self.page == Page::AiConnection {
            egui::TopBottomPanel::top("native-settings").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.device_settings, false, "AI connection");
                    ui.selectable_value(&mut self.device_settings, true, "Devices");
                });
                #[cfg(target_os = "linux")]
                if let Some(alerts) = &mut self.desktop_alerts {
                    alerts.quick_task_settings(ui);
                }
            });
            if self.device_settings {
                self.devices.show(ctx, &mut self.client);
            } else {
                self.geni
                    .settings(ctx, &mut self.client, &self.setup.profiles);
            }
            return;
        }
        if matches!(self.page, Page::Inbox | Page::Meetings) {
            let workers = self.setup.background_profiles();
            let calendar = self.page == Page::Meetings;
            if calendar && self.preparation.header(ctx, &mut self.client) {
                if let Some(id) =
                    self.preparation
                        .show(ctx, &mut self.client, &workers, &self.folder)
                {
                    self.page = Page::Agents;
                    self.error = self
                        .refresh()
                        .and_then(|()| self.open(id))
                        .err()
                        .map(|error| error.to_string());
                }
                return;
            }
            let panel = if calendar {
                &mut self.meetings
            } else {
                &mut self.inbox
            };
            match panel.show(ctx, &mut self.client, &workers, &self.folder, calendar) {
                Some(crate::services::ServiceDestination::Profiles) => {
                    self.page = Page::Agents;
                    self.active = None;
                    self.local = true;
                    self.paired.show_local();
                }
                Some(crate::services::ServiceDestination::Run(id)) => {
                    self.page = Page::Agents;
                    self.error = self
                        .refresh()
                        .and_then(|()| self.open(id))
                        .err()
                        .map(|error| error.to_string());
                }
                Some(crate::services::ServiceDestination::Prepare(event)) => {
                    self.preparation.open_calendar(&mut self.client, event);
                    ctx.request_repaint();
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
            if let Some(id) = self.tasks.show(
                ctx,
                &mut self.client,
                &self.setup.background_profiles(),
                &self.folder,
                &self.sessions,
            ) {
                self.error = self
                    .refresh()
                    .and_then(|()| self.open(id))
                    .err()
                    .map(|error| error.to_string());
                self.page = Page::Agents;
            }
            return;
        }
        if self.paired.show(ctx, &mut self.client, &self.ghostty) {
            return;
        }
        let interval = Duration::from_secs(1);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval)
            && let Err(error) = self.refresh().and_then(|()| {
                if self.setup.agents.iter().any(|agent| agent.installing) {
                    self.reload_setup()?;
                }
                Ok(())
            })
        {
            self.error = Some(error.to_string());
            self.refreshed = Some(Instant::now());
        }
        ctx.request_repaint_after(interval);
        let mut open = None;
        let mut resume = None;
        egui::SidePanel::left("native-sessions")
            .default_width(180.0)
            .show(ctx, |ui| {
                if ui.button("New session").clicked() {
                    self.geni.suppress_navigation();
                    self.active = None;
                    self.error = None;
                }
                ui.separator();
                let waiting = self
                    .sessions
                    .iter()
                    .filter(|session| session.waiting > 0 && session.background_job.is_none())
                    .count();
                let working = self
                    .sessions
                    .iter()
                    .filter(|session| session.working && session.background_job.is_none())
                    .count();
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.filter, SessionFilter::All, "All");
                    ui.selectable_value(
                        &mut self.filter,
                        SessionFilter::Waiting,
                        format!("Waiting {waiting}"),
                    );
                    ui.selectable_value(
                        &mut self.filter,
                        SessionFilter::Working,
                        format!("Working {working}"),
                    );
                });
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for session in self.sessions.iter().rev().filter(|session| {
                        session.parent.is_none()
                            && session.background_job.is_none()
                            && match self.filter {
                                SessionFilter::All => true,
                                SessionFilter::Waiting => session.waiting > 0,
                                SessionFilter::Working => session.working,
                            }
                    }) {
                        let label = session
                            .label
                            .clone()
                            .or_else(|| {
                                session
                                    .codex_profile
                                    .as_ref()
                                    .map(|profile| format!("Codex · {profile}"))
                            })
                            .unwrap_or_else(|| format!("Shell · {}", session.id));
                        let selected = self
                            .active
                            .as_ref()
                            .is_some_and(|(id, _)| *id == session.id);
                        if ui
                            .selectable_label(selected, label)
                            .on_hover_text(session.folder.display().to_string())
                            .clicked()
                        {
                            open = Some(session.id);
                        }
                        if session.waiting > 0 {
                            ui.small("Waiting for you");
                        } else if session.working {
                            ui.small("Working");
                        } else if session.can_resume {
                            if ui.small_button("Continue").clicked() {
                                resume = Some(if session.acp {
                                    Action::ResumeAcp {
                                        session: session.id,
                                    }
                                } else {
                                    Action::ResumeCodex {
                                        session: session.id,
                                    }
                                });
                            }
                        } else if session.ended {
                            ui.small(if session.sign_in {
                                "Sign-in ended"
                            } else {
                                "Session ended"
                            });
                        }
                    }
                });
            });
        if let Some(id) = open {
            self.geni.suppress_navigation();
            self.error = self.open(id).err().map(|error| error.to_string());
        }
        if let Some(action) = resume {
            self.geni.suppress_navigation();
            self.error = self.request(action).err().map(|error| error.to_string());
        }
        if let Some(error) = &self.error {
            egui::TopBottomPanel::bottom("native-error").show(ctx, |ui| {
                ui.colored_label(ui.visuals().error_fg_color, error);
            });
        }
        if let Some((_, window)) = &mut self.active {
            window.update(ctx, frame);
        } else if let Some(action) = egui::CentralPanel::default()
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .show(ui, |ui| self.form(ui))
                    .inner
            })
            .inner
        {
            self.error = self.request(action).err().map(|error| error.to_string());
        }
    }
}
