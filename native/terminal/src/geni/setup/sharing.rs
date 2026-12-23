//! Manage the shared project from the local managing desktop. The running
//! VPS supplies a short-lived review. Every change needs a separate click.
mod assistant;
use super::{DESKTOP, confirmed};
use eframe::egui::Ui;
use togle_native_terminal::ui::page::{
    self, ButtonStyle, Card, Item, SmallStyle, Tip, Words, button, small_button,
};
use togle_session::{
    DeviceSetup, PairedHost,
    server_setup::{
        Operation,
        sharing::{Change, Recipient, Request, Review, Right, Rights},
    },
};

#[derive(Clone, PartialEq, Eq)]
struct Link {
    server: String,
    name: String,
    scope: String,
    recipient: Recipient,
}

impl Link {
    fn new(host: &PairedHost, recipient: &Recipient) -> Option<Self> {
        let scope = host.project_task_scope.as_ref()?;
        (host.server && !scope.is_empty() && !recipient.binding.is_empty()).then(|| Self {
            server: host.device.clone(),
            name: host.name.clone(),
            scope: scope.clone(),
            recipient: recipient.clone(),
        })
    }
    fn current(&self, status: &DeviceSetup) -> bool {
        status.server_recipients.contains(&self.recipient)
            && status
                .hosts
                .iter()
                .any(|host| Self::new(host, &self.recipient).as_ref() == Some(self))
    }
    fn request(&self, change: Option<Change>) -> Operation {
        Operation::Share {
            request: Request {
                scope: self.scope.clone(),
                recipient: self.recipient.binding.clone(),
                change,
            },
        }
    }
    /// The server and the device that a review is about.
    fn show(&self, ui: &mut Ui) {
        Card::Plain.show(ui, DESKTOP, |ui| {
            Words::Title.show(ui, DESKTOP, format!("VPS · {}", self.name));
            Words::Body.show(ui, DESKTOP, who(&self.recipient));
            let device = format!("Device ID · {}", self.recipient.device);
            Words::Small.show(ui, DESKTOP, device);
        });
    }
}

#[derive(Default)]
pub(super) struct Sharing {
    link: Option<Link>,
    review: Option<Review>,
    choices: Rights,
    confirming: bool,
    saving: bool,
    saved: bool,
    assistant: Option<assistant::Assistant>,
}

fn label(right: Right) -> &'static str {
    match right {
        Right::Inbox => "Read Inbox updates",
        Right::InboxAgents => "Set up, run and pause Email, Slack and Jira checks",
        Right::GithubAgents => "Set up, run and pause GitHub checks",
        Right::Calendar => "Read calendar and meeting briefs",
        Right::CalendarAgents => "Set up, run and pause calendar checks",
        Right::Tasks => "Read project tasks",
        Right::ScheduleControl => "See run history, run, pause and resume jobs",
        Right::ScheduleCreation => "Choose agents and create schedules",
    }
}
fn toggle(choices: &mut Rights, right: Right, on: bool) {
    if on && right.prerequisites_met(choices) {
        choices.insert(right);
    } else {
        choices.remove(&right);
        for child in Right::ALL {
            if !child.prerequisites_met(choices) {
                choices.remove(&child);
            }
        }
    }
}
fn who(recipient: &Recipient) -> String {
    let role = if recipient.phone {
        "Phone"
    } else {
        "This computer"
    };
    format!("{role} · {}", recipient.name)
}
fn note(ui: &mut Ui, text: &str) {
    Words::Note.show(ui, DESKTOP, text);
}
fn press(ui: &mut Ui, text: &str, style: ButtonStyle, enabled: bool) -> bool {
    button(ui, DESKTOP, text, style, enabled).clicked()
}

