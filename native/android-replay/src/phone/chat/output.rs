//! The last output of a terminal as a draft for the agent beside it. It waits
//! for the conversation, and only the person sends it.
use super::{Phone, chat_draft};
use eframe::egui::Context;
use togle_native_terminal::view;
use togle_session::shell::Output;

const ADDED: &str =
    "Output added to your draft. Check it for passwords or keys before you send it.";
const FULL: &str = "This phone keeps no more drafts. Send or clear one, then ask again.";

#[derive(Default)]
pub(in crate::phone) struct Handing {
    waits: Option<Waiting>,
    /// The draft has it, and a note says so.
    says: bool,
}

/// An output whose conversation this phone has not read yet.
struct Waiting {
    output: Output,
    /// What the phone calls that terminal.
    name: String,
}

impl Phone {
    /// Opens the conversation with the agent of this terminal. The output
    /// goes into its draft there.
    pub(in crate::phone) fn ask_about_output(
        &mut self,
        host: &str,
        task: &str,
        output: Output,
        name: String,
    ) {
        self.error = None;
        self.open_conversation(host, task);
        self.terminal_output = Handing {
            waits: Some(Waiting { output, name }),
            says: false,
        };
    }

    /// Puts the output below the words that are in the draft already. A
    /// conversation has its own draft only once it is read, so the output
    /// waits until then.
    pub(super) fn hand_output(&mut self, ctx: &Context, host: &str) {
        if let Some(chat) = &self.chat
            && let Some(Waiting { output, name }) = self.terminal_output.waits.take()
        {
            let key = chat.draft_key();
            if let Some(draft) = chat_draft::open(&mut self.drafts, host, &key) {
                draft.text = output.draft(&draft.text, &name);
                self.terminal_output.says = true;
                self.draft_edited(ctx);
            } else {
                self.error = Some(FULL.into());
            }
        }
        if self.terminal_output.says {
            let seen = view::passing(ctx, true, ADDED, None, || ());
            self.terminal_output.says = seen.actions.is_empty();
        }
    }
}
