use super::vault::{Record, Vault};
use eframe::egui::{self, Ui};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use togle_session::{
    DeviceGeniRequest as Request, DeviceGeniResult as Reply, DeviceGeniScope, GeniChatMessage,
};

const LIMIT: usize = 8_000;

pub(super) enum Command {
    Discover(Vec<String>),
    Request(String, Request),
}

enum Availability {
    Denied,
    Offline,
    NoConnection,
    Ready,
}

impl Availability {
    fn from_reply(reply: Reply) -> Self {
        match reply {
            Reply::Ready { .. } => Self::Ready,
            Reply::Denied => Self::Denied,
            Reply::NoConnection => Self::NoConnection,
            _ => Self::Offline,
        }
    }

    fn allowed(&self) -> bool {
        matches!(self, Self::Ready | Self::NoConnection)
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Denied => "Phone access is off",
            Self::Offline => "Offline or unavailable",
            Self::NoConnection => "Connect an OpenAI API model on this desktop",
            Self::Ready => "Available",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Preference {
    pairing: [String; 3],
    desktop: String,
}

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    pub requesting: bool,
    picking: bool,
    pairing: Option<[String; 3]>,
    chosen: Option<String>,
    hosts: Vec<(String, String)>,
    status: BTreeMap<String, Availability>,
    last_check: Option<Instant>,
    verified: bool,
    ticket: Option<String>,
    live_scope: Option<DeviceGeniScope>,
    messages: Vec<GeniChatMessage>,
    draft: String,
    error: Option<String>,
}

impl Panel {
    pub fn configure(
        &mut self,
        vault: &Vault,
        pairing: Option<&[String; 3]>,
        hosts: Vec<(String, String)>,
    ) {
        if self.pairing.as_ref() != pairing {
            *self = Self::default();
            self.pairing = pairing.cloned();
            self.chosen = vault
                .read(Record::GeniDesktop)
                .ok()
                .flatten()
                .and_then(|data| serde_json::from_str::<Preference>(&data).ok())
                .filter(|pref| Some(&pref.pairing) == pairing)
                .map(|pref| pref.desktop);
        }
        self.hosts = hosts;
    }

    pub fn available(&self) -> bool {
        !self.hosts.is_empty()
    }

    pub fn open(&mut self) {
        self.open = true;
        self.last_check = None;
        self.verified = false;
    }

    pub fn suspend(&mut self) {
        self.status.clear();
        self.live_scope = None;
        self.messages.clear();
        self.ticket = None;
        self.last_check = None;
        self.requesting = false;
        self.verified = false;
    }

    pub fn next(&self) -> Option<Command> {
        if !self.open || self.requesting {
            return None;
        }
        if let Some(host) = self.chosen.as_ref()
            && self.hosts.iter().any(|(id, _)| id == host)
            && !self.picking
        {
            if self.last_check.is_some()
                && matches!(self.status.get(host), Some(Availability::Offline))
            {
                return None;
            }
            let interval = if self.ticket.is_some() {
                Duration::from_millis(750)
            } else {
                Duration::from_secs(6)
            };
            if self.last_check.is_none_or(|at| at.elapsed() >= interval) {
                let request = match (&self.ticket, &self.live_scope) {
                    (Some(ticket), Some(scope)) => Request::Answer {
                        ticket: ticket.clone(),
                        scope: scope.clone(),
                    },
                    _ => Request::Status,
                };
                return Some(Command::Request(host.clone(), request));
            }
        } else if self.last_check.is_none() {
            return Some(self.discover());
        }
        None
    }

    pub fn discover(&self) -> Command {
        Command::Discover(self.hosts.iter().map(|(id, _)| id.clone()).collect())
    }

    pub fn discovered(&mut self, vault: &Vault, results: Vec<(String, Reply)>) {
        self.status = results
            .into_iter()
            .map(|(id, reply)| (id, Availability::from_reply(reply)))
            .collect();
        self.last_check = Some(Instant::now());
        if self.chosen.is_none() && !self.picking {
            let mut allowed = self.status.iter().filter(|(_, access)| access.allowed());
            let first = allowed.next().map(|(id, _)| id.clone());
            if let (Some(host), None) = (first, allowed.next()) {
                self.select(vault, host);
            }
        }
    }

    fn select(&mut self, vault: &Vault, host: String) {
        if self.chosen.as_ref() != Some(&host) {
            self.draft.clear();
            self.messages.clear();
            self.ticket = None;
            self.live_scope = None;
        }
        if let Some(pairing) = self.pairing.clone()
            && serde_json::to_string(&Preference {
                pairing,
                desktop: host.clone(),
            })
            .map_err(anyhow::Error::from)
            .and_then(|record| vault.save(Record::GeniDesktop, &record))
            .is_err()
        {
            self.error = Some("Could not save your desktop preference".into());
        }
        self.chosen = Some(host);
        self.picking = false;
        self.last_check = None;
        self.verified = false;
    }

