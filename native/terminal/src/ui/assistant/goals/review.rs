//! A plan is a review of particular master sessions. If it expires, keep only
//! the user's changed text in memory, with no ticket or routing information.
use super::{
    GoalTarget, GoalView, Goals, Plan, Proposal, Request, Screen,
    sessions::runs_on,
    view::{Press, put, question, small, warning},
};
use crate::{
    pages::settings::{Button, Field, Line, Part},
    ui::{SessionNames, title_without_provider},
    view::Look,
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

    pub(super) fn show_recovered(&self, ui: &mut Ui) -> Option<Press> {
        let mut parts = Vec::new();
        if self.view.is_some() {
            parts.push(warning(
                "The plan changed. Copy any edits you need before discarding them. These messages cannot be sent.",
            ));
            parts.extend(self.recovered.iter().map(|text| {
                let copy = Press::Copy(text.clone());
                let copy = Button::new(Look::Outline, "Copy edit", copy);
                let lines = vec![Line::Text(text.clone()), Line::Buttons(vec![copy])];
                Part::Line(Line::Review(lines))
            }));
        } else {
            parts.push(small(
                "Refresh the goal to review your edits on this device.",
            ));
        }
        parts.push(if self.confirm_discard {
            question(
                ("Discard these edits?", "They exist only on this device."),
                ("Keep edits", Press::Ask(false)),
                ("Confirm discard", Press::Discard),
                true,
            )
        } else {
            Button::new(Look::Danger, "Discard edits", Press::Ask(true)).into()
        });
        put(ui, "edits", parts)
    }
}

impl Plan {
    pub(super) fn show(&mut self, ui: &mut Ui, view: &GoalView, host: &str) -> Option<Press> {
        let Some(summary) = &self.summary else {
            return put(ui, "summary", vec![small("Planning next steps…")]);
        };
        let mut about = vec![Part::Line(Line::Text(summary.clone()))];
        if !self.suggestions.is_empty() {
            about.push(small(
                "Review each message before you send it to the agent.",
            ));
        }
        put(ui, "summary", about);
        let names = SessionNames::new(
            view.sessions
                .iter()
                .map(|row| (row.target.key(), &row.title)),
        );
        let title = |row: &GoalSession| {
            let title = names.display(&row.target.key(), &row.title);
            title_without_provider(title, Some(row.agent)).to_owned()
        };
        let mut pressed = None;
        for item in &mut self.suggestions {
            let Some(row) = view.session(&item.draft.target) else {
                continue;
            };
            let key = (&self.ticket, row.target.key());
            let lines = item.lines(&self.ticket, row, &title(row), view.sender.as_deref(), host);
            let one = put(ui, key, vec![Part::Line(Line::Review(lines))]);
            pressed = pressed.or(one);
        }
        let sent = self.sent.iter().filter_map(|target| view.session(target));
        let sent = sent.map(|row| small(format!("Sent to {}", title(row))));
        put(ui, "sent", sent.collect());
        pressed
    }

    /// The message for this session, as it stands on the screen.
    pub(super) fn message(&self, view: &GoalView, target: &GoalTarget) -> Option<Request> {
        let mut items = self.suggestions.iter();
        let item = items.find(|item| item.draft.target == *target)?;
        let ready = item.fits() && view.session(target)?.can_send;
        ready.then(|| Request::Send {
            at: view.at.clone(),
            ticket: self.ticket.clone(),
            target: target.clone(),
            text: item.draft.text.trim().into(),
        })
    }

    pub(super) fn reset(&mut self, target: &GoalTarget) {
        let mut items = self.suggestions.iter_mut();
        if let Some(item) = items.find(|item| item.draft.target == *target) {
            item.draft.text.clone_from(&item.original);
        }
    }
}

impl Proposal {
    fn fits(&self) -> bool {
        let text = &self.draft.text;
        !text.trim().is_empty() && togle_session::quote::fits_reply(text)
    }

    /// The message to one session, with what someone can do with it.
    fn lines(
        &mut self,
        ticket: &str,
        row: &GoalSession,
        title: &str,
        sender: Option<&str>,
        host: &str,
    ) -> Vec<Line<'_, Press>> {
        let target = &row.target;
        let mut buttons = Vec::new();
        if self.draft.text != self.original {
            let reset = Press::Reset(target.clone());
            buttons.push(Button::new(Look::Text, "Reset message", reset));
        }
        let send = Press::Message(target.clone());
        let send = Button::new(Look::Primary, "Send to agent", send);
        buttons.push(send.when(self.fits() && row.can_send));

        let mut lines = vec![
            Line::Strong(title.into()),
            Line::Small(runs_on(row, title, host)),
        ];
        lines.extend(sender.map(|sender| Line::Small(sender.into())));
        let editor = Field::new("Message to agent", &mut self.draft.text)
            .key((ticket, target.key()))
            .hint("Describe the next step")
            .lines()
            .limit(4000);
        lines.push(editor.into());
        if !row.can_send {
            let wait = "Wait for the agent to be ready and check your Terminal access.";
            lines.push(Line::Small(wait.into()));
        }
        lines.push(Line::Buttons(buttons));
        lines
    }
}
