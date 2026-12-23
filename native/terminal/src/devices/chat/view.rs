//! The Chat of an agent on a paired device. It has the parts of the Chat of an
//! agent here, and shows only what that device reported.
use super::{ChatControls, LocalDelivery};
use crate::devices::project_tasks::Conversation;
use eframe::egui::{Frame, Id, Label, RichText, Ui};
use togle_native_terminal::ui::{
    self as shared, Asks, Density, Earlier, MessageAction, MessageQueue, QueueAction, Reopen,
    ReplyAction, ReplyBox, ReplyDock, Said, Talk, TerminalQuestion, Ticks, Turn, Uncertain,
    Waiting, chat_band, chat_foot, foot_line,
    page::{SmallStyle, Words, small_button},
    unconfirmed_note,
};
use togle_session::{
    ChatMeta, CliContinuation, PairedChatAction, PairedChatMessage, PairedChatPrompt,
    PairedChatRequest, PairedQueue, PairedReplyState, Quote,
};

const DESKTOP: Density = Density::Desktop;

/// What this computer knows about the conversation now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::devices) enum Report<'a> {
    Reading,
    Unavailable(&'a str),
    Current,
}

pub(in crate::devices) struct ChatPane<'a> {
    pub chat: &'a mut ChatControls,
    pub agent: &'a str,
    pub device: &'a str,
    pub report: Report<'a>,
    /// This computer may open the agent's terminal.
    pub terminal: bool,
    /// The host on this computer can send a quote along.
    pub quotes: bool,
}

/// What a person did in one frame.
#[derive(Default)]
pub(in crate::devices) struct Pressed {
    pub action: Option<PairedChatAction>,
    /// Opens the agent's own screen.
    pub terminal: bool,
    /// Reads the conversation again.
    pub refresh: bool,
    /// Reads the turns before the first one.
    pub earlier: bool,
    quote: Option<Quote>,
    /// The reply that may not have arrived is read.
    forget: bool,
}

/// A reply that left this computer.
#[derive(Clone, Copy)]
struct Outgoing<'a> {
    id: &'a str,
    text: &'a str,
    ticks: Ticks,
    /// The last one. No other reply goes out before its receipt.
    last: bool,
}

