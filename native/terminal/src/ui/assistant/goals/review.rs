//! A plan is a review of particular master sessions. If it expires, keep only
//! the user's changed text in memory, with no ticket or routing information.
use super::{
    Density, GoalTarget, GoalView, Goals, Plan, Proposal, Request, Screen, sessions::runs_on,
};
use crate::ui::{
    SessionNames,
    page::{ButtonStyle, Card, Confirm, Field, SmallStyle, Tip, Words, button, small_button},
    title_without_provider,
};
use egui::Ui;
use togle_session::goals::GoalSession;

pub(super) fn same_selection(old: &GoalView, new: &GoalView) -> bool {
    // The host sorts waiting sessions first, so a status update can
    // reorder an unchanged selection. Never compare titles or positions.
    old.at == new.at
        && old.linked.len() == new.linked.len()
        && old
            .linked
            .iter()
            .all(|target| new.linked.contains(target) && new.session(target).is_some())
}

impl Goals {
    pub(super) fn review_blocked(&self) -> bool {
        !self.recovered.is_empty() || self.plan.as_ref().is_some_and(Plan::dirty)
    }

    pub(super) fn retire_plan(&mut self) {
        if let Some(plan) = self.plan.take() {
            for proposal in plan.suggestions {
                if proposal.original != proposal.draft.text
                    && !proposal.draft.text.trim().is_empty()
                {
                    self.recovered.push(proposal.draft.text);
                }
            }
        }
        if matches!(
            self.queued,
            Some(Request::Send { .. } | Request::Plan { .. } | Request::Poll { .. })
        ) {
            self.queued = None;
        }
    }

    pub(super) fn reviewed(&self, ticket: &str, at: &str, target: &GoalTarget, text: &str) -> bool {
        self.screen == Screen::Plan
            && self.recovered.is_empty()
            && self.view.as_ref().is_some_and(|view| {
                view.at == at
                    && view.can_plan
                    && view.linked.contains(target)
                    && view.session(target).is_some_and(|row| row.can_send)
            })
            && self.plan.as_ref().is_some_and(|plan| {
                plan.ticket == ticket
                    && plan
                        .suggestions
                        .iter()
                        .any(|item| &item.draft.target == target && item.draft.text.trim() == text)
            })
    }

    pub(super) fn show_recovered(&mut self, ui: &mut Ui, density: Density) {
        if self.view.is_some() {
            let kept = "The plan changed. Copy any edits you need before discarding them. These messages cannot be sent.";
            Tip::Warning.show(ui, density, kept);
            for (index, text) in self.recovered.iter().enumerate() {
                let copy = ui.push_id(index, |ui| {
                    Card::Plain.show(ui, density, |ui| {
                        Words::Body.show(ui, density, text.as_str());
                        small_button(ui, density, "Copy edit", SmallStyle::Plain, true).clicked()
                    })
                });
                if copy.inner {
                    ui.ctx().copy_text(text.clone());
                }
            }
        } else {
            let hidden = "Refresh the goal to review your edits on this device.";
            Words::Note.show(ui, density, hidden);
        }
        if !self.confirm_discard {
            let discard = button(ui, density, "Discard edits", ButtonStyle::Danger, true);
            self.confirm_discard = discard.clicked();
            return;
        }
        let ask = Confirm {
            title: "Discard these edits?",
            text: "They exist only on this device.",
            yes: "Confirm discard",
            no: "Keep edits",
        };
        match ask.show(ui, density, true) {
            Some(true) => {
                self.recovered.clear();
                self.close();
            }
            Some(false) => self.confirm_discard = false,
            None => {}
        }
    }
}

impl Plan {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        view: &GoalView,
        host: &str,
    ) -> Option<Request> {
        let Some(summary) = &self.summary else {
            Words::Note.show(ui, density, "Planning next steps…");
            return None;
        };
        Words::Body.show(ui, density, summary.as_str());
        if !self.suggestions.is_empty() {
            let review = "Review each message before sending it to the open agent CLI.";
            Words::Note.show(ui, density, review);
        }
        let names = SessionNames::new(
            view.sessions
                .iter()
                .map(|row| (row.target.key(), &row.title)),
        );
        let title = |row: &GoalSession| {
            let title = names.display(&row.target.key(), &row.title);
            title_without_provider(title, Some(row.agent)).to_owned()
        };
        let mut send = None;
        for item in &mut self.suggestions {
            let Some(row) = view.session(&item.draft.target) else {
                continue;
            };
            let id = (&self.ticket, row.target.key());
            let pressed = ui.push_id(id, |ui| {
                Card::Plain.show(ui, density, |ui| {
                    item.show(ui, density, row, &title(row), view.sender.as_deref(), host)
                })
            });
            if pressed.inner {
                send = Some(Request::Send {
                    at: view.at.clone(),
                    ticket: self.ticket.clone(),
                    target: item.draft.target.clone(),
                    text: item.draft.text.trim().into(),
                });
            }
        }
        for row in self.sent.iter().filter_map(|target| view.session(target)) {
            Words::Note.show(ui, density, format!("Sent to {}", title(row)));
        }
        send
    }
}

impl Proposal {
    /// Returns whether someone sends this message.
    fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        row: &GoalSession,
        title: &str,
        sender: Option<&str>,
        host: &str,
    ) -> bool {
        Words::Title.show(ui, density, title);
        Words::Small.show(ui, density, runs_on(row, title, host));
        if let Some(sender) = sender {
            Words::Small.show(ui, density, sender);
        }
        let text = &mut self.draft.text;
        let editor = Field::text("Message to agent", "Describe the next step", 4000, 4);
        editor.show(ui, density, text);
        if *text != self.original {
            let reset = small_button(ui, density, "Reset message", SmallStyle::Quiet, true);
            if reset.clicked() {
                text.clone_from(&self.original);
            }
        }
        if !row.can_send {
            let wait = "Wait for the agent to be ready and check your Terminal access.";
            Words::Note.show(ui, density, wait);
        }
        let valid = !text.trim().is_empty() && togle_session::quote::fits_reply(text);
        let ready = valid && row.can_send;
        button(ui, density, "Send to agent", ButtonStyle::Primary, ready).clicked()
    }
}
