//! Manage the shared project from the local managing desktop. The running
//! VPS supplies a short-lived review. Every change needs a separate click.
mod assistant;
use super::draw::{self, confirmed, note, press, warning};
use eframe::egui::Ui;
use togle_native_terminal::{
    pages::settings::{Button, Choice, Line, Row},
    view::Look,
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
        let recipient = &self.recipient;
        draw::card(
            ui,
            [
                Line::Strong(format!("VPS · {}", self.name)),
                Line::Text(who(recipient)),
                Line::Small(format!("Device ID · {}", recipient.device)),
            ],
        );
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
        draw::section(ui, "Share a VPS project");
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
            draw::strong(ui, format!("VPS · {}", host.name));
            note(ui, format!("Device ID · {}", host.device));
            let links: Vec<_> = status
                .server_recipients
                .iter()
                .filter_map(|recipient| Link::new(host, recipient))
                .collect();
            if links.is_empty() {
                continue;
            }
            found = true;
            let rows = links.into_iter().map(|link| {
                let recipient = &link.recipient;
                let twice = status
                    .server_recipients
                    .iter()
                    .filter(|r| r.name == recipient.name && r.phone == recipient.phone)
                    .count()
                    > 1;
                let device = if twice { recipient.device.as_str() } else { "" };
                Choice::new(who(recipient), link.clone()).note(device)
            });
            picked = draw::choices(ui, &host.device, rows.collect()).or(picked);
        }
        if !found {
            draw::body(
                ui,
                "Check that this server is in the group and that Togle is up to date on both computers.",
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
            warning(ui, gone);
            return None;
        }
        link.show(ui);
        if let Some(assistant) = &mut self.assistant {
            if !assistant.edited() && press(ui, Look::Text, "Back to project permissions", true) {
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
        if press(ui, Look::Text, other, true) {
            *self = Self::default();
            return None;
        }
        if link.recipient.phone
            && !self.edited()
            && press(ui, Look::Outline, "Ask Geni on this VPS", true)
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
            warning(
                ui,
                "Couldn’t read the access. Check the server, its shared project and the pairing. Read the current settings before you try a change again.",
            );
            return press(ui, Look::Outline, "Check access again", true)
                .then(|| link.request(None));
        };
        draw::strong(ui, format!("Shared project · {}", review.project));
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
        let rows = shown.map(|right| {
            let on = self.choices.contains(&right);
            let allowed = right.prerequisites_met(&self.choices);
            let row = Row::new(label(right)).switch(on, allowed.then_some((right, !on)));
            Line::Row(row)
        });
        let rows: Vec<_> = rows.collect();
        let changed = draw::controls(ui, "rights", rows);
        if let Some((right, on)) = changed {
            toggle(&mut self.choices, right, on);
            self.saved = false;
        }
        let edited = self.edited();
        if press(ui, Look::Primary, "Review permission changes", edited) {
            self.confirming = true;
        }
        (!edited && press(ui, Look::Text, "Refresh permissions", true)).then(|| link.request(None))
    }

    /// The changes in words, before the server takes them.
    fn confirm(&mut self, ui: &mut Ui, link: &Link) -> Option<Operation> {
        let review = self.review.clone()?;
        draw::strong(ui, "Review permission changes");
        let added: Rights = self.choices.difference(&review.allow).copied().collect();
        let removed: Rights = review.allow.difference(&self.choices).copied().collect();
        let named = |what: &'static str| {
            move |right: &Right| Line::Text(format!("{what} · {}", label(*right)))
        };
        let changes = added.iter().map(named("Allow"));
        let changes = changes.chain(removed.iter().map(named("Remove")));
        draw::card(ui, changes);
        if !removed.is_empty() {
            warning(
                ui,
                "Removing access also removes the controls that depend on it, including private Inbox discussions or task edits. Jobs that this device created pause.",
            );
        }
        if added.contains(&Right::ScheduleCreation) {
            note(
                ui,
                "This device sees the agents of the project. It can edit or remove schedules it creates.",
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
        let ways = vec![
            Button::new(Look::Plain, "Back to permissions", false),
            Button::new(Look::Primary, apply, true),
        ];
        match draw::finish(ui, ways) {
            Some(true) => {
                self.saving = true;
                return Some(link.request(Some(Change {
                    review: review.review,
                    allow: self.choices.clone(),
                })));
            }
            Some(false) => self.confirming = false,
            None => {}
        }
        None
    }
}

#[cfg(test)]
mod tests;
