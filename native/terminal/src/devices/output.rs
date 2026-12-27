//! The output of a shell on a paired computer, on its way into the draft for
//! the agent beside it. The draft waits on this computer until the person
//! sends it, and only that agent gets it.
use super::PairedSessions;
use crate::{
    chat::{Handed, Place, READS},
    shell_help::{Reader, Refusal, no_agent, no_draft, refused},
};
use eframe::egui::Context;
use togle_native_host::Client;
use togle_native_terminal::{lend, ui::provider_for};
use togle_session::{PairedChatAction, PairedChatPrompt, PairedQueue, shell::UNCLEAR};

struct Talk<'a> {
    paired: &'a mut PairedSessions,
    client: &'a mut Client,
}

impl PairedSessions {
    /// Someone decides about an output, also while the conversation shows.
    pub(super) fn shell_output(&mut self, ctx: &Context, client: &mut Client) {
        let asked = self.terminals.asked.take();
        let mut to = Talk {
            paired: self,
            client,
        };
        // The dialog reads the draft while it changes its own words.
        let note = lend::part(
            &mut to,
            |to| &mut to.paired.terminals.help,
            |to, help| {
                let mut note = None;
                if let Some(number) = asked {
                    let place = to.place().map(|_| ());
                    if let Some((shell, name)) = to.paired.terminals.shell(number) {
                        note = help.read(ctx, shell, name, place);
                    }
                }
                note.or(help.output(ctx, to))
            },
        );
        if let Some(note) = note {
            self.terminals.tell(note);
        }
    }
}

impl Reader for Talk<'_> {
    fn agent(&self) -> String {
        let program = &self.paired.terminals.program;
        let known = provider_for(program);
        known.map_or_else(|| program.clone(), |provider| provider.label().into())
    }

    fn place(&self) -> Result<Place<'_>, Refusal> {
        let paired = &*self.paired;
        let program = paired.terminals.program.as_str();
        let agent = self.agent();
        if program == "terminal" {
            return Err(no_agent());
        }
        if provider_for(program).is_none() {
            return Err(no_draft(&agent));
        }
        let refuse = |why: String| Err(refused(&agent, why));
        let key = paired.selected.as_ref().map(|(key, _)| key);
        let row = paired.sessions.iter().find(|row| Some(&row.key) == key);
        if !row.is_some_and(|row| row.can_read) {
            return refuse(format!(
                "{} doesn’t share this conversation with you. Mark the output, copy it and paste it into the terminal of the agent.",
                paired.terminals.computer
            ));
        }
        if paired.terminals.agent_ended() {
            return refuse(format!("{agent} is not running. Continue it first."));
        }
        let chat = &paired.chat;
        if chat.local.saved.is_none()
            && let Some(why) = &chat.view.draft_error
        {
            return refuse(why.clone());
        }
        let fresh = paired.chat_confirmed.is_some() && paired.notice.is_none();
        if !fresh || chat.local.saved.is_none() {
            return Err(Refusal {
                soon: true,
                ..refused(&agent, READS)
            });
        }
        if chat.local.changed_scope || chat.check_send || chat.draft_unsaved() {
            return refuse(format!(
                "Check your draft for {agent} in the conversation first."
            ));
        }
        let view = &chat.view;
        let asks = |prompt: &PairedChatPrompt| matches!(prompt, PairedChatPrompt::Question { .. });
        let quote = chat.local.quote.as_ref();
        let quotes = self.client.supports_chat_quotes() && view.accepts_quotes;
        let refused = if view.pending.iter().any(|request| asks(&request.prompt)) {
            Some(format!(
                "{agent} waits for your answer. Keep this as a draft until then."
            ))
        } else if chat.sending || chat.local.leaving() || chat.waiting_for_receipt() {
            Some(format!(
                "Your last message to {agent} is still on its way. Keep this as a draft until then."
            ))
        } else if view.queue.as_ref().is_some_and(PairedQueue::is_full) {
            Some(PairedQueue::FULL.to_owned())
        } else if !view.can_send {
            Some(format!(
                "{agent} takes no message from here now. Keep this as a draft."
            ))
        } else if quote.is_some() && !quotes {
            Some("Your draft has a quote that can’t go along. Keep this as a draft.".into())
        } else {
            None
        };
        Ok(Place {
            text: &chat.local.draft,
            quote: quote.map(|quote| quote.as_str()),
            pictures: 0,
            waits: view.holds || view.asks.is_some(),
            refused,
        })
    }

    fn put(&mut self, _: &Context, text: &str, send: bool) -> Result<(), String> {
        let paired = &mut *self.paired;
        let before = std::mem::replace(&mut paired.chat.local.draft, text.to_owned());
        paired.chat.notice = None;
        paired.save_draft(self.client);
        if paired.chat.draft_unsaved() {
            paired.chat.local.draft = before;
            return Err(paired.chat.notice.take().unwrap_or(UNCLEAR.into()));
        }
        if !send {
            paired.read_chat();
            paired.chat.show_draft();
            return Ok(());
        }
        let quote = paired.chat.local.quote.clone();
        let text = text.to_owned();
        paired.chat_action(self.client, PairedChatAction::Send { text, quote });
        if paired.chat.sending {
            return Ok(());
        }
        Err(paired.chat.notice.take().unwrap_or(UNCLEAR.into()))
    }

    /// A message that did not go out is in the reply box again, and one that
    /// nobody confirmed needs a look at the conversation. Both show there.
    fn handed(&mut self, ctx: &Context) -> Option<Handed> {
        let chat = &mut self.paired.chat;
        if chat.sending || chat.local.leaving() {
            return Some(Handed::Open);
        }
        if chat.notice.is_none() && !chat.check_send && !chat.unconfirmed() {
            return Some(Handed::Taken);
        }
        ctx.request_repaint();
        chat.show_draft();
        self.paired.read_chat();
        None
    }
}

#[cfg(test)]
mod tests;
