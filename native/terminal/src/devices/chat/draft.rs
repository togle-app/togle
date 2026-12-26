//! A reply on its way to the copy that the host of this computer keeps, and
//! from there to the device. The window asks for one change at a time and
//! draws on meanwhile.
use super::{LocalChat, LocalDelivery, LocalReply};
use crate::chat::post::Words;
use std::{io, mem, time::Instant};
use togle_session::{
    Action, PairedChatAction, PairedChatDraft, PairedDraftEdit, PairedDraftRequest, Reply,
    quote::reply_words,
};

const UNSAVED: &str = "Could not confirm the saved draft. Check it before sending.";
const UNSENT: &str = "The computer did not confirm this message. Check the conversation before \
                      sending it again.";
const UNKNOWN: &str = "The computer did not confirm this action. Check the conversation before \
                       trying again.";

pub(in crate::devices) enum Change {
    /// The copy gets these words.
    Save(Words),
    /// A person has read the reply that may not have arrived.
    Clear(String),
    /// The copy goes to the device. It has these words.
    Send(Words),
    /// Everything else, and a reply to a device without a copy here.
    Act(PairedChatAction),
}

/// A change that the host has not answered yet.
pub(in crate::devices) struct Asked {
    pub ticket: u64,
    pub change: Change,
}

/// What a page does after an answer.
pub(in crate::devices) enum Outcome {
    /// The copy is what this window wants.
    Kept,
    /// The device gets it now, and this ticket has the end of it. A reply
    /// without one waits in the copy.
    Goes {
        ticket: Option<u64>,
        notice: Option<String>,
    },
    /// Nothing changed. A reply that waited for this is in the box again.
    Refused { error: String, stops: bool },
    /// The reply did not go out, or nobody knows.
    Unsent(String),
    /// Nobody knows whether the device got it.
    Lost(String),
}

impl LocalChat {
    pub fn written(&self) -> Words {
        Words {
            text: self.draft.clone(),
            quote: self.quote.clone(),
        }
    }

    fn put(&mut self, words: Words) {
        self.draft = words.text;
        self.quote = words.quote;
    }

    /// The host still has to answer, or something waits for the change before
    /// it.
    pub fn changing(&self) -> bool {
        self.asked.is_some() || self.next.is_some() || self.act.is_some()
    }

    /// A reply left the box, and its host has not answered yet.
    pub fn leaving(&self) -> bool {
        let reply = |request: &PairedChatAction| matches!(request, PairedChatAction::Send { .. });
        let sends = |asked: &Asked| match &asked.change {
            Change::Send(_) => true,
            Change::Act(request) => reply(request),
            _ => false,
        };
        self.next.is_some()
            || self.act.as_ref().is_some_and(reply)
            || self.asked.as_ref().is_some_and(sends)
    }

    /// The box differs from the copy of the host.
    pub fn edited(&self) -> bool {
        self.saved.as_ref().is_some_and(|saved| self.differs(saved))
    }

    /// The words leave the box and show as on their way. They wait for the
    /// change before them.
    pub fn send(&mut self) {
        let words = Words {
            text: mem::take(&mut self.draft),
            quote: self.quote.take(),
        };
        self.local_reply = Some(LocalReply {
            id: None,
            text: reply_words(words.quote.as_ref(), &words.text),
            status: LocalDelivery::Sending,
        });
        self.next = Some(words);
    }

    /// What the host gets next. The copy has the words of a reply before it
    /// goes out.
    pub fn following(&mut self) -> Option<Change> {
        if self.asked.is_some() {
            return None;
        }
        if self.act.is_some() {
            return self.acting();
        }
        if self.uncertain.is_some() || self.changed_scope {
            return None;
        }
        let saved = self.saved.as_ref()?;
        let has = |words: &Words| saved.text == words.text && saved.quote == words.quote;
        match self.next.take() {
            Some(words) if has(&words) => Some(Change::Send(words)),
            Some(words) => {
                self.next = Some(words.clone());
                Some(Change::Save(words))
            }
            None => {
                let words = self.written();
                (!has(&words)).then_some(Change::Save(words))
            }
        }
    }

    /// The request that waits, also after a draft that could not be saved.
    pub fn acting(&mut self) -> Option<Change> {
        let free = self.asked.is_none();
        self.act.take_if(|_| free).map(Change::Act)
    }

    pub fn request(&self, device: &str, task: &str, change: &Change) -> Option<Action> {
        let edit = match change {
            Change::Save(words) => PairedDraftEdit::Save {
                text: words.text.clone(),
                quote: words.quote.clone(),
            },
            Change::Clear(id) => PairedDraftEdit::Clear { id: id.clone() },
            Change::Send(_) => PairedDraftEdit::Send,
            Change::Act(request) => {
                return Some(Action::StartDeviceChatAction {
                    device: device.into(),
                    task: task.into(),
                    request: request.clone(),
                });
            }
        };
        let saved = self.saved.as_ref()?;
        Some(Action::EditPairedChatDraft {
            request: PairedDraftRequest {
                device: device.into(),
                task: task.into(),
                runner: saved.runner.clone(),
                conversation: saved.conversation.clone(),
                scope: saved.scope.clone(),
                version: saved.version,
                edit,
            },
        })
    }

