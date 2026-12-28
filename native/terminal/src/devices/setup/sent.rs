//! A press goes to the host beside the drawing thread. The relay can take long
//! for one. The page shows that it is on its way, and says what became of it
//! once the host knows.
use super::{Ask, Devices, Press};
use crate::launcher::refresh::Errand;
use eframe::egui::Context;
use std::collections::VecDeque;
use togle_native_host::Client;
use togle_session::{Action, Reply};

/// Something that the host still works on.
pub(super) struct Sent {
    errand: Errand,
    /// The host gets the name in the field with it.
    named: bool,
    /// Nobody pressed for what follows from an answer.
    press: Option<Press>,
    /// What the page says once it is done.
    says: Option<Ask>,
    /// What the host gets after it.
    rest: VecDeque<Action>,
}

impl Devices {
    /// Whether nothing else can change now.
    pub(super) fn busy(&self) -> bool {
        self.sent.is_some() || self.status.as_ref().is_some_and(|status| status.busy)
    }

    /// The host gets a press once it answered the one before.
    pub(super) fn waits(&mut self, press: &Press) -> bool {
        let Some(sent) = &self.sent else {
            return false;
        };
        let changes = !matches!(
            press,
            Press::Go(_)
                | Press::Ask(_)
                | Press::Choose(_)
                | Press::Guest(_)
                | Press::Clear
                | Press::Add
                | Press::Kind(_)
                | Press::AccountDevice(_)
                | Press::Rename(_)
                | Press::CloseForm
                | Press::CopyInvitation
        );
        if changes && sent.press.as_ref() != Some(press) && !self.waiting.contains(press) {
            self.waiting.push_back(press.clone());
        }
        changes
    }

    pub(super) fn send(
        &mut self,
        client: &mut Client,
        press: Option<Press>,
        says: Option<Ask>,
        mut actions: VecDeque<Action>,
    ) {
        let Some(action) = actions.pop_front() else {
            return;
        };
        let named = matches!(
            action,
            Action::JoinDeviceGroup { .. } | Action::RecoverDeviceGroup { .. }
        );
        self.sent = Some(Sent {
            errand: Errand::start(client, action),
            named,
            press,
            says,
            rest: actions,
        });
    }

    /// Follows the answers, and what someone pressed in the meantime.
    pub(super) fn settle(&mut self, ctx: &Context, client: &mut Client) {
        while let Some(reply) = self.sent.as_ref().and_then(|sent| sent.errand.take(client)) {
            let Some(sent) = self.sent.take() else {
                return;
            };
            ctx.request_repaint();
            if self.answered(sent, reply.ok(), ctx, client) {
                while self.sent.is_none()
                    && let Some(press) = self.waiting.pop_front()
                {
                    self.press(press, ctx, client);
                }
            } else {
                // The person decides again after reading what went wrong.
                self.waiting.clear();
            }
        }
    }

    /// Returns whether the host did it.
    fn answered(
        &mut self,
        sent: Sent,
        reply: Option<Reply>,
        ctx: &Context,
        client: &mut Client,
    ) -> bool {
        let submits = sent.press == Some(Press::Submit);
        let error = match reply {
            Some(Reply::DeviceSetup(state)) => {
                if sent.rest.is_empty() {
                    self.ask = self.ask.take().or(sent.says);
                    self.receive(state);
                    if submits {
                        self.form = None;
                    }
                } else {
                    self.receive(state);
                    self.send(client, sent.press, sent.says, sent.rest);
                }
                if sent.named {
                    self.name_edited = false;
                }
                return true;
            }
            Some(Reply::DeviceRecoveryKey(key)) => {
                ctx.copy_text(key.0.clone());
                self.recovery_copied = true;
                self.ask = self.ask.take().or(sent.says);
                return true;
            }
            Some(Reply::Error(error)) => error,
            _ => "Togle did not answer. Try again.".into(),
        };
        // Any other answer of the box is not true now.
        if sent.press == Some(Press::CopyRecoveryKey) {
            self.ask = self.ask.take().or(sent.says);
        }
        if submits {
            self.adding = None;
        }
        self.failed_with(error);
        false
    }
}

#[cfg(test)]
mod tests;
