//! The Chat of an agent on a paired device. It has the parts of the Chat of an
//! agent here, and shows only what that device reported.
mod page;

use super::{Answers, ChatControls, LocalDelivery, RunBy};
use eframe::egui::{Id, Ui};
use togle_native_terminal::{
    lend,
    ui::{
        self as shared, Asks, BannerButton, Density, MessageAction, MessageQueue, QueueAction,
        ReplyAction, ReplyBox, ReplyDock, Said, Talk, TalkKey, TerminalQuestion, Ticks, Turn,
        Uncertain, Waiting, banner, chat_band, chat_foot, foot_note, foot_problem,
        page::SmallStyle,
        request::{Asker, Decision, Offered, RequestCard},
        typing::{press_talk, talk},
        unconfirmed_note,
    },
};
use togle_session::{
    ChatMeta, PairedChatAction, PairedChatMessage, PairedChatPrompt, PairedChatRequest,
    PairedQueue, PairedReplyState, Quote, SecretText, TerminalNeed, connector_title,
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
    /// It is a server without a person in front of it.
    pub server: bool,
    pub report: Report<'a>,
    /// This computer may open the agent's terminal.
    pub terminal: bool,
    /// The host on this computer can send a quote along.
    pub quotes: bool,
    pub run_by: RunBy,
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

/// Reads the conversation again. Returns whether someone wants that.
fn again(ui: &mut Ui) -> bool {
    let button = BannerButton {
        label: "Try again",
        style: SmallStyle::Quiet,
        enabled: true,
        action: (),
    };
    shared::offers(ui, "read-again", vec![button]).is_some()
}

/// What someone does with a draft that the host does not have.
#[derive(Clone, Copy)]
enum Recovery {
    Save,
    Copy,
    /// Takes the words that the host keeps.
    Restore,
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
    pub(super) fn fresh(&self) -> bool {
        self.report == Report::Current
    }

    /// The draft here is the one that the host keeps for this conversation.
    pub(super) fn settled(&self) -> bool {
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

    /// Whether the reply box shows. A question of the agent takes its place
    /// until someone wants to write a reply for later.
    fn writes(&self) -> bool {
        let asks = self.chat.view.asks.is_some() && !self.chat.queue_box;
        self.may_write() && !asks || self.chat.local.has_draft()
    }

    pub fn show(mut self, ui: &mut Ui) -> Pressed {
        let mut pressed = Pressed::default();
        chat_band(ui);
        let scope = ui.id().with(("paired-chat", &self.chat.view.conversation));
        let quote = self.chat.local.quote.is_some();
        let estimate = match (self.reopens(), self.writes()) {
            (true, _) => 100.,
            (_, true) if quote => 110.,
            (_, true) => 60.,
            _ => 0.,
        };
        // The next frame knows the height.
        let dock = ReplyDock::new(ui, scope, estimate);
        self.thread(ui, scope, &dock, &mut pressed);
        dock.show(ui, |ui| {
            let field = scope.with("reply");
            chat_foot(ui, false, |ui| self.foot(ui, field, &mut pressed));
        });
        if pressed.forget {
            self.forget();
        }
        pressed
    }

    fn thread(&self, ui: &mut Ui, scope: Id, dock: &ReplyDock, pressed: &mut Pressed) {
        let view = &self.chat.view;
        let earlier = self.chat.history.state(view);
        let questions = self.messages().filter(|row| row.user).take(3).count();
        let talk = Talk::new(ui, scope, false, self.can_quote(), questions);
        pressed.earlier = talk.show(ui, dock, earlier, |ui, talk| {
            talk.earlier(ui);
            self.note(ui, talk, pressed);
            for (index, row) in self.messages().enumerate() {
                self.message(ui, talk, index, row, pressed);
            }
            for row in self.outgoing() {
                self.on_its_way(ui, talk, row, pressed);
            }
            let answered = self.chat.local.local_reply.is_none()
                && view.messages.last().is_some_and(|row| !row.user);
            let working = self.fresh() && view.working;
            talk.progress(ui, working, view.progress.as_deref(), answered);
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
                pressed.refresh = talk.part(ui, again);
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
            sender: row.sender.as_deref(),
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
            sender: None,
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

    fn foot(&mut self, ui: &mut Ui, field: Id, pressed: &mut Pressed) {
        if self.fresh() {
            lend::part(
                self,
                |pane| &mut pane.chat.local.answers,
                |pane, answers| {
                    for request in &pane.chat.view.pending {
                        pane.request(ui, request, answers, pressed);
                    }
                },
            );
        }
        let reopens = self.reopens();
        if reopens {
            self.reopen(ui, pressed);
        }
        let problems = [&self.chat.notice, &self.chat.view.draft_error];
        for problem in problems.into_iter().flatten() {
            foot_problem(ui, problem);
        }
        self.recovery(ui);
        if self.fresh() {
            if !reopens {
                self.question(ui, pressed);
            }
            self.queue(ui, pressed);
        }
        if reopens {
            return;
        }
        if self.writes() {
            if self.may_write() && self.is_full() {
                foot_note(ui, PairedQueue::FULL);
            }
            self.compose(ui, field, pressed);
        } else if self.fresh() && !self.chat.view.can_send && self.chat.view.asks.is_none() {
            self.read_only(ui);
        }
    }

    /// What the agent asks through Togle on that device.
    fn request(
        &self,
        ui: &mut Ui,
        row: &PairedChatRequest,
        answers: &mut Answers,
        pressed: &mut Pressed,
    ) {
        let asker = Asker::Device {
            name: self.device,
            server: self.server,
        };
        let base = RequestCard {
            asker,
            ..RequestCard::default()
        };
        let token = match &row.prompt {
            PairedChatPrompt::Question { answer, .. } => answer.as_ref().map(|token| &token.0),
            _ => None,
        };
        let action = ui.push_id(("request", &row.id, token), |ui| match &row.prompt {
            PairedChatPrompt::Question {
                question,
                choices,
                answer,
            } => {
                let card = RequestCard {
                    name: "The agent asks",
                    title: "Asks",
                    ..base
                };
                let sending = match &self.chat.doing {
                    Some(PairedChatAction::Choice { request, index }) if *request == row.id => {
                        Some(*index)
                    }
                    _ => None,
                };
                card.show(ui, |ui| {
                    card.question(ui, question, false);
                    let ready = !self.chat.sending && (answer.is_none() || self.may_write());
                    let index = card.answers(ui, choices, sending, ready);
                    if let Some(token) = answer.as_ref().filter(|_| self.may_write()) {
                        let typed = answers.show(
                            ui,
                            self.chat.view.conversation.as_deref(),
                            &row.id,
                            token,
                            ready,
                        );
                        let picked = index.map(|index| togle_session::QuestionAnswer {
                            request: row.id.clone(),
                            token: token.clone(),
                            text: choices[index].clone(),
                        });
                        return typed.or(picked).map(PairedChatAction::Answer);
                    }
                    index.map(|index| PairedChatAction::Choice {
                        request: row.id.clone(),
                        index,
                    })
                })
            }
            PairedChatPrompt::Command {
                command,
                folder,
                approval,
                danger,
                connector,
                note,
            } => {
                let tool = connector.as_deref();
                let title = tool.and_then(connector_title);
                let card = RequestCard {
                    name: match tool {
                        Some(_) => "Connector approval",
                        None => "The agent wants to run a command",
                    },
                    title: title.as_deref().unwrap_or("Allow this action?"),
                    hint: tool.unwrap_or_default(),
                    folder,
                    note: note.as_deref(),
                    danger: danger.as_deref(),
                    ..base
                };
                // The tool stands before what it gets.
                let sends = tool.and_then(|tool| command.strip_prefix(tool)?.strip_prefix('\n'));
                card.show(ui, |ui| {
                    match sends {
                        Some(sends) => card.arguments(ui, sends),
                        None => card.command(ui, command),
                    }
                    self.decide(ui, card, row, approval)
                })
            }
            PairedChatPrompt::Edit {
                files,
                folder,
                approval,
                danger,
            } => {
                let card = RequestCard {
                    name: "The agent wants to change files",
                    title: "Allow file changes?",
                    folder,
                    danger: danger.as_deref(),
                    ..base
                };
                card.show(ui, |ui| {
                    card.files(ui, files);
                    self.decide(ui, card, row, approval)
                })
            }
        });
        if action.inner.is_some() {
            pressed.action = action.inner;
        }
    }

    fn decide(
        &self,
        ui: &mut Ui,
        card: RequestCard<'_>,
        row: &PairedChatRequest,
        approval: &SecretText,
    ) -> Option<PairedChatAction> {
        let sending = match &self.chat.doing {
            Some(PairedChatAction::Decide { request, allow, .. }) if *request == row.id => {
                Some(if *allow {
                    Decision::Approve
                } else {
                    Decision::Deny
                })
            }
            _ => None,
        };
        let offered = Offered {
            approve: true,
            deny: true,
            always: None,
        };
        let decision = card.decide(ui, offered, sending, !self.chat.sending)?;
        Some(PairedChatAction::Decide {
            request: row.id.clone(),
            approval: approval.clone(),
            allow: decision == Decision::Approve,
        })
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
        let button = |label, style, enabled, action| BannerButton {
            label,
            style,
            enabled,
            action,
        };
        let ready = !moved && !chat.check_send;
        let mut ways = vec![
            button("Save this draft", SmallStyle::Main, ready, Recovery::Save),
            button("Copy draft", SmallStyle::Plain, true, Recovery::Copy),
        ];
        if chat.local.saved.is_some() {
            let label = "Use saved draft";
            ways.push(button(label, SmallStyle::Plain, true, Recovery::Restore));
        }
        match banner(ui, "draft-recovery", text, ways) {
            Some(Recovery::Save) => chat.retry_draft = true,
            Some(Recovery::Copy) => ui.ctx().copy_text(chat.local.words()),
            Some(Recovery::Restore) => {
                if let Some(saved) = &chat.local.saved {
                    chat.local.draft.clone_from(&saved.text);
                    chat.local.quote.clone_from(&saved.quote);
                    chat.local.changed_scope = false;
                    chat.notice = None;
                }
            }
            None => {}
        }
    }

    /// Only the agent's own screen can answer this.
    fn question(&mut self, ui: &mut Ui, pressed: &mut Pressed) {
        let view = &self.chat.view;
        let Some(need) = view.asks else {
            return;
        };
        let mut text = shared::terminal_need(self.agent, need, false);
        let device = self.device;
        if self.run_by == RunBy::Person {
            text += &format!(" It runs in its own window on {device}, where it is answered.");
        } else if !self.terminal && need == TerminalNeed::Approval {
            text = format!("A command decision is pending on {device}.");
        } else if !self.terminal {
            text += &format!(" Continue on {device} or enable Terminal access there.");
        }
        let refusal = view.refusal.as_ref();
        if let Some(refusal) = refusal {
            text += &format!(" {}", refusal.why.words());
        }
        let open = if refusal.is_some() {
            "Open session"
        } else {
            "Open agent"
        };
        let banner = TerminalQuestion {
            text: &text,
            opens: self.terminal.then_some(open),
            refuse: refusal.map(|refusal| self.refuses(&refusal.request)),
            queue: view.can_send.then_some(self.chat.queue_box),
            stop: view.can_stop.then_some(self.stopping()),
            ..TerminalQuestion::default()
        };
        match banner.show(ui, DESKTOP) {
            Some(Asks::Open) => pressed.terminal = true,
            Some(Asks::Refuse) => {
                pressed.action = refusal.map(|refusal| PairedChatAction::Decide {
                    request: refusal.request.clone(),
                    approval: refusal.token.clone(),
                    allow: false,
                });
            }
            Some(Asks::Queue) => {
                self.chat.queue_box ^= true;
                self.chat.focus_reply = self.chat.queue_box;
            }
            Some(Asks::Stop) => pressed.action = Some(self.stop()),
            None => {}
        }
    }

    /// The no to this request is on its way.
    fn refuses(&self, asked: &str) -> bool {
        match &self.chat.doing {
            Some(PairedChatAction::Decide { request, .. }) => request == asked,
            _ => false,
        }
    }

    /// Ends the turn that is on this page, and no later one.
    fn stop(&self) -> PairedChatAction {
        PairedChatAction::Stop {
            turn: self.chat.view.turn.clone(),
        }
    }

    fn stopping(&self) -> bool {
        self.chat.view.stopping || matches!(self.chat.doing, Some(PairedChatAction::Stop { .. }))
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

    /// What the reply box takes now.
    fn rules<'a>(&'a self, task: bool, voice: Option<&'a shared::typing::Talk>) -> ReplyBox<'a> {
        let view = &self.chat.view;
        let stops = self.fresh() && view.can_stop && view.asks.is_none();
        ReplyBox {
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
            talk: voice.map(TalkKey::from),
        }
    }

    fn compose(&mut self, ui: &mut Ui, field: Id, pressed: &mut Pressed) {
        if let Some(quote) = pressed.quote.take() {
            self.chat.local.quote = Some(quote);
            self.chat.focus_reply = true;
        }
        if std::mem::take(&mut self.chat.focus_reply) {
            ui.memory_mut(|memory| memory.request_focus(field));
        }
        shared::reply_quote(ui, field, &mut self.chat.local.quote);
        let voice = talk(ui.ctx());
        let shown = lend::part(
            self,
            |pane| &mut pane.chat.local.draft,
            |pane, draft| {
                let reply = pane.rules(false, voice.as_ref());
                reply.show(ui, DESKTOP, field, draft, |_| {})
            },
        );
        match shown.action {
            Some(MessageAction::Send) => {
                pressed.action = Some(PairedChatAction::Send {
                    text: self.chat.local.draft.clone(),
                    quote: self.chat.local.quote.clone(),
                });
            }
            Some(MessageAction::Stop) => pressed.action = Some(self.stop()),
            Some(MessageAction::Talk) => press_talk(ui.ctx(), field),
            _ => {}
        }
    }
}
