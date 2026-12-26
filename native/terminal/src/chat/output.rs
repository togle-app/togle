//! The output of a shell on its way into the draft of the agent.
use super::{ChatPanel, QUOTE, Request, post::Line, provider, requests};
use eframe::egui::Context;
use togle_native_host::Client;
use togle_session::{PairedQueue, Session};

/// The draft of the agent as it stands before an output goes into it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Place<'a> {
    pub text: &'a str,
    pub quote: Option<&'a str>,
    pub pictures: usize,
    /// The agent works, so a message waits until it is ready.
    pub waits: bool,
    /// Why a message can't go to the agent now. The draft can still wait.
    pub refused: Option<String>,
}

/// Why nobody knows the draft of the agent yet.
pub(crate) const READS: &str = "Togle still reads the conversation. Try again in a moment.";

/// What became of a message with an output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Handed {
    /// The host has not answered yet.
    Open,
    Taken,
    Refused(String),
}

/// A message with an output, and the draft that it began with.
pub(super) struct Message {
    row: u64,
    text: String,
    before: String,
    end: Handed,
}

impl ChatPanel {
    /// Fails with the reason when the draft itself can't take anything.
    pub(crate) fn place(&self, original: &Session) -> Result<Place<'_>, String> {
        let agent = provider(original).label();
        if original.elsewhere() {
            return Err(format!(
                "{agent} runs in a window of its own. Copy the output there."
            ));
        }
        let Some(view) = &self.view else {
            return Err(READS.into());
        };
        if original.ended || view.disconnected {
            return Err(format!("{agent} is not running. Continue it first."));
        }
        if self.draft.conflict {
            return Err(format!(
                "Your draft for {agent} changed in another window. Save one of them in the conversation first."
            ));
        }
        let copied = view.draft.images.iter().any(|image| image.copied);
        let refused = if requests::question(&view.pending).is_some() {
            Some(format!(
                "{agent} waits for your answer. Keep this as a draft until then."
            ))
        } else if !view.queue.accepts {
            Some(PairedQueue::FULL.to_owned())
        } else if copied {
            Some(
                "Your draft holds a copied picture. Save the picture in the conversation first."
                    .into(),
            )
        } else {
            None
        };
        Ok(Place {
            text: &self.draft.text,
            quote: self.draft.quote.as_ref().map(|quote| quote.as_str()),
            pictures: view.draft.images.len(),
            waits: view.queue.holds || view.asks.is_some(),
            refused,
        })
    }

    /// The conversation is on its way.
    pub(crate) fn reads(&self, original: &Session) -> bool {
        self.view.is_none() && !original.elsewhere()
    }

    /// Makes these words the draft, and sends them only when `send` says so.
    /// `handed` tells what became of them then.
    pub(crate) fn put(
        &mut self,
        ctx: &Context,
        client: &Client,
        session: u64,
        text: &str,
        send: bool,
    ) -> Result<(), String> {
        let line = Line {
            ctx,
            endpoint: client.endpoint(),
            session,
        };
        // Words that come back belong to the draft first.
        self.collect(line, client);
        if self.draft.quote.is_some() && !client.supports_chat_quotes() {
            return Err(QUOTE.into());
        }
        if self.draft.conflict {
            return Err(self.error.clone().unwrap_or_default());
        }
        let before = std::mem::replace(&mut self.draft.text, text.to_owned());
        self.error = None;
        self.save(line, client, None);
        if !send || self.draft.conflict {
            // A question of the agent would hide the box with the draft.
            self.queue_box = self.view.as_ref().is_some_and(|view| view.asks.is_some());
            self.focus_reply = true;
        }
        if !send {
            return Ok(());
        }
        let row = match self.draft.conflict {
            true => None,
            false => self.request(line, client, Request::Send { interrupt: false }),
        };
        let row = row.ok_or_else(|| self.error.clone().unwrap_or_default())?;
        self.handed = Some(Message {
            row,
            text: text.to_owned(),
            before,
            end: Handed::Open,
        });
        Ok(())
    }

    /// The host answered for these rows.
    pub(super) fn told(&mut self, rows: &[u64], end: &Handed) {
        if let Some(message) = &mut self.handed
            && rows.contains(&message.row)
        {
            message.end = end.clone();
        }
    }

    /// What became of the message, once the host knows. After a refusal the
    /// dialog has its words and the draft is what it was before, unless
    /// someone wrote more in the meantime.
    pub(crate) fn handed(
        &mut self,
        ctx: &Context,
        client: &Client,
        session: u64,
    ) -> Option<Handed> {
        if self.handed.as_ref()?.end == Handed::Open {
            return Some(Handed::Open);
        }
        let message = self.handed.take()?;
        let refused = matches!(message.end, Handed::Refused(_));
        if refused && !self.draft.conflict && self.draft.text == message.text {
            let line = Line {
                ctx,
                endpoint: client.endpoint(),
                session,
            };
            self.draft.text = message.before;
            self.error = None;
            self.save(line, client, None);
        }
        Some(message.end)
    }
}
