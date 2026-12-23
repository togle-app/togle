//! The computer that answers stays visible while the phone chooses a separate
//! worker. This file holds the page's heading, the list of computers and what
//! the page says while no computer can answer.
use super::{Command, Panel, PromptDraft, Reply, Request, Vault};
use crate::phone::agents::Agents;
use eframe::egui::{FontId, Ui};
use togle_native_terminal::{
    theme::{display, palette, semibold},
    ui::{
        Density,
        assistant::{Computer, PageHeader, Place, computers},
        page::{ButtonStyle, button},
        paragraph, take_back,
    },
};

pub(super) enum Availability {
    Denied,
    Offline,
    NoConnection,
    Ready,
}

impl Availability {
    pub(super) fn from_reply(reply: Reply) -> Self {
        match reply {
            Reply::Ready { .. } => Self::Ready,
            Reply::Denied => Self::Denied,
            Reply::NoConnection => Self::NoConnection,
            _ => Self::Offline,
        }
    }

    pub(super) fn allowed(&self) -> bool {
        matches!(self, Self::Ready | Self::NoConnection)
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Denied => "Phone access is off",
            Self::Offline => "Offline or unavailable",
            Self::NoConnection => "Needs an AI account",
            Self::Ready => "Available",
        }
    }

    fn guidance(&self, server: bool) -> Option<&'static str> {
        use Availability::*;
        match (self, server) {
            (Ready | Offline, _) => None,
            (Denied, false) => Some(
                "On that computer, open Devices in Settings. Choose this phone and select Review Geni access.",
            ),
            (NoConnection, false) => Some(
                "In Settings on that computer, choose a signed-in profile or API model for Geni.",
            ),
            (Denied | NoConnection, true) if crate::phone::device_channel() == "dev" => Some(
                "On the managing desktop, open Share a VPS project. Select this phone, then Ask Geni on this VPS to review the connection and phone access.",
            ),
            (Denied, true) => {
                Some("Ask the person managing this VPS to review Geni access for this phone.")
            }
            (NoConnection, true) => Some(
                "The VPS needs its own AI connection. Check the selected account on the server.",
            ),
        }
    }
}

fn title(ui: &mut Ui, text: &str) {
    let ink = palette(ui.visuals()).ink;
    paragraph(ui, text, display(20.), ink, 26.);
}

fn note(ui: &mut Ui, text: impl Into<String>) {
    let muted = palette(ui.visuals()).muted;
    paragraph(ui, text, FontId::proportional(13.), muted, 20.);
}

fn action(ui: &mut Ui, text: &str, enabled: bool, style: ButtonStyle) -> bool {
    button(ui, Density::Touch, text, style, enabled).clicked()
}

impl Panel {
    /// The chosen computer, while it is still in the group.
    pub(super) fn selected(&self) -> Option<(String, String)> {
        let chosen = self.chosen.as_ref()?;
        self.hosts.iter().find(|(id, _)| id == chosen).cloned()
    }

    /// Returns true when the person wants to choose another computer.
    pub(super) fn heading(
        &self,
        ui: &mut Ui,
        agents: &Agents,
        selected: Option<&(String, String)>,
        enabled: bool,
    ) -> bool {
        let place = match selected {
            Some((id, name)) if !self.picking => Place::Host {
                name,
                server: agents.is_server(id),
                verified: self.verified,
                model: self.model.as_deref(),
                enabled,
            },
            Some((_, name)) => Place::Status {
                text: name,
                online: self.verified,
            },
            None => self.nobody(),
        };
        let name = if self.verified && !self.picking {
            self.assistant.name()
        } else {
            togle_session::assistant::DEFAULT_NAME
        };
        PageHeader { name, place }.show(ui)
    }

