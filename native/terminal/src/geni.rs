use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{
    Action, AgentProfile, Attention, GeniChatMessage, GeniConnection, GeniScreen, Provider, Reply,
    SecretText, Service,
};

#[derive(Clone, Copy)]
pub enum Destination {
    Agents,
    Tasks,
    Scheduled,
    Inbox,
    Meetings,
    Review(u64),
    AiConnection,
    Profiles,
    Service(Service),
}

impl From<GeniScreen> for Destination {
    fn from(screen: GeniScreen) -> Self {
        match screen {
            GeniScreen::Agents => Self::Agents,
            GeniScreen::Tasks => Self::Tasks,
            GeniScreen::Scheduled => Self::Scheduled,
            GeniScreen::AiConnection => Self::AiConnection,
            GeniScreen::Inbox => Self::Inbox,
            GeniScreen::Meetings => Self::Meetings,
            GeniScreen::Profiles => Self::Profiles,
            GeniScreen::EmailSetup => Self::Service(Service::Email),
            GeniScreen::SlackSetup => Self::Service(Service::Slack),
            GeniScreen::JiraSetup => Self::Service(Service::Jira),
            GeniScreen::CalendarSetup => Self::Service(Service::Calendar),
        }
    }
}

struct Pending {
    ticket: u64,
    message: String,
    navigate: bool,
}

#[derive(serde::Deserialize)]
struct HostUpdate {
    pending: String,
    reason: String,
}

#[derive(Default)]
pub struct Geni {
    pub open: bool,
    attention: Vec<Attention>,
    messages: Vec<(String, String)>,
    history_start: usize,
    draft: String,
    refreshed: Option<Instant>,
    error: Option<String>,
    connection: Option<GeniConnection>,
    checked_connection: bool,
    pending: Option<Pending>,
    offered_screen: Option<GeniScreen>,
    settings_model: String,
    settings_key: String,
    settings_profile: Option<String>,
    settings_subscription: bool,
    settings_status: Option<String>,
    host_revision: Option<(String, u16)>,
    host_update: Option<HostUpdate>,
    checked_host_update: Option<Instant>,
}

