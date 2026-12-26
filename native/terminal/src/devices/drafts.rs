//! What someone writes to an agent on another computer. The host of this
//! computer keeps a copy of each draft and sends it on. A conversation out of
//! sight goes on with the change that it began.
use super::{
    PairedSessions,
    chat::{
        LocalChat,
        draft::{Asked, Change, Outcome},
    },
};
use crate::launcher::refresh;
use std::io;
use togle_native_host::Client;
use togle_session::{Action, PairedChatAction, Reply};

/// Hands one change over. Returns what to do when the window has no room for
/// it.
fn ask(
    client: &Client,
    (device, task): (&str, &str),
    local: &mut LocalChat,
    change: Change,
) -> Option<Outcome> {
    let action = local.request(device, task, &change)?;
    let reply = refresh::change(client, action);
    let ticket = match &reply {
        Ok(Reply::DeviceReadTicket(ticket)) => *ticket,
        _ => 0,
    };
    local.asked = Some(Asked { ticket, change });
    match reply {
        Ok(Reply::DeviceReadTicket(_)) => None,
        // The host never got it.
        Err(error) => local.answered(Ok(Reply::Error(error.to_string()))),
        reply => local.answered(reply),
    }
}

/// The answer to the change that is out, once the host gave it.
fn answer(client: &mut Client, local: &LocalChat) -> Option<io::Result<Reply>> {
    let ticket = local.asked.as_ref()?.ticket;
    match refresh::call(client, Action::DeviceRead { ticket }) {
        Ok(Reply::DeviceReadPending) => None,
        reply => Some(reply),
    }
}

impl PairedSessions {
    pub(super) fn chat_action(&mut self, client: &mut Client, request: PairedChatAction) {
        if self.device.is_none() || self.selected.is_none() || self.chat.sending {
            return;
        }
        if let PairedChatAction::Send { text, quote } = &request {
            if text != &self.chat.local.draft
                || quote != &self.chat.local.quote
                || (quote.is_some()
                    && (!client.supports_chat_quotes() || !self.chat.view.accepts_quotes))
            {
                self.chat.notice = Some("Check the current draft before sending.".into());
                return;
            }
            if self.chat.waiting_for_receipt()
                || self.chat.draft_unsaved()
                || self.chat.local.changed_scope
                || self.chat.check_send
            {
                return;
            }
        }
        // It takes the place of a refresh that happens to run. The next one
        // follows its answer.
        self.ticket = None;
        if self.chat.local.saved.is_some() && matches!(request, PairedChatAction::Send { .. }) {
            self.chat.sending = true;
            self.chat.notice = None;
            self.chat.local.send();
            self.go_on(client);
        } else {
            self.chat.started(&request, None);
            self.chat.local.act = Some(request);
            self.go_on(client);
        }
    }

    /// Gives the host the words in the box, unless it still has to answer. It
    /// gets them after that.
    pub(super) fn save_draft(&mut self, client: &mut Client) {
        self.go_on(client);
    }

    /// The person has read the reply that may not have arrived.
    pub(super) fn clear_reply(&mut self, client: &mut Client, id: String) {
        if self.chat.local.asked.is_none() {
            self.change(client, Change::Clear(id));
        } else {
            self.chat.clear_reply = Some(id);
        }
    }

    fn go_on(&mut self, client: &mut Client) {
        if let Some(change) = self.chat.local.following() {
            self.change(client, change);
        }
    }

    fn change(&mut self, client: &mut Client, change: Change) {
        let (Some(device), Some((task, _))) = (&self.device, &self.selected) else {
            return;
        };
        if let Some(outcome) = ask(client, (device, task), &mut self.chat.local, change) {
            self.follow(client, outcome);
        }
    }

    /// A draft of any conversation that the host still has to answer for.
    pub(super) fn changing(&self) -> bool {
        self.chat.local.changing() || self.drafts.values().any(LocalChat::changing)
    }

    /// Follows what the host answered since the last frame.
    pub(super) fn poll_drafts(&mut self, client: &mut Client) {
        if let Some(reply) = answer(client, &self.chat.local)
            && let Some(outcome) = self.chat.local.answered(reply)
        {
            self.follow(client, outcome);
        }
        for ((device, task), local) in &mut self.drafts {
            let Some(reply) = answer(client, local) else {
                continue;
            };
            let next = match local.answered(reply) {
                Some(Outcome::Kept | Outcome::Goes { .. }) => local.following(),
                // Nobody sees why, so it waits for the person.
                _ => local.acting(),
            };
            if let Some(change) = next {
                ask(client, (device, task), local, change);
            }
        }
    }

    fn follow(&mut self, client: &mut Client, outcome: Outcome) {
        match outcome {
            Outcome::Kept => {
                self.chat.notice = None;
                self.go_on(client);
            }
            Outcome::Goes { ticket, notice } => {
                self.ticket = ticket;
                self.chat.went(ticket.is_some());
                self.chat.notice = notice;
                self.go_on(client);
            }
            Outcome::Refused { error, stops } => {
                if stops {
                    self.chat.stopped();
                }
                self.chat.notice = Some(error);
                self.chat_requested = None;
                if let Some(change) = self.chat.local.acting() {
                    self.change(client, change);
                }
            }
            Outcome::Unsent(error) => {
                self.chat.stopped();
                self.chat.check_send = true;
                self.chat.notice = Some(error);
                self.read(client);
            }
            Outcome::Lost(error) => self.chat_action_finished(client, Some(error)),
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