impl Sharing {
    pub(super) fn active(&self) -> bool {
        self.link.is_some()
    }
    pub(super) fn reply(&mut self, answer: togle_session::server_setup::Answer) {
        use togle_session::server_setup::Answer;
        if let Some(assistant) = &mut self.assistant {
            assistant.receive(match answer {
                Answer::Assistant(r) => Some(r),
                _ => None,
            });
        } else {
            self.receive(match answer {
                Answer::Sharing(r) => Some(r),
                _ => None,
            });
        }
    }
    pub(super) fn edited(&self) -> bool {
        self.assistant
            .as_ref()
            .is_some_and(assistant::Assistant::edited)
            || self
                .review
                .as_ref()
                .is_some_and(|review| self.choices != review.allow)
    }
    pub(super) fn receive(&mut self, reply: Option<Review>) {
        let received = reply.filter(|next| {
            next.valid()
                && (!self.saving
                    || self.review.as_ref().is_some_and(|old| {
                        old.project == next.project
                            && old.review != next.review
                            && self.choices == next.allow
                    }))
        });
        self.saved = self.saving && received.is_some();
        self.saving = false;
        self.confirming = false;
        self.choices = received
            .as_ref()
            .map(|review| review.allow.clone())
            .unwrap_or_default();
        self.review = received;
    }

    pub(super) fn choose(
        &mut self,
        ui: &mut Ui,
        status: &DeviceSetup,
        approved: Option<&str>,
    ) -> Option<Operation> {
        page::section(ui, DESKTOP, "Share a VPS project", None);
        note(
            ui,
            "Choose a device to read or change its access. The SSH destination above must be this VPS.",
        );
        let mut picked = None;
        let mut found = false;
        for host in status
            .hosts
            .iter()
            .filter(|h| h.server && approved.is_none_or(|id| id == h.device))
        {
            Words::Title.show(ui, DESKTOP, format!("VPS · {}", host.name));
            Words::Small.show(ui, DESKTOP, format!("Device ID · {}", host.device));
            let links: Vec<_> = status
                .server_recipients
                .iter()
                .filter_map(|recipient| Link::new(host, recipient))
                .collect();
            if links.is_empty() {
                continue;
            }
            found = true;
            ui.push_id(&host.device, |ui| {
                Card::Rows.show(ui, DESKTOP, |ui| {
                    for (index, link) in links.into_iter().enumerate() {
                        let recipient = &link.recipient;
                        let twice = status
                            .server_recipients
                            .iter()
                            .filter(|r| r.name == recipient.name && r.phone == recipient.phone)
                            .count()
                            > 1;
                        let device = if twice { &recipient.device } else { "" };
                        let name = who(recipient);
                        let row = Item::new(&name, device).divided(index > 0);
                        if row.show(ui, DESKTOP, true).clicked() {
                            picked = Some(link);
                        }
                    }
                });
            });
        }
        if !found {
            Tip::Note.show(
                ui,
                DESKTOP,
                "Check that this server is in the group and that both Dev hosts are up to date.",
            );
        }
        let link = picked?;
        let request = link.request(None);
        *self = Self {
            link: Some(link),
            ..Default::default()
        };
        Some(request)
    }

    pub(super) fn show(&mut self, ui: &mut Ui, status: &DeviceSetup) -> Option<Operation> {
        let link = self.link.clone()?;
        if !link.current(status) {
            *self = Self::default();
            let gone = "The pairing changed. Choose the server and device again.";
            Tip::Warning.show(ui, DESKTOP, gone);
            return None;
        }
        link.show(ui);
        if let Some(assistant) = &mut self.assistant {
            if !assistant.edited()
                && press(ui, "Back to project permissions", ButtonStyle::Link, true)
            {
                self.assistant = None;
                return Some(link.request(None));
            }
            return assistant.show(ui, &link);
        }
        if self.confirming {
            return self.confirm(ui, &link);
        }
        let other = if self.edited() {
            "Discard changes and choose another device"
        } else {
            "Choose another device"
        };
        if press(ui, other, ButtonStyle::Link, true) {
            *self = Self::default();
            return None;
        }
        if link.recipient.phone
            && !self.edited()
            && press(ui, "Ask Geni on this VPS", ButtonStyle::Secondary, true)
        {
            self.assistant = Some(assistant::Assistant::default());
            self.saved = false;
            self.review = None;
            self.choices.clear();
            return Some(link.assistant(None));
        }
        self.rights(ui, &link)
    }