impl Geni {
    pub fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        self.refreshed = Some(Instant::now());
        match client.call(Action::Attention) {
            Ok(Reply::Attention(attention)) => {
                self.attention = attention;
                self.error = None;
            }
            _ => {
                self.attention.clear();
                self.error = Some("Could not read agent notices.".into());
            }
        }
    }

    pub fn unread(&self) -> usize {
        self.attention.iter().filter(|alert| alert.unread).count()
    }

    fn connect_info(&mut self, client: &mut Client) {
        if self.checked_connection {
            return;
        }
        self.checked_connection = true;
        match client.call(Action::GeniConnection) {
            Ok(Reply::GeniConnection(connection)) => {
                self.settings_model = connection
                    .model
                    .clone()
                    .unwrap_or_else(|| "gpt-5-mini".into());
                self.settings_subscription = connection.profile.is_some();
                self.settings_profile = connection.profile.clone();
                self.set_connection(connection);
            }
            Ok(Reply::Error(error)) => self.settings_status = Some(error),
            _ => self.settings_status = Some("Could not read the AI connection.".into()),
        }
    }

    pub fn suppress_navigation(&mut self) {
        if let Some(pending) = &mut self.pending {
            pending.navigate = false;
        }
    }

    fn set_connection(&mut self, connection: GeniConnection) {
        if self
            .connection
            .as_ref()
            .is_none_or(|current| current.context != connection.context)
        {
            self.history_start = self.messages.len();
            self.offered_screen = None;
        }
        self.connection = Some(connection);
    }

    pub fn host_reconnected(&mut self) {
        self.checked_connection = false;
        self.host_revision = None;
        self.host_update = None;
        self.checked_host_update = None;
        self.offered_screen = None;
        if let Some(pending) = self.pending.take() {
            self.add_message(
                pending.message,
                "The host reconnected before Geni answered.".into(),
            );
        }
    }

    pub fn settings(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        profiles: &[AgentProfile],
    ) {
        if self.host_revision.is_none()
            && let Ok(Reply::HostInfo {
                revision, protocol, ..
            }) = client.call(Action::HostInfo)
        {
            self.host_revision = Some((revision, protocol));
        }
        if let Some(path) = std::env::var_os("TOGLE_NATIVE_HOST_UPDATE_RECORD") {
            let interval = Duration::from_secs(2);
            ctx.request_repaint_after(interval);
            if self
                .checked_host_update
                .is_none_or(|last| last.elapsed() >= interval)
            {
                self.checked_host_update = Some(Instant::now());
                self.host_update = std::fs::read(path)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<HostUpdate>(&bytes).ok())
                    .filter(|update| !update.reason.is_empty());
            }
        }
        self.connect_info(client);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Geni AI connection");
            if let Some((revision, protocol)) = &self.host_revision {
                let short = &revision[..revision.floor_char_boundary(12)];
                ui.small(format!("Host {short} · Protocol {protocol}"));
            }
            if let Some(update) = &self.host_update {
                if update.pending.is_empty() {
                    ui.label("Host update needs attention");
                } else {
                    let short = &update.pending[..update.pending.floor_char_boundary(12)];
                    ui.label(format!("Host update {short} staged"));
                }
                ui.small(&update.reason[..update.reason.floor_char_boundary(200)]);
            }
            if self
                .connection
                .as_ref()
                .is_some_and(|connection| !connection.available)
            {
                ui.label("Open a Native Dev desktop host to connect a model.");
                return;
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.settings_subscription, true, "Codex subscription");
                ui.selectable_value(&mut self.settings_subscription, false, "OpenAI API");
            });
            let action = if self.settings_subscription {
                let title = profiles
                    .iter()
                    .find(|profile| {
                        profile.provider == Provider::Codex
                            && Some(&profile.id) == self.settings_profile.as_ref()
                    })
                    .map_or("Choose a Codex profile", |profile| &profile.name);
                egui::ComboBox::from_id_salt("native-geni-codex-profile")
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for profile in profiles
                            .iter()
                            .filter(|profile| profile.provider == Provider::Codex)
                        {
                            ui.selectable_value(
                                &mut self.settings_profile,
                                Some(profile.id.clone()),
                                &profile.name,
                            );
                        }
                    });
                if ui
                    .add_enabled(
                        self.settings_profile.is_some(),
                        egui::Button::new("Use this profile"),
                    )
                    .clicked()
                {
                    self.settings_profile
                        .clone()
                        .map(|profile| Action::UseGeniProfile { profile })
                } else {
                    None
                }
            } else {
                ui.label("OpenAI model");
                ui.add(egui::TextEdit::singleline(&mut self.settings_model).hint_text("Model ID"));
                ui.label("OpenAI API key");
                ui.add(egui::TextEdit::singleline(&mut self.settings_key).password(true));
                ui.button("Save connection")
                    .clicked()
                    .then(|| Action::SaveGeniConnection {
                        model: self.settings_model.clone(),
                        key: SecretText(std::mem::take(&mut self.settings_key)),
                    })
            };
            if let Some(action) = action {
                self.settings_status = match client.call(action) {
                    Ok(Reply::GeniConnection(connection)) => {
                        self.set_connection(connection);
                        Some("Saved. Ask Geni to check the connection.".into())
                    }
                    Ok(Reply::Error(error)) => Some(error),
                    _ => Some("Could not save the AI connection.".into()),
                };
            }
            if let Some(status) = &self.settings_status {
                ui.label(status);
            }
        });
    }

    fn poll_reply(&mut self, client: &mut Client) -> Option<Destination> {
        let pending = self.pending.as_ref()?;
        match client.call(Action::GeniAnswer {
            ticket: pending.ticket,
        }) {
            Ok(Reply::GeniPending) => None,
            Ok(Reply::GeniAnswer(answer)) => {
                let pending = self.pending.take()?;
                let navigate = pending.navigate && self.open;
                let text = if answer.text.trim().is_empty() {
                    answer.screen.map_or_else(String::new, |screen| {
                        if navigate {
                            format!("I opened {}.", screen_name(screen))
                        } else {
                            format!("Open {} from this reply.", screen_name(screen))
                        }
                    })
                } else {
                    answer.text
                };
                self.add_message(pending.message, text);
                if !navigate {
                    self.offered_screen = answer.screen;
                }
                answer.screen.filter(|_| navigate).map(Destination::from)
            }
            Ok(Reply::Error(error)) => {
                let pending = self.pending.take()?;
                self.add_message(pending.message, error);
                None
            }
            _ => {
                let pending = self.pending.take()?;
                self.add_message(pending.message, "Could not read the AI response.".into());
                None
            }
        }
    }

    fn add_message(&mut self, prompt: String, answer: String) {
        if self.messages.len() == 50 {
            self.messages.remove(0);
            self.history_start = self.history_start.saturating_sub(1);
        }
        self.messages.push((prompt, answer));
    }

    fn send(&mut self, client: &mut Client) -> Option<Destination> {
        let message = std::mem::take(&mut self.draft);
        if let Some((reply, target)) = local_reply(&message) {
            self.add_message(message, reply.into());
            return Some(target);
        }
        if self
            .connection
            .as_ref()
            .is_none_or(|connection| !connection.connected())
        {
            self.add_message(message, "Connect an AI model to ask Geni questions.".into());
            self.offered_screen = Some(GeniScreen::AiConnection);
            return None;
        }
        let mut messages = Vec::new();
        let start = self
            .history_start
            .max(self.messages.len().saturating_sub(6));
        for (prompt, reply) in &self.messages[start..] {
            messages.push(GeniChatMessage {
                user: true,
                text: prompt.clone(),
            });
            messages.push(GeniChatMessage {
                user: false,
                text: reply.clone(),
            });
        }
        messages.push(GeniChatMessage {
            user: true,
            text: message.clone(),
        });
        let context = self
            .connection
            .as_ref()
            .and_then(|connection| connection.context.clone());
        match client.call(Action::AskGeni { messages, context }) {
            Ok(Reply::GeniTicket(ticket)) => {
                self.pending = Some(Pending {
                    ticket,
                    message,
                    navigate: true,
                })
            }
            Ok(Reply::Error(error)) => {
                self.checked_connection = false;
                self.add_message(message, error);
            }
            _ => self.add_message(message, "Could not start the AI request.".into()),
        }
        None
    }

    pub fn show(&mut self, ctx: &egui::Context, client: &mut Client) -> Option<Destination> {
        let reply_destination = self.poll_reply(client);
        if !self.open {
            return None;
        }
        self.connect_info(client);
        egui::SidePanel::right("native-geni")
            .default_width(300.0)
            .show(ctx, |ui| {
                let mut destination = reply_destination;
                ui.horizontal(|ui| {
                    ui.strong("Ask Geni");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            self.open = false;
                            self.suppress_navigation();
                        }
                    });
                });
                if let Some(error) = &self.error {
                    ui.label(error);
                }
                let mut read = Vec::new();
                if !self.attention.is_empty() {
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("request-notices")
                        .max_height(165.0)
                        .show(ui, |ui| {
                            for alert in &self.attention {
                                let row = ui.horizontal(|ui| {
                                    ui.label(&alert.label);
                                    if ui
                                        .small_button(if alert.question {
                                            "Answer"
                                        } else {
                                            "Review"
                                        })
                                        .clicked()
                                    {
                                        destination = Some(Destination::Review(alert.id.session));
                                    }
                                });
                                if alert.unread && row.response.rect.intersects(ui.clip_rect()) {
                                    read.push(alert.id);
                                }
                            }
                        });
                }
                if !read.is_empty()
                    && matches!(
                        client.call(Action::ReadAttention { ids: read.clone() }),
                        Ok(Reply::Ok)
                    )
                {
                    for alert in &mut self.attention {
                        if read.contains(&alert.id) {
                            alert.unread = false;
                        }
                    }
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("geni-history")
                    .max_height((ui.available_height() - 55.0).max(90.0))
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for (prompt, reply) in &self.messages {
                            ui.strong("You");
                            ui.label(prompt);
                            ui.strong("Geni");
                            ui.label(reply);
                            ui.add_space(10.0);
                        }
                        if self.messages.is_empty() && self.attention.is_empty() {
                            if self
                                .connection
                                .as_ref()
                                .is_none_or(|connection| !connection.connected())
                            {
                                ui.label("Connect an AI model to ask Geni questions.");
                                if ui.button("Set up AI").clicked() {
                                    destination = Some(Destination::AiConnection);
                                }
                            } else {
                                ui.label("Ask Geni to open a screen or help with your work.");
                            }
                        }
                        if let Some(screen) = self.offered_screen {
                            let label = if screen == GeniScreen::AiConnection {
                                "Set up AI".to_owned()
                            } else {
                                format!("Open {}", screen_name(screen))
                            };
                            if ui.button(label).clicked() {
                                self.offered_screen = None;
                                destination = Some(screen.into());
                            }
                        }
                        if let Some(pending) = &self.pending {
                            ui.strong("You");
                            ui.label(&pending.message);
                            ui.label("Geni is answering…");
                        }
                    });
                if self.draft.starts_with('/') {
                    ui.horizontal_wrapped(|ui| {
                        for command in [
                            "/connect-profile",
                            "/email-agent",
                            "/slack-agent",
                            "/jira-agent",
                            "/calendar",
                            "/team",
                            "/github-agent",
                        ] {
                            if command.starts_with(self.draft.trim())
                                && ui.small_button(command).clicked()
                            {
                                self.draft = command.into();
                            }
                        }
                    });
                }
                ui.horizontal(|ui| {
                    let input = ui.add(
                        egui::TextEdit::singleline(&mut self.draft)
                            .char_limit(4_000)
                            .desired_width((ui.available_width() - 52.0).max(100.0))
                            .hint_text("Ask Geni or type / for skills"),
                    );
                    let enter =
                        input.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    if (enter
                        || ui
                            .add_enabled(self.pending.is_none(), egui::Button::new("Send"))
                            .clicked())
                        && self.pending.is_none()
                        && !self.draft.trim().is_empty()
                    {
                        destination = self.send(client).or(destination);
                        input.request_focus();
                        ctx.request_repaint();
                    }
                });
                destination
            })
            .inner
    }
}

