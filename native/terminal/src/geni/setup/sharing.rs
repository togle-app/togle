//! Manage the shared project from the local managing desktop. The running
//! VPS supplies a short-lived review. Every change needs a separate click.
mod assistant;
use eframe::egui::{self, RichText, Ui};
use togle_native_terminal::{
    theme,
    ui::{
        Density,
        page::{ButtonStyle, button},
    },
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
        ui.add_space(8.);
        ui.separator();
        ui.label(RichText::new("Share a VPS project").font(theme::semibold(16.)));
        ui.weak("Choose a device to inspect its access. Your SSH destination must match this VPS. Each change needs your approval.");
        let mut found = false;
        for host in status
            .hosts
            .iter()
            .filter(|h| h.server && approved.is_none_or(|id| id == h.device))
        {
            ui.add_space(8.);
            ui.label(RichText::new(format!("VPS · {}", host.name)).font(theme::semibold(14.)));
            ui.weak(format!("Device ID · {}", host.device));
            for recipient in &status.server_recipients {
                let Some(link) = Link::new(host, recipient) else {
                    continue;
                };
                found = true;
                let mut name = who(recipient);
                if status
                    .server_recipients
                    .iter()
                    .filter(|r| r.name == recipient.name && r.phone == recipient.phone)
                    .count()
                    > 1
                {
                    name = format!("{name} · {}", recipient.device);
                }
                let clicked = ui
                    .push_id((&host.device, &recipient.device), |ui| {
                        button(ui, Density::Desktop, &name, ButtonStyle::Secondary, true).clicked()
                    })
                    .inner;
                if clicked {
                    let op = link.request(None);
                    *self = Self {
                        link: Some(link),
                        ..Default::default()
                    };
                    return Some(op);
                }
            }
        }
        if !found {
            ui.weak("Check that this server is in the group and update both Dev hosts to review sharing.");
        }
        None
    }

    pub(super) fn show(&mut self, ui: &mut Ui, status: &DeviceSetup) -> Option<Operation> {
        let link = self.link.as_ref()?;
        if !link.current(status) {
            *self = Self::default();
            ui.label("The pairing changed. Choose the server and device again.");
            return None;
        }
        let colors = theme::palette(ui.visuals());
        egui::Frame::new()
            .fill(colors.raised)
            .corner_radius(10)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new(format!("VPS · {}", link.name)).font(theme::semibold(14.)));
                ui.label(
                    RichText::new(who(&link.recipient))
                        .color(colors.accent)
                        .font(theme::semibold(14.)),
                );
                ui.weak(format!("Device ID · {}", link.recipient.device));
            });
        ui.add_space(3.);
        if let Some(assistant) = &mut self.assistant {
            if !assistant.edited() && ui.link("Back to project permissions").clicked() {
                self.assistant = None;
                return Some(link.request(None));
            }
            return assistant.show(ui, link);
        }
        if !self.confirming
            && ui
                .link(if self.edited() {
                    "Discard changes and choose another device"
                } else {
                    "Choose another device"
                })
                .clicked()
        {
            *self = Self::default();
            return None;
        }
        if link.recipient.phone
            && !self.confirming
            && !self.edited()
            && button(
                ui,
                Density::Desktop,
                "Ask Geni on this VPS",
                ButtonStyle::Secondary,
                true,
            )
            .clicked()
        {
            self.assistant = Some(assistant::Assistant::default());
            self.saved = false;
            self.review = None;
            self.choices.clear();
            return Some(link.assistant(None));
        }
        let Some(review) = self.review.as_ref() else {
            ui.label("Couldn’t verify access. Check the server, shared project and pairing. Read the current settings before trying a change again.");
            if button(
                ui,
                Density::Desktop,
                "Check access again",
                ButtonStyle::Secondary,
                true,
            )
            .clicked()
            {
                return Some(link.request(None));
            }
            return None;
        };
        ui.add_space(8.);
        ui.label(
            RichText::new(format!("Shared project · {}", review.project))
                .font(theme::semibold(15.)),
        );
        if self.saved {
            ui.colored_label(colors.ok, "VPS confirmed these permissions");
        }
        if !self.confirming {
            ui.weak("Private discussions, Geni and terminal access have their own controls.");
            for right in Right::ALL {
                let mut selected = self.choices.contains(&right);
                let supported = right.supported(review.automation) || review.allow.contains(&right);
                if !supported {
                    continue;
                }
                if right.requires().is_none() {
                    ui.add_space(8.);
                }
                let response = ui
                    .horizontal_wrapped(|ui| {
                        if right.requires().is_some() {
                            ui.add_space(15.);
                        }
                        ui.add_enabled(
                            right.prerequisites_met(&self.choices),
                            egui::Checkbox::new(&mut selected, label(right)),
                        )
                    })
                    .inner;
                if response.changed() {
                    toggle(&mut self.choices, right, selected);
                    self.saved = false;
                }
            }
            ui.add_space(12.);
            if button(
                ui,
                Density::Desktop,
                "Review permission changes",
                ButtonStyle::Primary,
                self.edited(),
            )
            .clicked()
            {
                self.confirming = true;
            }
            if !self.edited()
                && button(
                    ui,
                    Density::Desktop,
                    "Refresh permissions",
                    ButtonStyle::Secondary,
                    true,
                )
                .clicked()
            {
                return Some(link.request(None));
            }
            return None;
        }
        ui.add_space(8.);
        ui.label(RichText::new("Review permission changes").font(theme::semibold(15.)));
        ui.add_space(5.);
        for right in self.choices.difference(&review.allow) {
            ui.colored_label(colors.ok, format!("Allow · {}", label(*right)));
        }
        let mut removed = false;
        for right in review.allow.difference(&self.choices) {
            ui.colored_label(colors.wait, format!("Remove · {}", label(*right)));
            removed = true;
        }
        ui.add_space(8.);
        if removed {
            ui.label("Removing access also revokes dependent controls, including private Inbox discussions or task edits where applicable. Affected jobs created by this device pause.");
        }
        if self.choices.contains(&Right::ScheduleCreation)
            && !review.allow.contains(&Right::ScheduleCreation)
        {
            ui.label("This device will see eligible agents and remaining allowance. It can edit or remove schedules it creates.");
        }
        if self.choices.difference(&review.allow).any(|r| {
            matches!(
                r,
                Right::InboxAgents
                    | Right::GithubAgents
                    | Right::CalendarAgents
                    | Right::ScheduleCreation
            )
        }) {
            ui.label("New work can use authorized profiles and their allowance on this VPS. No job starts from this review.");
        }
        ui.add_space(12.);
        if button(
            ui,
            Density::Desktop,
            &format!("Apply on {}", link.name),
            ButtonStyle::Primary,
            true,
        )
        .clicked()
        {
            self.saving = true;
            return Some(link.request(Some(Change {
                review: review.review.clone(),
                allow: self.choices.clone(),
            })));
        }
        if button(
            ui,
            Density::Desktop,
            "Back to permissions",
            ButtonStyle::Secondary,
            true,
        )
        .clicked()
        {
            self.confirming = false;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reading_never_enables_controls_and_removing_it_clears_its_dependents() {
        let mut allow = Rights::new();
        toggle(&mut allow, Right::ScheduleCreation, true);
        assert!(allow.is_empty());
        toggle(&mut allow, Right::Inbox, true);
        assert_eq!(allow, Rights::from([Right::Inbox]));
        for r in Right::ALL {
            toggle(&mut allow, r, true);
        }
        toggle(&mut allow, Right::Tasks, false);
        assert!(
            !allow.contains(&Right::ScheduleControl) && !allow.contains(&Right::ScheduleCreation)
        );
        assert!(allow.contains(&Right::CalendarAgents));
        toggle(&mut allow, Right::Inbox, false);
        assert_eq!(
            allow,
            Rights::from([Right::Calendar, Right::CalendarAgents])
        );
    }
    #[test]
    fn a_different_pairing_or_unexpected_receipt_cannot_complete_a_save() {
        let recipient = Recipient {
            device: "phone".into(),
            name: "My phone".into(),
            phone: true,
            binding: "one".into(),
        };
        let host: PairedHost = serde_json::from_value(serde_json::json!({
            "name":"Cloud","device":"server","server":true,"project_task_scope":"pairing"
        }))
        .unwrap();
        let link = Link::new(&host, &recipient).unwrap();
        let mut status = DeviceSetup {
            hosts: vec![host],
            server_recipients: vec![recipient],
            ..Default::default()
        };
        assert!(link.current(&status));
        status.hosts[0].project_task_scope = Some("changed".into());
        assert!(!link.current(&status));
        status.hosts[0].project_task_scope = Some("pairing".into());
        status.server_recipients[0].binding = "new membership".into();
        assert!(!link.current(&status));
        let request = serde_json::to_string(&link.request(None)).unwrap();
        assert!(!request.contains("phone"));
        let review = Review {
            review: "a".repeat(32),
            project: "Shared project".into(),
            automation: true,
            allow: Rights::new(),
        };
        let mut sharing = Sharing::default();
        sharing.receive(Some(review.clone()));
        assert!(!sharing.saved && !sharing.edited());
        sharing.choices.insert(Right::Inbox);
        sharing.saving = true;
        assert!(sharing.edited());
        sharing.receive(Some(Review {
            review: "b".repeat(32),
            ..review.clone()
        }));
        assert!(!sharing.saved && sharing.review.is_none());
        sharing.receive(Some(review.clone()));
        sharing.choices.insert(Right::Inbox);
        sharing.saving = true;
        sharing.receive(Some(Review {
            review: "c".repeat(32),
            allow: sharing.choices.clone(),
            ..review
        }));
        assert!(sharing.saved && !sharing.edited());
    }
}
