//! The turns of a conversation, from the oldest one shown to what the agent
//! does now.
use super::{Pressed, Request, images};
use eframe::egui::{Id, Ui};
use togle_native_terminal::ui::{
    BannerButton, Earlier, ReplyAction, ReplyDock, Said, Talk, Ticks, Uncertain, page::SmallStyle,
    remark, unconfirmed_note,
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
    /// What left the box and is not in `view` yet.
    pub sending: &'a [&'a QueuedMessage],
}

impl<'a> Thread<'a> {
    pub fn messages(self) -> impl Iterator<Item = &'a ChatMessage> {
        self.loaded.iter().chain(&self.view.messages)
    }

    /// Messages that left the reply box and are not in the agent's record.
    /// Those that only wait stand over the reply box. What a device wrote that
    /// lost its access waits for nothing, so it stands here too.
    pub fn outgoing(self) -> impl Iterator<Item = &'a QueuedMessage> {
        let left = |row: &&QueuedMessage| !row.waits() || row.legacy_receipt.is_some();
        let sending = self.sending.iter().copied();
        self.view.queued.iter().filter(left).chain(sending)
    }

    /// Returns whether someone asked for the agent's own screen.
    pub fn show(
        self,
        ui: &mut Ui,
        id: Id,
        dock: &ReplyDock,
        pressed: &mut Pressed,
        pictures: &mut images::Pictures,
    ) -> bool {
        let questions = self.messages().filter(|row| row.user).take(3).count();
        let talk = Talk::new(ui, id, false, self.can_quote, questions);
        let mut opens = false;
        let earlier = talk.show(ui, dock, self.earlier, |ui, talk| {
            let mut rows = self.messages().peekable();
            let mut nothing = rows.peek().is_none();
            talk.earlier(ui);
            for row in rows {
                self.message(ui, talk, row, pressed, pictures);
            }
            for row in self.outgoing() {
                nothing = false;
                opens |= self.on_its_way(ui, talk, row, pressed);
            }
            // An external agent can be actively writing to its transcript
            // while Chat has no terminal input channel.
            let working =
                self.view.working && (!self.view.disconnected || self.session.outside.is_some());
            let answered = self.view.messages.last().is_some_and(|row| !row.user);
            talk.progress(ui, working, self.view.progress.as_deref(), answered);
            if nothing && !working && self.view.pending.is_empty() {
                talk.note(ui, self.silence(false));
            }
        });
        if earlier {
            self.ask_earlier(pressed);
        }
        opens
    }

    pub fn silence(self, task: bool) -> &'static str {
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
            sender: row.sender.as_deref(),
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
            sender: row.sender.as_deref(),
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
            let button = |label, asks| BannerButton {
                label,
                style: SmallStyle::Quiet,
                enabled: true,
                action: asks,
            };
            let dismiss = connected.then(|| button("Dismiss", None));
            let dismiss = dismiss.into_iter();
            let pressed_here = if let Some(receipt) = row.legacy_receipt {
                remark(ui, "receipt", before(receipt), dismiss.collect())
            } else if let Some(note) = agent_notice(row) {
                remark(ui, "agent-reminder", note, dismiss.collect())
            } else if let Some(why) = kept_back(row) {
                let edit = connected.then(|| button("Edit", Some(Request::Edit(row.id))));
                remark(
                    ui,
                    "withheld",
                    why,
                    edit.into_iter().chain(dismiss).collect(),
                )
            } else if row.state == Delivery::Unconfirmed {
                let terminal = connected && self.session.opens_terminal();
                match unconfirmed_note(ui, terminal, connected) {
                    Some(Uncertain::OpenTerminal) => {
                        opens = true;
                        None
                    }
                    Some(Uncertain::Dismiss) => Some(None),
                    None => None,
                }
            } else {
                None
            };
            match pressed_here {
                Some(Some(request)) => pressed.request = Some(request),
                Some(None) => pressed.act(self.forget(row)),
                None => {}
            }
        });
        opens
    }

    pub fn forget(self, row: &QueuedMessage) -> Action {
        Action::RemoveCodexMessage {
            session: self.session.id,
            message: row.id,
        }
    }
}

/// A reminder is separate from the actual message. It must never be
/// edited as a person's request or retried by pressing Enter.
pub(super) fn agent_notice(row: &QueuedMessage) -> Option<&'static str> {
    if !row.by_session() {
        return None;
    }
    kept_back(row).or_else(|| {
        (row.state == Delivery::Unconfirmed)
            .then_some("Reminder unconfirmed. Check Agent messages for the delivery status.")
    })
}

/// Why a message of another device stays here.
pub(super) fn kept_back(row: &QueuedMessage) -> Option<&'static str> {
    if row.withheld {
        Some("Not sent. The device that wrote this has no access any more.")
    } else if row.apart {
        Some("Not sent yet. The device that wrote this is paired through another Togle service.")
    } else {
        None
    }
}

/// Where a message stood when the older app closed.
pub(super) fn before(receipt: LegacyReceipt) -> &'static str {
    match receipt {
        LegacyReceipt::TogleQueue => "Previously waiting in Togle",
        LegacyReceipt::AgentQueue => "Previously in the agent’s queue",
        LegacyReceipt::Sending => "Previously sending",
        LegacyReceipt::HandedToAgent => "Previously handed to the agent",
        LegacyReceipt::Failed => "Previous send failed",
    }
}