    /// Follows the answer to the change that is out.
    pub fn answered(&mut self, reply: io::Result<Reply>) -> Option<Outcome> {
        let change = self.asked.take()?.change;
        self.answered_at = Some(Instant::now());
        let error = |reply, otherwise: &str| match reply {
            Ok(Reply::Error(error)) => error,
            _ => otherwise.to_owned(),
        };
        Some(match (change, reply) {
            (Change::Save(words), Ok(Reply::PairedChatDraft(saved))) => {
                if self.next.as_ref() == Some(&words) {
                    // The host can keep them in another form.
                    self.next = Some(Words {
                        text: saved.text.clone(),
                        quote: saved.quote.clone(),
                    });
                }
                let same = self.next.is_none() && self.written() == words;
                self.follow(saved, same);
                Outcome::Kept
            }
            (Change::Clear(_), Ok(Reply::PairedChatDraft(saved))) => {
                self.follow(saved, false);
                Outcome::Kept
            }
            (Change::Save(_) | Change::Clear(_), reply) => Outcome::Refused {
                error: error(reply, UNSAVED),
                stops: self.stop(),
            },
            (
                Change::Send(_),
                Ok(Reply::PairedChatDraftTicket {
                    draft,
                    ticket,
                    notice,
                }),
            ) => {
                let empty = !self.has_draft();
                self.follow(draft, empty);
                Outcome::Goes { ticket, notice }
            }
            (Change::Send(words), Err(_)) => {
                // The next report has the copy, and that tells whether it went
                // out.
                self.uncertain = Some(words);
                self.unconfirmed();
                Outcome::Unsent(UNSENT.into())
            }
            (Change::Send(words), reply) => {
                self.give_back(words);
                Outcome::Unsent(error(reply, UNSENT))
            }
            (Change::Act(_), Ok(Reply::DeviceChatTicket { ticket, message_id })) => {
                if let Some(reply) = &mut self.local_reply
                    && reply.id.is_none()
                {
                    reply.id = message_id;
                }
                Outcome::Goes {
                    ticket: Some(ticket),
                    notice: None,
                }
            }
            (Change::Act(request), Ok(Reply::Error(error))) => {
                if let PairedChatAction::Send { text, quote } = request {
                    self.give_back(Words { text, quote });
                }
                Outcome::Refused { error, stops: true }
            }
            (Change::Act(_), _) => {
                self.unconfirmed();
                Outcome::Lost(UNKNOWN.into())
            }
        })
    }

    /// The host has this copy now.
    pub fn follow(&mut self, saved: PairedChatDraft, restore_text: bool) {
        let moved = self.saved.as_ref().is_some_and(|previous| {
            previous.scope != saved.scope
                || previous.conversation != saved.conversation
                || previous.runner != saved.runner
        });
        if moved {
            self.discard_answers();
        }
        if restore_text {
            self.draft.clone_from(&saved.text);
            self.quote.clone_from(&saved.quote);
            self.changed_scope = false;
        }
        // A reply that is still in the copy did not go out. After a new
        // pairing the copy says nothing about one that it doesn't have.
        let stayed = self.uncertain.take().filter(|words| {
            let went = saved
                .pending
                .as_ref()
                .is_some_and(|sent| sent.text == words.text && sent.quote == words.quote);
            !went && (moved || saved.text == words.text && saved.quote == words.quote)
        });
        if let Some(words) = stayed.filter(|_| !restore_text) {
            self.give_back(words);
        }
        let previous = self.local_reply.take();
        self.local_reply = saved.pending.as_ref().map(|pending| LocalReply {
            id: Some(pending.id.clone()),
            text: reply_words(pending.quote.as_ref(), &pending.text),
            status: previous
                .as_ref()
                .filter(|reply| reply.id.as_ref() == Some(&pending.id))
                .map_or(LocalDelivery::Unconfirmed, |reply| reply.status),
        });
        if self.local_reply.is_none() && self.leaving() {
            self.local_reply = previous;
        }
        self.saved = Some(saved);
    }

    /// The words are in the box again, before those that someone wrote since.
    fn give_back(&mut self, words: Words) {
        self.local_reply = None;
        let newer = self.written();
        self.put(words.and(newer));
    }

    fn unconfirmed(&mut self) {
        if let Some(reply) = &mut self.local_reply
            && reply.status == LocalDelivery::Sending
        {
            reply.status = LocalDelivery::Unconfirmed;
        }
    }

    /// A reply that waits does not go out. Returns whether there was one.
    fn stop(&mut self) -> bool {
        let words = self.next.take();
        let stops = words.is_some();
        if let Some(words) = words {
            self.give_back(words);
        }
        stops
    }

    /// The host of this computer started again, so nobody answers any more.
    /// Returns whether only this window has something in it.
    pub fn reconnected(&mut self) -> bool {
        self.discard_answers();
        self.answered(Err(io::Error::other("The connection to Togle was lost")));
        self.stop();
        if let Some(PairedChatAction::Send { text, quote }) = self.act.take() {
            self.give_back(Words { text, quote });
        }
        self.edited() || self.uncertain.is_some()
    }
}
