//! What this computer keeps about the Chat of an agent on a paired device: its
//! last report, the draft and the reply that is on its way.
mod answers;
pub(super) mod draft;
mod history;
mod reopen;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::editing_answer;
mod view;

use crate::chat::post::Words;
use answers::Answers;
use draft::Asked;
use history::History;
pub(super) use reopen::RunBy;
use std::time::Instant;
use togle_session::{
    PairedChat, PairedChatAction, PairedChatDraft, PairedChatPage, PairedReplyState,
};
pub(super) use view::{ChatPane, Pressed, Report};

#[derive(Default)]
pub(super) struct ChatControls {
    pub view: PairedChat,
    pub sending: bool,
    pub notice: Option<String>,
    pub local: LocalChat,
    pub retry_draft: bool,
    pub clear_reply: Option<String>,
    pub check_send: bool,
    /// When someone asked for the report that comes next.
    pub asked_at: Option<Instant>,
    /// What this computer asked for last, until the next report.
    doing: Option<PairedChatAction>,
    /// The device answered. Its next report says what it takes now.
    settling: bool,
    history: History,
    /// Someone reads what taking control ends over there.
    confirms: bool,
    /// The agent asks something, and the person writes a reply for later.
    queue_box: bool,
    /// The keys go into the reply box in the next frame.
    focus_reply: bool,
    /// What the box had when the frame that is drawn now began, and whether
    /// the host was behind already. It is still here after a frame that
    /// failed, which could not save what someone wrote in it.
    pub began: Option<(Words, bool)>,
}

#[derive(Default)]
pub(super) struct LocalChat {
    pub draft: String,
    pub quote: Option<togle_session::Quote>,
    local_reply: Option<LocalReply>,
    pub saved: Option<PairedChatDraft>,
    pub changed_scope: bool,
    answers: Answers,
    /// The change that the host of this computer has now.
    pub asked: Option<Asked>,
    /// A reply that goes out after it.
    next: Option<Words>,
    /// Another request that goes out after it.
    pub act: Option<PairedChatAction>,
    /// Nobody knows whether these words went out.
    uncertain: Option<Words>,
    /// When the host answered the last change.
    answered_at: Option<Instant>,
}

impl LocalChat {
    pub fn has_draft(&self) -> bool {
        !self.draft.is_empty() || self.quote.is_some()
    }
    pub fn unsaved(&self) -> bool {
        self.answers.unfinished()
            || self
                .saved
                .as_ref()
                .map_or_else(|| self.has_draft(), |saved| self.differs(saved))
    }

    pub(super) fn discard_answers(&mut self) {
        self.answers = Answers::default();
    }

    pub(super) fn answering(&self) -> bool {
        self.answers.unfinished()
    }
    fn differs(&self, saved: &PairedChatDraft) -> bool {
        saved.text != self.draft || saved.quote != self.quote
    }
    fn words(&self) -> String {
        togle_session::quote::reply_words(self.quote.as_ref(), &self.draft)
    }
}

struct LocalReply {
    id: Option<String>,
    text: String,
    status: LocalDelivery,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum LocalDelivery {
    Sending,
    Accepted,
    Unconfirmed,
}

impl ChatControls {
    pub fn confirm(&mut self, mut view: PairedChat) {
        let verified = view.draft.is_some();
        if !verified && self.local.saved.is_some() {
            view.can_send = false;
            view.continuation = None;
            view.takeover = None;
            if view.draft_error.is_none() {
                view.draft_error =
                    Some("The other computer could not verify the saved conversation.".into());
            }
        }
        // A report from before the last change has an older draft.
        let older = self.local.changing() || self.local.answered_at > self.asked_at;
        if let Some(saved) = view.draft.take().filter(|_| !older) {
            let changed_scope = self
                .local
                .saved
                .as_ref()
                .is_some_and(|previous| previous.scope != saved.scope);
            let keep_edit = self.local.edited()
                || ((self.local.saved.is_none() || changed_scope) && self.local.has_draft());
            self.local.changed_scope = (changed_scope || self.local.changed_scope) && keep_edit;
            self.local.follow(saved, !keep_edit);
            self.check_send = false;
        }
        self.local.answers.confirm(&view);
        if (verified || self.local.saved.is_none())
            && let Some(local) = &mut self.local.local_reply
            && let Some(receipt) = view
                .receipts
                .iter()
                .find(|receipt| Some(&receipt.id) == local.id.as_ref())
        {
            if receipt.state == PairedReplyState::Unconfirmed {
                local.status = LocalDelivery::Unconfirmed;
            } else {
                self.local.local_reply = None;
            }
        }
        self.doing = None;
        self.settling = false;
        if view.asks.is_none() {
            self.queue_box = false;
        }
        self.confirms &= view.takeover.is_some() && view.conversation == self.view.conversation;
        self.history.follow(&mut self.view, &view);
        self.view = view;
    }