fn local_reply(message: &str) -> Option<(&'static str, Destination)> {
    let command = message.trim().to_lowercase();
    let setup = match command.as_str() {
        "/connect-profile" => Some((
            "Choose an installed CLI and add a named profile, then sign in with the provider.",
            Destination::Profiles,
        )),
        "/email-agent" => Some((
            "Choose the profile that can read the mailbox, then select Connect and check.",
            Destination::Service(Service::Email),
        )),
        "/slack-agent" => Some((
            "Choose the profile connected to Slack, then select Connect and check.",
            Destination::Service(Service::Slack),
        )),
        "/jira-agent" => Some((
            "Choose the profile connected to Jira, then select Connect and check.",
            Destination::Service(Service::Jira),
        )),
        "/calendar" => Some((
            "Choose the profile that can read the calendar, then select Connect and check.",
            Destination::Service(Service::Calendar),
        )),
        _ => None,
    };
    if setup.is_some() {
        return setup;
    }
    if matches!(
        command.as_str(),
        "/scheduled" | "scheduled jobs" | "show scheduled jobs" | "open scheduled jobs"
    ) {
        Some(("I opened Scheduled jobs.", Destination::Scheduled))
    } else if matches!(
        command.as_str(),
        "/tasks" | "tasks" | "show tasks" | "open tasks"
    ) {
        Some(("I opened Tasks.", Destination::Tasks))
    } else if matches!(
        command.as_str(),
        "/agents" | "agents" | "show agents" | "open agents"
    ) {
        Some(("I opened Agents.", Destination::Agents))
    } else if matches!(command.as_str(), "/inbox" | "show inbox" | "open inbox") {
        Some((
            "I opened Inbox. Choose an agent profile that already has access to the service.",
            Destination::Inbox,
        ))
    } else if matches!(
        command.as_str(),
        "/meetings" | "show meetings" | "open meetings" | "show calendar"
    ) {
        Some(("I opened Meetings.", Destination::Meetings))
    } else {
        None
    }
}

fn screen_name(screen: GeniScreen) -> &'static str {
    match screen {
        GeniScreen::Agents => "Agents",
        GeniScreen::Tasks => "Tasks",
        GeniScreen::Scheduled => "Scheduled jobs",
        GeniScreen::AiConnection => "AI connection",
        GeniScreen::Inbox => "Inbox",
        GeniScreen::Meetings => "Meetings",
        GeniScreen::Profiles => "Agent profiles",
        GeniScreen::EmailSetup => "Email setup",
        GeniScreen::SlackSetup => "Slack setup",
        GeniScreen::JiraSetup => "Jira setup",
        GeniScreen::CalendarSetup => "Calendar setup",
    }
}