    /// Every right of the device, with the ones that depend on another
    /// right under it.
    fn rights(&mut self, ui: &mut Ui, link: &Link) -> Option<Operation> {
        let Some(review) = self.review.clone() else {
            Tip::Warning.show(ui, DESKTOP, "Couldn’t read the access. Check the server, its shared project and the pairing. Read the current settings before you try a change again.");
            return press(ui, "Check access again", ButtonStyle::Secondary, true)
                .then(|| link.request(None));
        };
        let project = format!("Shared project · {}", review.project);
        Words::Title.show(ui, DESKTOP, project);
        if self.saved {
            confirmed(ui, "VPS confirmed these permissions");
        }
        note(
            ui,
            "Private discussions, Geni and terminal access have their own controls.",
        );
        let shown = Right::ALL
            .into_iter()
            .filter(|right| right.supported(review.automation) || review.allow.contains(right));
        let mut changed = None;
        Card::Rows.show(ui, DESKTOP, |ui| {
            for (index, right) in shown.enumerate() {
                let on = self.choices.contains(&right);
                let row = Item::new(label(right), "").check(on).divided(index > 0);
                let allowed = right.prerequisites_met(&self.choices);
                if row.show(ui, DESKTOP, allowed).clicked() {
                    changed = Some((right, !on));
                }
            }
        });
        if let Some((right, on)) = changed {
            toggle(&mut self.choices, right, on);
            self.saved = false;
        }
        let edited = self.edited();
        if press(
            ui,
            "Review permission changes",
            ButtonStyle::Primary,
            edited,
        ) {
            self.confirming = true;
        }
        (!edited
            && small_button(ui, DESKTOP, "Refresh permissions", SmallStyle::Quiet, true).clicked())
        .then(|| link.request(None))
    }

    /// The changes in words, before the server takes them.
    fn confirm(&mut self, ui: &mut Ui, link: &Link) -> Option<Operation> {
        let review = self.review.clone()?;
        Words::Title.show(ui, DESKTOP, "Review permission changes");
        let added: Rights = self.choices.difference(&review.allow).copied().collect();
        let removed: Rights = review.allow.difference(&self.choices).copied().collect();
        Card::Plain.show(ui, DESKTOP, |ui| {
            for right in &added {
                Words::Body.show(ui, DESKTOP, format!("Allow · {}", label(*right)));
            }
            for right in &removed {
                Words::Body.show(ui, DESKTOP, format!("Remove · {}", label(*right)));
            }
        });
        if !removed.is_empty() {
            Tip::Warning.show(ui, DESKTOP, "Removing access also removes the controls that depend on it, including private Inbox discussions or task edits. Jobs that this device created pause.");
        }
        if added.contains(&Right::ScheduleCreation) {
            note(
                ui,
                "This device sees the agents of the project and their remaining allowance. It can edit or remove schedules it creates.",
            );
        }
        let works = [
            Right::InboxAgents,
            Right::GithubAgents,
            Right::CalendarAgents,
            Right::ScheduleCreation,
        ];
        if works.iter().any(|right| added.contains(right)) {
            note(
                ui,
                "New work can use authorized profiles and their allowance on this VPS. No job starts from this review.",
            );
        }
        let apply = format!("Apply on {}", link.name);
        if press(ui, &apply, ButtonStyle::Primary, true) {
            self.saving = true;
            return Some(link.request(Some(Change {
                review: review.review,
                allow: self.choices.clone(),
            })));
        }
        if press(ui, "Back to permissions", ButtonStyle::Secondary, true) {
            self.confirming = false;
        }
        None
    }
}

#[cfg(test)]
mod tests;