    pub fn received(&mut self, host: String, request: Request, reply: Reply) {
        if self.chosen.as_ref() != Some(&host) {
            return;
        }
        self.last_check = Some(Instant::now());
        match reply {
            Reply::Ready { ref scope } => {
                if self.live_scope.as_ref() != Some(scope) {
                    self.messages.clear();
                    self.ticket = None;
                }
                self.live_scope = Some(scope.clone());
                self.verified = true;
                self.status.insert(host, Availability::from_reply(reply));
            }
            Reply::Denied | Reply::NoConnection | Reply::Unavailable => {
                self.live_scope = None;
                self.verified = false;
                self.messages.clear();
                self.ticket = None;
                self.status.insert(host, Availability::from_reply(reply));
            }
            Reply::Started { ticket } => {
                if let Request::Ask {
                    scope,
                    mut messages,
                } = request
                    && self.live_scope.as_ref() == Some(&scope)
                    && let Some(message) = messages.pop()
                {
                    if self.draft.trim() == message.text {
                        self.draft.clear();
                    }
                    self.messages.push(message);
                    self.ticket = Some(ticket);
                    self.error = None;
                }
            }
            Reply::Answer { text } => {
                if let Request::Answer { scope, ticket } = request
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.ticket.as_ref() == Some(&ticket)
                {
                    self.messages.push(GeniChatMessage { user: false, text });
                    if self.messages.len() > 50 {
                        self.messages.drain(..2);
                    }
                    self.ticket = None;
                }
            }
            Reply::Canceled => {
                self.ticket = None;
            }
            Reply::Error { message } => {
                if matches!(request, Request::Status) {
                    self.live_scope = None;
                    self.verified = false;
                    self.messages.clear();
                    self.status.insert(host, Availability::Offline);
                }
                self.ticket = None;
                self.error = Some(message);
            }
            Reply::Pending => {}
        }
    }

    pub fn failed(&mut self) {
        self.requesting = false;
        self.last_check = Some(Instant::now());
        self.live_scope = None;
        self.verified = false;
        self.messages.clear();
        self.ticket = None;
        if let Some(host) = &self.chosen {
            self.status.insert(host.clone(), Availability::Offline);
        }
        self.error = Some("Could not reach Ask Geni on this desktop".into());
    }

    pub fn show(&mut self, ui: &mut Ui, vault: &Vault, working: bool) -> Option<Command> {
        ui.label(egui::RichText::new("Ask Geni").size(22.0).strong());
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let selected = self
            .chosen
            .as_ref()
            .and_then(|host| self.hosts.iter().find(|(id, _)| id == host))
            .cloned();
        if let Some((desktop, name)) = selected.as_ref().filter(|_| !self.picking) {
            ui.horizontal_wrapped(|ui| {
                ui.weak(name);
                if ui
                    .add_enabled(
                        !working && self.ticket.is_none(),
                        egui::Button::new("Change desktop"),
                    )
                    .clicked()
                {
                    self.picking = true;
                    self.last_check = None;
                }
            });
            if !self.picking
                && self.verified
                && let Some(scope) = self.live_scope.clone()
            {
                let height = (ui.available_height() - 64.0).max(40.0);
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .max_height(height)
                    .show(ui, |ui| {
                        for message in &self.messages {
                            ui.strong(if message.user { "You" } else { "Geni" });
                            ui.label(&message.text);
                            ui.add_space(8.0);
                        }
                    });
                if let Some(ticket) = &self.ticket {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Geni is answering");
                        if ui
                            .add_enabled(!working, egui::Button::new("Cancel"))
                            .clicked()
                        {
                            self.error = None;
                            return Some(Command::Request(
                                desktop.clone(),
                                Request::Cancel {
                                    scope,
                                    ticket: ticket.clone(),
                                },
                            ));
                        }
                        None
                    })
                    .inner
                } else {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.draft)
                                .id_salt("phone-geni-question")
                                .desired_rows(1)
                                .char_limit(LIMIT)
                                .hint_text("Ask Geni …")
                                .desired_width((ui.available_width() - 66.0).max(48.0)),
                        )
                        .widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::TextEdit,
                                true,
                                "Ask Geni a question",
                            )
                        });
                        if ui
                            .add_enabled(
                                !working
                                    && !self.draft.trim().is_empty()
                                    && self.draft.len() <= LIMIT,
                                egui::Button::new("Send"),
                            )
                            .clicked()
                        {
                            let mut messages: Vec<_> = self
                                .messages
                                .iter()
                                .rev()
                                .take(6)
                                .filter(|message| message.text.len() <= LIMIT)
                                .cloned()
                                .collect();
                            messages.reverse();
                            messages.push(GeniChatMessage {
                                user: true,
                                text: self.draft.trim().into(),
                            });
                            self.error = None;
                            return Some(Command::Request(
                                desktop.clone(),
                                Request::Ask { scope, messages },
                            ));
                        }
                        None
                    })
                    .inner
                }
            } else if !self.picking {
                ui.label(
                    self.status
                        .get(desktop)
                        .map_or("Checking desktop access", Availability::label),
                );
                if ui
                    .add_enabled(!working, egui::Button::new("Check again"))
                    .clicked()
                {
                    return Some(Command::Request(desktop.clone(), Request::Status));
                }
                None
            } else {
                self.show_chooser(ui, vault, working)
            }
        } else {
            self.show_chooser(ui, vault, working)
        }
    }

    fn show_chooser(&mut self, ui: &mut Ui, vault: &Vault, working: bool) -> Option<Command> {
        ui.label("Choose a desktop");
        let mut selected = None;
        for (id, name) in &self.hosts {
            let status = self.status.get(id);
            if ui
                .add_enabled(
                    !working && status.is_some_and(Availability::allowed),
                    egui::Button::new(name),
                )
                .clicked()
            {
                selected = Some(id.clone());
            }
            ui.weak(status.map_or("Checking desktop access", Availability::label));
        }
        if let Some(host) = selected {
            self.select(vault, host);
        }
        if ui
            .add_enabled(!working, egui::Button::new("Check again"))
            .clicked()
        {
            return Some(self.discover());
        }
        None
    }
}