impl ChatPane<'_> {
    fn fresh(&self) -> bool {
        self.report == Report::Current
    }

    /// The draft here is the one that the host keeps for this conversation.
    fn settled(&self) -> bool {
        let chat = &self.chat;
        !chat.check_send && !chat.local.changed_scope && !chat.draft_unsaved()
    }

    fn may_write(&self) -> bool {
        self.fresh() && self.chat.view.can_send
    }

    /// Nothing more goes in until someone removes or sends a message.
    fn is_full(&self) -> bool {
        self.chat
            .view
            .queue
            .as_ref()
            .is_some_and(PairedQueue::is_full)
    }

    fn can_quote(&self) -> bool {
        let chat = &self.chat;
        self.quotes
            && self.may_write()
            && chat.view.accepts_quotes
            && !chat.check_send
            && !chat.local.changed_scope
    }

    fn can_send(&self) -> bool {
        self.may_write()
            && !self.is_full()
            && !self.chat.sending
            && !self.chat.settling
            && !self.chat.waiting_for_receipt()
            && self.settled()
            && (self.chat.local.quote.is_none() || self.can_quote())
    }

    /// The device can open the saved conversation again.
    fn offer(&self) -> Option<&CliContinuation> {
        let view = &self.chat.view;
        view.continuation.as_ref().filter(|offer| {
            self.fresh()
                && !view.working
                && !view.can_send
                && view.pending.is_empty()
                && offer.valid_for(view.conversation.as_deref())
        })
    }

    /// Whether the reply box shows. A question of the agent takes its place
    /// until someone wants to write a reply for later.
    fn writes(&self) -> bool {
        let asks = self.chat.view.asks.is_some() && !self.chat.queue_box;
        self.may_write() && !asks || self.chat.local.has_draft()
    }

    pub fn show(mut self, ui: &mut Ui, review: Option<&mut Conversation<'_>>) -> Pressed {
        let mut pressed = Pressed::default();
        let task = review.is_some();
        if !task {
            chat_band(ui);
        }
        let scope = ui.id().with(("paired-chat", &self.chat.view.conversation));
        let quote = self.chat.local.quote.is_some();
        let estimate = match (self.offer().is_some(), self.writes()) {
            (true, _) => 100.,
            (_, true) if quote => 110.,
            (_, true) => 60.,
            _ => 0.,
        };
        // The next frame knows the height.
        let dock = ReplyDock::new(ui, scope, estimate);
        self.thread(ui, scope, &dock, review, &mut pressed);
        dock.show(ui, |ui| {
            let field = scope.with("reply");
            chat_foot(ui, task, |ui| self.foot(ui, field, task, &mut pressed));
        });
        if pressed.forget {
            self.forget();
        }
        pressed
    }

    fn thread(
        &self,
        ui: &mut Ui,
        scope: Id,
        dock: &ReplyDock,
        mut review: Option<&mut Conversation<'_>>,
        pressed: &mut Pressed,
    ) {
        let view = &self.chat.view;
        let earlier = self.chat.history.state(view);
        let questions = self.messages().filter(|row| row.user).take(3).count();
        let talk = Talk::new(ui, scope, review.is_some(), self.can_quote(), questions);
        pressed.earlier = talk.show(ui, dock, earlier, |ui, talk| {
            let mut rows = self.messages().enumerate().peekable();
            if let Some((pane, page)) = review.as_deref_mut().zip(talk.page()) {
                let opening = rows.peek().map(|(_, row)| *row);
                let brief = opening
                    .filter(|row| row.user && earlier == Earlier::Complete)
                    .and_then(|row| row.meta.brief(&row.text, false));
                talk.part(ui, |ui| pane.heading(ui, page, brief));
                if brief.is_some() {
                    rows.next();
                }
            }
            talk.earlier(ui);
            self.note(ui, talk, pressed);
            for (index, row) in rows {
                self.message(ui, talk, index, row, pressed);
            }
            for row in self.outgoing() {
                self.on_its_way(ui, talk, row, pressed);
            }
            let answered = self.chat.local.local_reply.is_none()
                && view.messages.last().is_some_and(|row| !row.user);
            let working = self.fresh() && view.working;
            talk.progress(ui, working, view.progress.as_deref(), answered);
            if let Some(pane) = review
                && pane.decides()
            {
                talk.part(ui, |ui| pane.actions(ui));
            }
        });
    }

    /// The turns that someone asked for, then the ones of the last report.
    fn messages(&self) -> impl Iterator<Item = &PairedChatMessage> {
        let older = self.chat.history.messages();
        older.iter().chain(&self.chat.view.messages)
    }

    /// Says why nothing shows yet.
    fn note(&self, ui: &mut Ui, talk: &mut Talk<'_>, pressed: &mut Pressed) {
        match self.report {
            Report::Reading => talk.note(ui, "Reading the conversation…"),
            Report::Unavailable(problem) => {
                talk.note(ui, problem);
                pressed.refresh = talk.part(ui, |ui| {
                    small_button(ui, DESKTOP, "Try again", SmallStyle::Quiet, true).clicked()
                });
            }
            Report::Current => {
                let view = &self.chat.view;
                let silent = view.messages.is_empty()
                    && view.receipts.is_empty()
                    && view.pending.is_empty()
                    && !view.working
                    && self.chat.local.local_reply.is_none();
                if silent {
                    talk.note(ui, "Nothing yet.");
                }
            }
        }
    }

    fn message<'t>(
        &self,
        ui: &mut Ui,
        talk: &mut Talk<'t>,
        index: usize,
        row: &'t PairedChatMessage,
        pressed: &mut Pressed,
    ) {
        // An older host sends no cursor. Its rows are known by their place.
        let place = row.cursor.is_none().then_some(index);
        let key = (&self.chat.view.conversation, &row.cursor, place);
        let said = Said {
            text: &row.text,
            meta: row.meta,
            pictures: false,
        };
        if row.user {
            return talk.person(ui, key, said, row.meta.into(), |_| {});
        }
        match talk.agent(ui, key, said, |_| {}) {
            Some(ReplyAction::Copy(text)) => ui.ctx().copy_text(text.to_owned()),
            Some(ReplyAction::Quote(quote)) => pressed.quote = Some(quote),
            Some(ReplyAction::Activity(_)) | None => {}
        }
    }

    /// Replies from this computer that are not in the agent's record. One that
    /// only waits stands over the reply box and comes without its words.
    fn outgoing(&self) -> impl Iterator<Item = Outgoing<'_>> {
        let reply = self.chat.local.local_reply.as_ref();
        let last = reply.and_then(|reply| reply.id.as_deref());
        let receipts = self.chat.view.receipts.iter();
        let receipts = receipts.filter_map(move |receipt| {
            let ticks = match receipt.state {
                PairedReplyState::Delivered => return None,
                PairedReplyState::Queued => Ticks::Waiting,
                PairedReplyState::Unconfirmed => Ticks::Unconfirmed,
            };
            (last != Some(receipt.id.as_str())).then_some(Outgoing {
                id: &receipt.id,
                text: receipt.text.as_deref()?,
                ticks,
                last: false,
            })
        });
        receipts.chain(reply.map(|reply| Outgoing {
            id: reply.id.as_deref().unwrap_or("reply"),
            text: &reply.text,
            ticks: match reply.status {
                LocalDelivery::Sending => Ticks::Waiting,
                LocalDelivery::Accepted => Ticks::Sent,
                LocalDelivery::Unconfirmed => Ticks::Unconfirmed,
            },
            last: true,
        }))
    }

    fn on_its_way<'t>(
        &self,
        ui: &mut Ui,
        talk: &mut Talk<'t>,
        row: Outgoing<'t>,
        pressed: &mut Pressed,
    ) {
        let said = Said {
            text: row.text,
            meta: ChatMeta::default(),
            pictures: false,
        };
        let dismiss = row.last && !self.chat.sending && !self.chat.check_send;
        talk.person(ui, ("outgoing", row.id), said, row.ticks, |ui| {
            if row.ticks != Ticks::Unconfirmed {
                return;
            }
            match unconfirmed_note(ui, self.terminal, dismiss) {
                Some(Uncertain::OpenTerminal) => pressed.terminal = true,
                Some(Uncertain::Dismiss) => pressed.forget = true,
                None => {}
            }
        });
    }

    /// The person has read the reply that may not have arrived.
    fn forget(&mut self) {
        let local = &mut self.chat.local;
        if local.saved.is_some() {
            let id = local
                .local_reply
                .as_ref()
                .and_then(|reply| reply.id.clone());
            self.chat.clear_reply = id;
        } else {
            local.local_reply = None;
        }
    }

    fn foot(&mut self, ui: &mut Ui, field: Id, task: bool, pressed: &mut Pressed) {
        if self.fresh() {
            for request in &self.chat.view.pending {
                self.request(ui, request, pressed);
            }
        }
        let offered = self.offer().is_some();
        if let Some(offer) = self.offer() {
            let opens = matches!(self.chat.doing, Some(PairedChatAction::Continue { .. }));
            let reopen = match (self.chat.sending || opens, self.settled()) {
                (true, _) => Reopen::Running,
                (false, true) => Reopen::Offered,
                (false, false) => Reopen::Waits,
            };
            if shared::continue_session(ui, DESKTOP, None, reopen, None) {
                let offer = offer.clone();
                pressed.action = Some(PairedChatAction::Continue { offer });
            }
        }
        let problems = [&self.chat.notice, &self.chat.view.draft_error];
        for problem in problems.into_iter().flatten() {
            foot_line(ui, Words::Problem, problem);
        }
        self.recovery(ui);
        if self.fresh() {
            self.question(ui, pressed);
            self.queue(ui, pressed);
        }
        if self.writes() && !offered {
            if self.may_write() && self.is_full() {
                foot_line(ui, Words::Note, PairedQueue::FULL);
            }
            self.compose(ui, field, task, pressed);
        }
    }

    /// What the agent asks through Togle on that device.
    fn request(&self, ui: &mut Ui, row: &PairedChatRequest, pressed: &mut Pressed) {
        let ready = !self.chat.sending;
        let choice = |ui: &mut Ui, label: &str, style| {
            small_button(ui, DESKTOP, label, style, ready).clicked()
        };
        let card = Frame::group(ui.style());
        ui.push_id(("request", &row.id), |ui| {
            card.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.;
                Words::Small.show(ui, DESKTOP, format!("On {}", self.device));
                let title = match &row.prompt {
                    PairedChatPrompt::Question { .. } => "Question for you",
                    PairedChatPrompt::Command { .. } => "Command approval",
                };
                ui.strong(title);
                match &row.prompt {
                    PairedChatPrompt::Question { question, choices } => {
                        ui.add(Label::new(question.as_str()).wrap());
                        ui.horizontal_wrapped(|ui| {
                            for (index, label) in choices.iter().enumerate() {
                                if choice(ui, label, SmallStyle::Plain) {
                                    let request = row.id.clone();
                                    pressed.action =
                                        Some(PairedChatAction::Choice { request, index });
                                }
                            }
                        });
                    }
                    PairedChatPrompt::Command {
                        command,
                        folder,
                        approval,
                    } => {
                        Words::Small.show(ui, DESKTOP, folder.as_str());
                        let command = RichText::new(command).monospace();
                        ui.add(Label::new(command).selectable(true).wrap());
                        ui.horizontal(|ui| {
                            for (allow, label, style) in [
                                (true, "Approve once", SmallStyle::Main),
                                (false, "Deny", SmallStyle::Plain),
                            ] {
                                if choice(ui, label, style) {
                                    pressed.action = Some(PairedChatAction::Decide {
                                        request: row.id.clone(),
                                        approval: approval.clone(),
                                        allow,
                                    });
                                }
                            }
                        });
                    }
                }
            });
        });
    }

    /// A draft that differs from the copy that the host keeps.
    fn recovery(&mut self, ui: &mut Ui) {
        let chat = &mut *self.chat;
        let moved = chat.local.changed_scope;
        if !moved && !chat.draft_unsaved() {
            return;
        }
        let text = if moved {
            "This draft belongs to the previous pairing."
        } else {
            "Draft not saved."
        };
        foot_line(ui, Words::Note, text);
        ui.horizontal_wrapped(|ui| {
            let ready = !moved && !chat.check_send;
            if small_button(ui, DESKTOP, "Save this draft", SmallStyle::Main, ready).clicked() {
                chat.retry_draft = true;
            }
            if small_button(ui, DESKTOP, "Copy draft", SmallStyle::Plain, true).clicked() {
                ui.ctx().copy_text(chat.local.words());
            }
            if let Some(saved) = &chat.local.saved
                && small_button(ui, DESKTOP, "Use saved draft", SmallStyle::Plain, true).clicked()
            {
                chat.local.draft.clone_from(&saved.text);
                chat.local.quote.clone_from(&saved.quote);
                chat.local.changed_scope = false;
                chat.notice = None;
            }
        });
    }

    /// Only the agent's own screen can answer this.
    fn question(&mut self, ui: &mut Ui, pressed: &mut Pressed) {
        let view = &self.chat.view;
        let Some(need) = view.asks else {
            return;
        };
        let mut text = shared::terminal_need(self.agent, need, false);
        if !self.terminal {
            let device = self.device;
            text += &format!(" Continue on {device} or enable Terminal access there.");
        }
        let banner = TerminalQuestion {
            text: &text,
            opens: self.terminal.then_some("Open agent"),
            queue: view.can_send.then_some(self.chat.queue_box),
            stop: view.can_stop.then_some(self.stopping()),
            ..TerminalQuestion::default()
        };
        match banner.show(ui, DESKTOP) {
            Some(Asks::Open) => pressed.terminal = true,
            Some(Asks::Queue) => {
                self.chat.queue_box ^= true;
                self.chat.focus_reply = self.chat.queue_box;
            }
            Some(Asks::Stop) => pressed.action = Some(PairedChatAction::Stop),
            None => {}
        }
    }

    fn stopping(&self) -> bool {
        self.chat.view.stopping || matches!(self.chat.doing, Some(PairedChatAction::Stop))
    }

    /// The messages that wait on that device.
    fn queue(&self, ui: &mut Ui, pressed: &mut Pressed) {
        let view = &self.chat.view;
        let taken: Vec<_> = view.taken.iter().map(String::as_str).collect();
        let nothing = PairedQueue::default();
        let queue = view.queue.as_ref().unwrap_or(&nothing);
        let busy = self.chat.doing.as_ref().and_then(|doing| match doing {
            PairedChatAction::SendQueued { .. } => Some(QueueAction::Send),
            PairedChatAction::RemoveQueued { revision, index } if *revision == queue.revision => {
                Some(QueueAction::Remove(*index as u64))
            }
            _ => None,
        });
        let rows = queue.messages.iter().enumerate();
        let held = rows.map(|(index, text)| Waiting {
            id: index as u64,
            text,
            pictures: 0,
        });
        let card = MessageQueue {
            name: self.agent,
            taken,
            held: held.collect(),
            paused: queue.can_send,
            note: queue.note.as_deref(),
            release: queue.can_send.then_some(QueueAction::Send),
            busy,
            editable: false,
            removable: true,
            clearable: false,
        };
        let revision = queue.revision.clone();
        match card.show(ui, DESKTOP) {
            Some(QueueAction::Send) => {
                pressed.action = Some(PairedChatAction::SendQueued { revision });
            }
            Some(QueueAction::Remove(index)) => {
                let index = index as usize;
                pressed.action = Some(PairedChatAction::RemoveQueued { revision, index });
            }
            _ => {}
        }
    }

    fn compose(&mut self, ui: &mut Ui, field: Id, task: bool, pressed: &mut Pressed) {
        if let Some(quote) = pressed.quote.take() {
            self.chat.local.quote = Some(quote);
            self.chat.focus_reply = true;
        }
        if std::mem::take(&mut self.chat.focus_reply) {
            ui.memory_mut(|memory| memory.request_focus(field));
        }
        shared::reply_quote(ui, field, &mut self.chat.local.quote);
        let view = &self.chat.view;
        let stops = self.fresh() && view.can_stop && view.asks.is_none();
        let reply = ReplyBox {
            agent: self.agent,
            can_attach: false,
            attached: false,
            can_send: self.can_send(),
            waits: view.holds,
            turn: stops.then_some(Turn {
                stopping: self.stopping(),
                interrupts: false,
            }),
            task,
            talk: None,
        };
        let draft = &mut self.chat.local.draft;
        match reply.show(ui, DESKTOP, field, draft, |_| {}).action {
            Some(MessageAction::Send) => {
                pressed.action = Some(PairedChatAction::Send {
                    text: self.chat.local.draft.clone(),
                    quote: self.chat.local.quote.clone(),
                });
            }
            Some(MessageAction::Stop) => pressed.action = Some(PairedChatAction::Stop),
            _ => {}
        }
    }
}
