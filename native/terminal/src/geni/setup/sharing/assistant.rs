//! VPS project permissions and the phone's Ask Geni access are independent.
//! The review names both participants. Each click sends at most one action.
use super::{ButtonStyle, Density, Link, Operation, Ui, button, theme};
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

fn press(ui: &mut Ui, text: &str, primary: bool) -> bool {
    let style = if primary {
        ButtonStyle::Primary
    } else {
        ButtonStyle::Secondary
    };
    button(ui, Density::Desktop, text, style, true).clicked()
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
        ui.add_space(8.);
        ui.strong("Ask Geni on this VPS");
        let Some(review) = self.review.as_ref() else {
            ui.label("Couldn’t verify Ask Geni. Check the VPS and phone pairing, then read the current settings again.");
            return press(ui, "Check Geni access again", false).then(|| link.assistant(None));
        };
        let colors = theme::palette(ui.visuals());
        let phone = &link.recipient.name;
        let server = &link.name;
        ui.label(match review.connection {
            Connection::Api => "VPS connection · API model",
            Connection::Codex => "VPS connection · Codex",
            Connection::Empty => "No AI connection on this VPS",
            Connection::Unavailable => "Check the AI connection on this VPS",
        });
        ui.weak(match review.access {
            Access::Off => "Phone access off",
            Access::Ask => "Ask Geni allowed · Saved history private",
            Access::History => "Ask Geni allowed · Saved history shared",
        });
        if let Some(action) = self.choice {
            ui.add_space(10.);
            let apply = match action {
                Action::Connect { index } => {
                    let name = review.profiles.get(index as usize)?;
                    ui.label(format!("Use {name} for Geni on {server}?"));
                    ui.weak("This selects an existing Codex sign-in on the VPS. Phone access stays off. No question is sent.");
                    "Connect profile"
                }
                Action::Allow {} => {
                    ui.label(format!("Allow {phone} to use Geni on {server}?"));
                    ui.weak("Questions use the VPS AI account, its allowance and assistant settings. Saved history stays private. Project permissions stay the same.");
                    "Allow Ask Geni"
                }
                Action::Revoke {} => {
                    ui.label(format!("Remove access for {phone} on {server}?"));
                    ui.weak("This also removes access to saved history and To-do checks through Geni. Project permissions and the VPS connection stay the same.");
                    "Remove access"
                }
                Action::ShareHistory {} => {
                    ui.label(format!(
                        "Share saved Geni history from {server} with {phone}?"
                    ));
                    ui.weak("This phone can read, add to and clear the saved conversation for the selected assistant account.");
                    "Share history"
                }
                Action::HideHistory {} => {
                    ui.label(format!(
                        "Stop sharing saved Geni history from {server} with {phone}?"
                    ));
                    ui.weak("The phone can still ask questions. Its next conversation stays separate from the saved history.");
                    "Stop sharing"
                }
            };
            ui.add_space(8.);
            if press(ui, &format!("{apply} on {server}"), true) {
                self.saving = true;
                return Some(link.assistant(Some(Change {
                    review: review.review.clone(),
                    action,
                })));
            }
            if press(ui, "Cancel", false) {
                self.choice = None;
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
            ui.colored_label(colors.ok, message);
        }
        ui.add_space(8.);
        if review.connection == Connection::Empty {
            if review.profiles.is_empty() {
                ui.weak("Set up a signed-in Codex profile or an API model on the VPS. Check any earlier phone permissions there first.");
            } else {
                ui.label("Choose an existing Codex sign-in for Geni on this VPS.");
                for (index, name) in review.profiles.iter().enumerate() {
                    if press(ui, &format!("Use {name}"), false) {
                        self.choice = Some(Action::Connect { index: index as u8 });
                    }
                }
            }
        }
        for (action, label) in [
            (Action::Allow {}, "Allow Ask Geni on this phone"),
            (Action::ShareHistory {}, "Share saved Geni history"),
            (Action::HideHistory {}, "Stop sharing saved Geni history"),
            (Action::Revoke {}, "Remove Ask Geni access"),
        ] {
            if review.allows(action) && press(ui, label, action == Action::Allow {}) {
                self.choice = Some(action);
            }
        }
        ui.add_space(8.);
        if press(ui, "Refresh Geni access", false) {
            return Some(link.assistant(None));
        }
        None
    }
}