    /// Nothing that the device shared before may show any longer.
    pub fn withdraw(&mut self) {
        self.local.discard_answers();
        if matches!(self.doing, Some(PairedChatAction::Answer(_))) {
            self.doing = None;
        }
        self.view = PairedChat::default();
        self.history = History::default();
    }

    /// The request for earlier turns that is on its way.
    pub fn earlier_ticket(&self) -> Option<u64> {
        self.history.ticket()
    }

    pub fn earlier_asked(&mut self, ticket: Option<u64>) {
        self.history.asked(ticket);
    }

    pub fn earlier_answered(&mut self, page: Option<PairedChatPage>) {
        self.history.answered(page, &self.view);
    }

    /// What the device reads the earlier turns from.
    pub fn earlier_than(&self) -> Option<&str> {
        self.history.before(&self.view)
    }

    /// The host has other words than the box, and it does not get these by
    /// itself.
    pub fn draft_unsaved(&self) -> bool {
        self.local.edited() && !self.local.changing() && self.local.uncertain.is_none()
    }

    /// The host has the reply. With a ticket, the device gets it now.
    pub fn went(&mut self, sending: bool) {
        self.sending = sending;
        self.check_send = false;
        if sending && let Some(reply) = &mut self.local.local_reply {
            reply.status = LocalDelivery::Sending;
        }
    }

    /// The device does not get what someone asked for.
    pub fn stopped(&mut self) {
        self.sending = false;
        self.doing = None;
    }

    /// The request is on its way to the device.
    pub fn started(&mut self, request: &PairedChatAction, message_id: Option<String>) {
        self.doing = Some(request.clone());
        self.submitted(matches!(request, PairedChatAction::Send { .. }), message_id);
    }

    fn submitted(&mut self, is_reply: bool, message_id: Option<String>) {
        self.sending = true;
        self.notice = None;
        if is_reply && self.local.local_reply.is_none() {
            let text = self.local.words();
            self.local.draft.clear();
            self.local.quote = None;
            self.local.local_reply = Some(LocalReply {
                id: message_id,
                text,
                status: LocalDelivery::Sending,
            });
        }
    }

    /// The draft shows with the keyboard in it. A question of the agent would
    /// hide its box.
    pub fn show_draft(&mut self) {
        self.queue_box = self.view.asks.is_some();
        self.focus_reply = true;
    }

    pub fn waiting_for_receipt(&self) -> bool {
        self.local.local_reply.is_some()
    }

    /// Nobody knows whether the device got the last reply.
    pub fn unconfirmed(&self) -> bool {
        let reply = self.local.local_reply.as_ref();
        reply.is_some_and(|reply| reply.status == LocalDelivery::Unconfirmed)
    }

    pub fn leave(&mut self) -> Option<LocalChat> {
        let mut local = std::mem::take(self).local;
        local.answers.forget_empty();
        let leaving = local.leaving();
        if let Some(reply) = local
            .local_reply
            .as_mut()
            .filter(|reply| reply.status == LocalDelivery::Sending)
            .filter(|_| !leaving)
        {
            reply.status = LocalDelivery::Unconfirmed;
        }
        (local.has_draft()
            || local.changing()
            || local.uncertain.is_some()
            || local.answers.unfinished()
            || local.local_reply.is_some()
            || local
                .saved
                .as_ref()
                .is_some_and(|saved| !saved.text.is_empty() || saved.quote.is_some()))
        .then_some(local)
    }

    pub fn finished(&mut self, error: Option<String>) {
        self.sending = false;
        if let Some(reply) = self
            .local
            .local_reply
            .as_mut()
            .filter(|reply| reply.status == LocalDelivery::Sending)
        {
            reply.status = if error.is_some() {
                LocalDelivery::Unconfirmed
            } else {
                LocalDelivery::Accepted
            };
        }
        if error.is_some() {
            self.doing = None;
        } else if let Some(PairedChatAction::Answer(answer)) = &self.doing {
            self.local.answers.sent(answer);
            self.doing = None;
        }
        self.notice = error;
        self.view.pending.clear();
        self.view.refusal = None;
        self.settling = true;
    }
}
