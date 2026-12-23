//! The turns of a conversation, from the oldest one shown to what the agent
//! does now.
use super::{DESKTOP, Pressed, images};
use crate::tasks::ReviewPane;
use eframe::egui::{Id, Ui};
use togle_native_terminal::ui::{
    Earlier, ReplyAction, ReplyDock, Said, Talk, Ticks, Uncertain,
    page::{SmallStyle, Words, small_button},
    unconfirmed_note,
};
use togle_session::{
    Action, Chat, ChatMessage, ChatMeta, Delivery, LegacyReceipt, QueuedMessage, Session,
};

#[derive(Clone, Copy)]
pub(super) struct Thread<'a> {
    pub session: &'a Session,
    pub view: &'a Chat,
    /// Older turns that a person asked for.
    pub loaded: &'a [ChatMessage],
    /// The host has more of them.
    pub earlier: Earlier,
    pub can_quote: bool,
}

impl<'a> Thread<'a> {
    fn messages(self) -> impl Iterator<Item = &'a ChatMessage> {
        self.loaded.iter().chain(&self.view.messages)
    }

    /// Messages that left the reply box and are not in the agent's record.
    /// Those that only wait stand over the reply box.
    fn outgoing(self) -> impl Iterator<Item = &'a QueuedMessage> {
        let waits =
            |row: &&QueuedMessage| row.state != Delivery::Queued || row.legacy_receipt.is_some();
        self.view.queued.iter().filter(waits)
    }

    /// Returns whether someone asked for the agent's own screen.
    pub fn show(
        self,
        ui: &mut Ui,
        id: Id,
        dock: &ReplyDock,
        mut pane: Option<&mut ReviewPane<'_>>,
        pressed: &mut Pressed,
        pictures: &mut images::Pictures,
    ) -> bool {
        let questions = self.messages().filter(|row| row.user).take(3).count();
        let talk = Talk::new(ui, id, pane.is_some(), self.can_quote, questions);
        let mut opens = false;
        let earlier = talk.show(ui, dock, self.earlier, |ui, talk| {
            let mut rows = self.messages().peekable();
            let mut nothing = rows.peek().is_none();
            if let Some((pane, page)) = pane.as_deref_mut().zip(talk.page()) {
                let brief = rows
                    .peek()
                    .copied()
                    .filter(|row| self.earlier == Earlier::Complete && row.user)
                    .and_then(|row| row.meta.brief(&row.text, !row.images.is_empty()));
                if talk.part(ui, |ui| pane.heading(ui, page, brief)) {
                    rows.next();
                }
            }
            talk.earlier(ui);
            for row in rows {
                self.message(ui, talk, row, pressed, pictures);
            }
            for row in self.outgoing() {
                nothing = false;
                opens |= self.on_its_way(ui, talk, row, pressed);
            }
            let resolved = pane.as_ref().is_some_and(|pane| pane.resolved());
            // An external agent can be actively writing to its transcript
            // while Chat has no terminal input channel.
            let working = self.view.working
                && (!self.view.disconnected || self.session.outside.is_some())
                && !resolved;
            let answered = self.view.messages.last().is_some_and(|row| !row.user);
            talk.progress(ui, working, self.view.progress.as_deref(), answered);
            if nothing && !working && self.view.pending.is_empty() {
                talk.note(ui, self.silence(pane.is_some()));
            }
            if let Some(pane) = pane
                && pane.decides()
            {
                talk.part(ui, |ui| pane.actions(ui));
            }
        });
        if earlier {
            self.ask_earlier(pressed);
        }
        opens
    }

    fn silence(self, task: bool) -> &'static str {
        match (self.session.opens_terminal(), task) {
            (false, _) => "Nothing yet.",
            (true, true) => "Nothing said yet. Choose Open agent to see the terminal.",
            (true, false) => "Nothing said yet. Choose Terminal to see the agent’s screen.",
        }
    }

    fn ask_earlier(self, pressed: &mut Pressed) {
        pressed.earlier = self.messages().next().map(|row| row.id.clone());
    }

    fn message(
        self,
        ui: &mut Ui,
        talk: &mut Talk<'a>,
        row: &'a ChatMessage,
        pressed: &mut Pressed,
        pictures: &mut images::Pictures,
    ) {
        let session = self.session.id;
        let key = (session, &row.id);
        let said = Said {
            text: &row.text,
            meta: row.meta,
            pictures: !row.images.is_empty(),
        };
        let action = if row.user {
            let ticks = row.meta.into();
            talk.person(ui, key, said, ticks, |ui| {
                pictures.show(ui, &row.id, &row.images, pressed)
            });
            None
        } else {
            talk.agent(ui, key, said, |ui| {
                pictures.show(ui, &row.id, &row.images, pressed)
            })
        };
        match action {
            Some(ReplyAction::Copy(text)) => ui.ctx().copy_text(text.to_owned()),
            Some(ReplyAction::Quote(quote)) => pressed.quote = Some(quote),
            Some(ReplyAction::Activity(_)) | None => {}
        }
    }

    fn on_its_way(
        self,
        ui: &mut Ui,
        talk: &mut Talk<'a>,
        row: &'a QueuedMessage,
        pressed: &mut Pressed,
    ) -> bool {
        let session = self.session.id;
        let said = Said {
            text: &row.text,
            meta: ChatMeta::default(),
            pictures: !row.images.is_empty(),
        };
        let ticks = if row.state == Delivery::Sending {
            Ticks::Waiting
        } else {
            Ticks::Unconfirmed
        };
        let connected = !self.view.disconnected;
        let mut opens = false;
        talk.person(ui, ("outgoing", session, row.id), said, ticks, |ui| {
            images::said(ui, &row.images, session, pressed);
            let forget = if let Some(receipt) = row.legacy_receipt {
                Words::Small.show(ui, DESKTOP, before(receipt));
                connected && small_button(ui, DESKTOP, "Dismiss", SmallStyle::Quiet, true).clicked()
            } else if row.state == Delivery::Unconfirmed {
                let terminal = connected && self.session.opens_terminal();
                match unconfirmed_note(ui, terminal, connected) {
                    Some(Uncertain::OpenTerminal) => opens = true,
                    Some(Uncertain::Dismiss) => return pressed.act(self.forget(row)),
                    None => {}
                }
                false
            } else {
                false
            };
            if forget {
                pressed.act(self.forget(row));
            }
        });
        opens
    }

    fn forget(self, row: &QueuedMessage) -> Action {
        Action::RemoveCodexMessage {
            session: self.session.id,
            message: row.id,
        }
    }
}

/// Where a message stood when the older app closed.
fn before(receipt: LegacyReceipt) -> &'static str {
    match receipt {
        LegacyReceipt::TogleQueue => "Previously waiting in Togle",
        LegacyReceipt::AgentQueue => "Previously in the agent’s queue",
        LegacyReceipt::Sending => "Previously sending",
        LegacyReceipt::HandedToAgent => "Previously handed to the agent",
        LegacyReceipt::Failed => "Previous send failed",
    }
}
