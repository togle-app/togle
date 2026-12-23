//! The turns from before the ones that a paired device reports all the time.
//! They show once someone asks for them, and only while the device shares them.
use togle_native_terminal::ui::Earlier;
use togle_session::{PairedChat, PairedChatMessage, PairedChatPage, keep_older};

#[derive(Default)]
pub(in crate::devices) struct History {
    page: Option<PairedChatPage>,
    /// The request on its way.
    ticket: Option<u64>,
    failed: bool,
}

impl History {
    pub fn messages(&self) -> &[PairedChatMessage] {
        self.page.as_ref().map_or(&[], |page| &page.messages)
    }

    /// The turn that the device can read on from.
    pub fn before<'a>(&'a self, view: &'a PairedChat) -> Option<&'a str> {
        let page = self.page.as_ref();
        let first = page.map_or(&view.earlier, |page| &page.earlier);
        first.as_deref().filter(|_| view.shares_history)
    }

    pub fn state(&self, view: &PairedChat) -> Earlier {
        match self.before(view) {
            None => Earlier::Complete,
            Some(_) if self.ticket.is_some() => Earlier::Reading,
            Some(_) if self.failed => Earlier::Failed,
            Some(_) => Earlier::Offered,
        }
    }

    pub fn ticket(&self) -> Option<u64> {
        self.ticket
    }

    /// The host took the request, or refused it.
    pub fn asked(&mut self, ticket: Option<u64>) {
        self.failed = ticket.is_none();
        self.ticket = ticket;
    }

    pub fn answered(&mut self, page: Option<PairedChatPage>, view: &PairedChat) {
        self.ticket = None;
        let page = page.filter(|page| {
            view.shares_history
                && page.conversation == view.conversation
                && page.earlier.as_deref() != self.before(view)
        });
        self.failed = page.is_none();
        if let Some(mut page) = page {
            if let Some(loaded) = self.page.take() {
                page.messages.extend(loaded.messages);
            }
            self.page = Some(page);
        }
    }

    /// A new report takes the place of `last`.
    pub fn follow(&mut self, last: &mut PairedChat, next: &PairedChat) {
        let Some(page) = &mut self.page else {
            return;
        };
        let before = std::mem::take(&mut last.messages);
        let leads_up = next.shares_history
            && page.conversation == next.conversation
            && keep_older(&mut page.messages, before, &next.messages, |turn| {
                turn.cursor.as_deref()
            });
        if !leads_up {
            *self = Self::default();
        }
    }
}
