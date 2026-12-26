//! VPS project permissions and the phone's Ask Geni access are independent.
//! The review names both participants. Each click sends at most one action.
use super::{
    Choice, Line, Link, Look, Operation, Ui, confirmed,
    draw::{self, Question as Ask},
    note, press, warning,
};
use togle_session::server_setup::assistant::{Access, Action, Change, Connection, Request, Review};

#[derive(Default)]
pub(super) struct Assistant {
    review: Option<Review>,
    choice: Option<Action>,
    saved: Option<Action>,
    saving: bool,
}

impl Link {
    pub(super) fn assistant(&self, change: Option<Change>) -> Operation {
        Operation::Assistant {
            request: Request {
                scope: self.scope.clone(),
                recipient: self.recipient.binding.clone(),
                change,
            },
        }
    }
}

/// A question about one change, before the server takes it.
struct Question {
    title: String,
    text: &'static str,
    apply: &'static str,
}

impl Question {
    fn new(action: Action, review: &Review, phone: &str, server: &str) -> Option<Self> {
        let (title, text, apply) = match action {
            Action::Connect { index } => {
                let name = review.profiles.get(index as usize)?;
                (
                    format!("Use {name} for Geni on {server}?"),
                    "This selects an existing Codex sign-in on the VPS. Phone access stays off. No question is sent.",
                    "Connect profile",
                )
            }
            Action::Allow {} => (
                format!("Allow {phone} to use Geni on {server}?"),
                "Questions use the VPS AI account, its allowance and assistant settings. Saved history stays private. Project permissions stay the same.",
                "Allow Ask Geni",
            ),
            Action::Revoke {} => (
                format!("Remove access for {phone} on {server}?"),
                "This also removes access to saved history and automatic tasks through Geni. Project permissions and the VPS connection stay the same.",
                "Remove access",
            ),
            Action::ShareHistory {} => (
                format!("Share saved Geni history from {server} with {phone}?"),
                "This phone can read, add to and clear the saved conversation for the selected assistant account.",
                "Share history",
            ),
            Action::HideHistory {} => (
                format!("Stop sharing saved Geni history from {server} with {phone}?"),
                "The phone can still ask questions. Its next conversation stays separate from the saved history.",
                "Stop sharing",
            ),
        };
        Some(Self { title, text, apply })
    }
}

impl Assistant {
    pub(super) fn edited(&self) -> bool {
        self.choice.is_some()
    }
    pub(super) fn receive(&mut self, reply: Option<Review>) {
        self.review = reply.filter(|next| {
            next.valid()
                && (!self.saving
                    || self
                        .review
                        .as_ref()
                        .zip(self.choice)
                        .is_some_and(|(old, choice)| old.confirmed(choice, next)))
        });
        self.saved = self
            .choice
            .take()
            .filter(|_| self.saving && self.review.is_some());
        self.saving = false;
    }

    pub(super) fn show(&mut self, ui: &mut Ui, link: &Link) -> Option<Operation> {
        draw::section(ui, "Ask Geni on this VPS");
        let Some(review) = self.review.clone() else {
            warning(
                ui,
                "Couldn’t read the Geni settings. Check the VPS and the phone pairing, then read them again.",
            );
            return press(ui, Look::Primary, "Check Geni access again", true)
                .then(|| link.assistant(None));
        };
        let phone = &link.recipient.name;
        let server = &link.name;
        let connection = match review.connection {
            Connection::Api => "VPS connection · API model",
            Connection::Codex => "VPS connection · Codex",
            Connection::Empty => "No AI connection on this VPS",
            Connection::Unavailable => "Check the AI connection on this VPS",
        };
        let access = match review.access {
            Access::Off => "Phone access off",
            Access::Ask => "Ask Geni allowed · Saved history private",
            Access::History => "Ask Geni allowed · Saved history shared",
        };
        draw::card(
            ui,
            [
                Line::Strong(connection.to_owned()),
                Line::Small(access.to_owned()),
            ],
        );
        if let Some(action) = self.choice {
            let question = Question::new(action, &review, phone, server)?;
            let apply = format!("{} on {server}", question.apply);
            let ask = Ask {
                title: &question.title,
                about: question.text,
                yes: &apply,
                takes: matches!(action, Action::Revoke {} | Action::HideHistory {}),
                no: "Cancel",
            };
            match ask.show(ui) {
                Some(true) => {
                    self.saving = true;
                    return Some(link.assistant(Some(Change {
                        review: review.review,
                        action,
                    })));
                }
                Some(false) => self.choice = None,
                None => {}
            }
            return None;
        }
        if let Some(action) = self.saved {
            let message = match action {
                Action::Connect { .. } => "VPS confirmed the profile. Allow the phone separately.",
                Action::Allow {} => "Access confirmed. Choose this VPS in Ask Geni on the phone.",
                Action::Revoke {} => "VPS removed this phone’s Geni access.",
                Action::ShareHistory {} => "VPS shared saved Geni history with this phone.",
                Action::HideHistory {} => "VPS stopped sharing saved Geni history with this phone.",
            };
            confirmed(ui, message);
        }
        if review.connection == Connection::Empty {
            self.offer_profiles(ui, &review);
        }
        for (action, label) in [
            (Action::Allow {}, "Allow Ask Geni on this phone"),
            (Action::ShareHistory {}, "Share saved Geni history"),
            (Action::HideHistory {}, "Stop sharing saved Geni history"),
            (Action::Revoke {}, "Remove Ask Geni access"),
        ] {
            let look = match action {
                Action::Allow {} => Look::Primary,
                Action::Revoke {} => Look::Danger,
                _ => Look::Outline,
            };
            if review.allows(action) && press(ui, look, label, true) {
                self.choice = Some(action);
            }
        }
        press(ui, Look::Text, "Refresh Geni access", true).then(|| link.assistant(None))
    }

    /// The signed-in profiles of a server that has no connection for Geni.
    fn offer_profiles(&mut self, ui: &mut Ui, review: &Review) {
        if review.profiles.is_empty() {
            note(
                ui,
                "Set up a signed-in Codex profile or an API model on the VPS. Check any earlier phone permissions there first.",
            );
            return;
        }
        note(ui, "Choose an existing Codex sign-in for Geni on this VPS.");
        let profiles = review.profiles.iter().enumerate().map(|(index, name)| {
            let index = index as u8;
            Choice::new(format!("Use {name}"), Action::Connect { index })
        });
        if let Some(action) = draw::choices(ui, "profiles", profiles.collect()) {
            self.choice = Some(action);
        }
    }
}