    /// What stands below the name before a computer is chosen.
    fn nobody(&self) -> Place<'static> {
        let some = |test: fn(&Availability) -> bool| self.status.values().any(test);
        let (text, online) = if self.hosts.is_empty() {
            ("No computer connected", false)
        } else if some(Availability::allowed) {
            ("Choose a computer", true)
        } else if some(|status| matches!(status, Availability::Denied)) {
            ("Access needed", true)
        } else if self.status.len() < self.hosts.len() {
            ("Checking access", false)
        } else {
            ("Offline", false)
        };
        Place::Status { text, online }
    }

    /// Opens the list. An unsent question stays with its own computer.
    pub(super) fn choose_host(&mut self) {
        self.pending_send = None;
        self.pending_review = None;
        self.pending_page = None;
        self.draft.conceal();
        self.picking = true;
        self.reset_discovery();
    }

    /// The chosen computer did not confirm this phone's access yet.
    pub(super) fn unavailable(
        &mut self,
        ui: &mut Ui,
        agents: &Agents,
        (desktop, name): &(String, String),
        working: bool,
    ) -> Option<Command> {
        ui.add_space(12.);
        ui.spacing_mut().item_spacing.y = 10.;
        let status = self.status.get(desktop);
        let offline = matches!(status, Some(Availability::Offline));
        match status {
            Some(Availability::Offline) => {
                note(
                    ui,
                    format!("Can’t reach {name}. I’ll keep your draft here."),
                );
            }
            Some(status) => {
                let ink = palette(ui.visuals()).ink;
                paragraph(ui, status.label(), semibold(15.), ink, 20.);
                if let Some(help) = status.guidance(agents.is_server(desktop)) {
                    note(ui, help);
                }
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    note(ui, "Checking access");
                });
            }
        }
        let retry = if offline { "Try again" } else { "Check again" };
        if action(ui, retry, !working, ButtonStyle::Secondary) {
            return Some(Command::Request(desktop.clone(), Request::Status));
        }
        if self.hosts.len() > 1 && action(ui, "Choose another computer", true, ButtonStyle::Link) {
            self.choose_host();
            ui.ctx().request_repaint();
            return None;
        }
        self.unavailable_draft(ui);
        None
    }

    pub(super) fn chooser(
        &mut self,
        ui: &mut Ui,
        vault: &Vault,
        agents: &Agents,
        working: bool,
    ) -> Option<Command> {
        ui.add_space(12.);
        ui.spacing_mut().item_spacing.y = 11.;
        if self.switching.is_some() {
            self.confirm_switch(ui, vault);
            return None;
        }
        let selected = self.selected().is_some();
        if selected {
            let back = format!("Back to {}", self.assistant.name());
            if action(ui, &back, true, ButtonStyle::Link) | take_back(ui.ctx()) {
                self.picking = false;
                self.last_check = None;
                self.verified = false;
                return None;
            }
        }
        let denied = self
            .status
            .values()
            .any(|access| matches!(access, Availability::Denied));
        if denied && !self.status.values().any(Availability::allowed) {
            title(ui, "Allow this phone to use Geni");
        } else {
            title(ui, "Choose where Geni runs");
        }
        if self.chosen.is_some() {
            if !self.draft.is_empty() {
                note(
                    ui,
                    "Changing hosts clears unsent drafts. You’ll be asked before discarding this question.",
                );
            }
            note(
                ui,
                "Each computer and VPS has its own Geni account and history.",
            );
        } else {
            note(
                ui,
                "Questions and actions go to the selected computer or VPS. Pages you open appear here on your phone.",
            );
        }
        let free = !working || self.flight == super::Flight::Refresh;
        let rows: Vec<_> = self
            .hosts
            .iter()
            .map(|(id, name)| {
                let status = self.status.get(id);
                Computer {
                    name,
                    server: agents.is_server(id),
                    detail: status.map_or("Checking access", Availability::label),
                    selected: self.chosen.as_ref() == Some(id),
                    enabled: free && status.is_some_and(Availability::allowed),
                }
            })
            .collect();
        if let Some(row) = computers(ui, &rows) {
            let host = self.hosts[row].0.clone();
            if self.needs_discard(&host) {
                self.switching = Some(host);
            } else {
                self.select(vault, host);
            }
            return None;
        }
        let mut shown = Vec::new();
        for (device, status) in &self.status {
            if let Some(help) = status.guidance(agents.is_server(device))
                && !shown.contains(&help)
            {
                shown.push(help);
                note(ui, help);
            }
        }
        if action(ui, "Check again", !working, ButtonStyle::Secondary) {
            self.reset_discovery();
            return self.discover();
        }
        if !selected {
            self.unavailable_draft(ui);
        }
        None
    }

    fn confirm_switch(&mut self, ui: &mut Ui, vault: &Vault) {
        let Some(id) = self.switching.clone() else {
            return;
        };
        let Some((_, name)) = self
            .hosts
            .iter()
            .find(|(device, _)| *device == id)
            .filter(|_| self.status.get(&id).is_some_and(Availability::allowed))
        else {
            self.reset_discovery();
            return;
        };
        title(ui, &format!("Switch Geni to {name}?"));
        note(
            ui,
            "You have an unsent question on this phone. Switching will discard it. Nothing will be sent to either host.",
        );
        let keeps = action(ui, "Keep my draft", true, ButtonStyle::Primary);
        if keeps | take_back(ui.ctx()) {
            self.switching = None;
            self.picking = false;
            self.verified = false;
            self.last_check = None;
        } else if action(ui, "Discard draft and switch", true, ButtonStyle::Secondary) {
            self.select(vault, id);
        }
    }

    fn unavailable_draft(&mut self, ui: &mut Ui) {
        if self.draft.needs_review() {
            self.draft.review(ui, super::TOUCH, false);
        } else if !self.draft.is_empty() {
            note(ui, "Your draft is still on this phone.");
            if action(ui, "Discard draft", true, ButtonStyle::Link) {
                self.draft = PromptDraft::default();
                self.shortcuts = false;
                self.skills.edited("");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_heading_says_why_no_computer_answers_yet() {
        let mut panel = Panel::default();
        let says = |panel: &Panel| match panel.nobody() {
            Place::Status { text, .. } => text,
            Place::Host { .. } => panic!("no computer is chosen"),
        };
        assert_eq!(says(&panel), "No computer connected");
        panel.hosts = vec![("pc".into(), "PC".into()), ("vps".into(), "Cloud".into())];
        assert_eq!(says(&panel), "Checking access");
        panel.status.insert("pc".into(), Availability::Offline);
        assert_eq!(says(&panel), "Checking access");
        panel.status.insert("vps".into(), Availability::Offline);
        assert_eq!(says(&panel), "Offline");
        panel.status.insert("vps".into(), Availability::Denied);
        assert_eq!(says(&panel), "Access needed");
        panel.status.insert("pc".into(), Availability::NoConnection);
        assert_eq!(says(&panel), "Choose a computer");
    }

    #[test]
    fn opening_the_list_cancels_work_that_waited_for_the_old_computer() {
        let mut panel = Panel {
            open: true,
            verified: true,
            chosen: Some("pc".into()),
            pending_review: Some(togle_session::AttentionId {
                session: 7,
                request: 1,
            }),
            ..Default::default()
        };
        panel.draft.text = "private".into();
        panel.choose_host();
        assert!(panel.picking && panel.pending_review.is_none());
        assert!(panel.pending_page.is_none() && panel.pending_send.is_none());
        assert_eq!(panel.draft.text, "private");
    }
}
