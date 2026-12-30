//! The conversation on the page of its task. The page draws it, and here
//! stands what its parts mean for an agent on this computer.
mod echo;

use super::{Dock, PICTURES, dropped, keeps_draft};
use crate::{
    chat::{
        Asked, ChatPanel, Pressed, Request, Reveal, Wants, images, provider, requests, sending,
        thread::{Thread, agent_notice, before, kept_back},
    },
    tasks::{About, Answered, REPLY_HINT, heading_brief},
};
pub(crate) use echo::Echoes;
use eframe::egui::{Id, Ui};
use std::cell::RefCell;
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    pages::tasks::{self as page, Conversation, Foot, Remark, Spoken, TasksAction, Turn},
    ui::{
        self as shared, Earlier, MessageAction, Reopen, ReplyBox, TalkKey, Ticks,
        Turn as RunningTurn, foot_note, foot_problem,
        typing::{Takes, Talk, press_talk, takes, talk},
    },
};
use togle_session::{
    Chat, ChatMeta, ChatPage, ChatRequest, Delivery, PairedQueue, Prompt, Question, QueuedMessage,
    Session, TurnControl, whole,
};

/// The reply box of a session under its task.
fn reply_field(session: u64) -> Id {
    Id::new(("reply to a task", session))
}

/// What a button under an uncertain message does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Open,
    /// Puts its words into the reply box.
    Edit,
    Forget,
}

/// The words under a message, and its buttons.
type Uncertain = (&'static str, Vec<(&'static str, Next)>);

/// What to know about a message that did not go the usual way.
fn uncertain(thread: Thread<'_>, row: &QueuedMessage) -> Option<Uncertain> {
    let connected = !thread.view.disconnected;
    let dismiss = connected.then_some(("Dismiss", Next::Forget));
    if let Some(receipt) = row.legacy_receipt {
        return Some((before(receipt), dismiss.into_iter().collect()));
    }
    if let Some(why) = agent_notice(row) {
        return Some((why, dismiss.into_iter().collect()));
    }
    if let Some(why) = kept_back(row) {
        let edit = connected.then_some(("Edit", Next::Edit));
        return Some((why, edit.into_iter().chain(dismiss).collect()));
    }
    if row.state != Delivery::Unconfirmed {
        return None;
    }
    let opens = connected && thread.session.opens_terminal();
    let words = if opens {
        "Delivery unconfirmed. Open the agent. If this exact reply is still in its draft, press Enter once."
    } else {
        "Delivery unconfirmed. Open the agent on a computer with access. If this exact reply is still in its draft, press Enter once."
    };
    let open = opens.then_some(("Open agent", Next::Open));
    Some((words, open.into_iter().chain(dismiss).collect()))
}

/// A single question goes into the conversation, with its answers below it.
/// Everything else that waits has a card over the reply box. That card has a
/// field of its own while the agent works on, because the reply box steers the
/// turn then. A question that hides a sign has the card too, which names it.
fn asked(pending: &[ChatRequest]) -> (Option<(u64, &Question)>, &[ChatRequest]) {
    if let [first, rest @ ..] = pending
        && let Prompt::Questions { questions } = &first.prompt
        && let [only] = &questions[..]
        && !only.secret
        && !requests::asynchronous(questions)
        && !whole::hides(&first.prompt)
    {
        return (Some((first.id, only)), rest);
    }
    (None, pending)
}

/// How a message of this window or of the queue stands in the conversation.
fn spoken<'a>(key: String, text: &'a str, ticks: Ticks) -> Spoken<'a> {
    Spoken {
        key,
        me: true,
        sender: None,
        text,
        meta: ChatMeta::default(),
        ticks,
        pictures: None,
        remark: None,
    }
}

/// What the parts of the conversation draw into.
#[derive(Clone, Copy)]
struct Draws<'a> {
    pressed: &'a RefCell<Pressed>,
    pictures: &'a RefCell<images::Pictures>,
}

/// The words over the conversation, and everything that was said.
fn turns<'a>(
    ui: &Ui,
    thread: Thread<'a>,
    echoes: &'a Echoes,
    about: About<'_>,
    question: Option<(u64, &'a Question)>,
    draws: Draws<'a>,
) -> (String, Vec<Turn<'a>>) {
    let Draws { pressed, pictures } = draws;
    let mut rows = thread.messages().peekable();
    let nothing = rows.peek().is_none();
    let opening = rows.peek().copied();
    let opening = opening
        .filter(|row| {
            thread.earlier == Earlier::Complete
                && row.by_person()
                && row.text != togle_session::collab::LEGACY_REMINDER
        })
        .and_then(|row| row.meta.brief(&row.text, !row.images.is_empty()));
    let (brief, mut shown) = heading_brief(about.notes, opening);
    let brief = brief.unwrap_or_default().trim().to_owned();
    let mut talk = page::Thread::new(thread.earlier, about.first, thread.can_quote, about.small);
    for echo in echoes.after(None) {
        talk.add(ui, echo);
    }
    for row in rows {
        if !std::mem::take(&mut shown) {
            let draw = |ui: &mut Ui| {
                let (mut pictures, mut pressed) = (pictures.borrow_mut(), pressed.borrow_mut());
                pictures.show(ui, &row.id, &row.images, &mut pressed);
            };
            talk.add(
                ui,
                Spoken {
                    me: row.user,
                    sender: row.sender.as_deref(),
                    meta: row.meta,
                    pictures: (!row.images.is_empty()).then(|| {
                        let wide = images::Pictures::width(&row.images);
                        (wide, Box::new(draw) as page::Slot<'_>)
                    }),
                    ..spoken(row.id.clone(), &row.text, row.meta.into())
                },
            );
        }
        for echo in echoes.after(Some(&row.id)) {
            talk.add(ui, echo);
        }
    }
    for row in thread.outgoing() {
        let ticks = match row.state {
            Delivery::Sending => Ticks::Waiting,
            _ => Ticks::Unconfirmed,
        };
        let session = thread.session.id;
        let draw = move |ui: &mut Ui| {
            images::said(ui, &row.images, session, &mut pressed.borrow_mut());
        };
        let remark = uncertain(thread, row).map(|(words, buttons)| Remark {
            words: words.to_owned(),
            buttons: buttons.iter().map(|(name, _)| (*name).to_owned()).collect(),
        });
        talk.add(
            ui,
            Spoken {
                sender: row.sender.as_deref(),
                pictures: (!row.images.is_empty()).then(|| {
                    let wide = images::said_width(ui, &row.images);
                    (wide, Box::new(draw) as page::Slot<'_>)
                }),
                remark,
                ..spoken(outgoing(row), &row.text, ticks)
            },
        );
    }
    // The agent may have said the question in its record already.
    let last = thread.view.messages.last();
    let asks = question.filter(|(_, only)| {
        !last.is_some_and(|row| !row.user && row.text.trim().ends_with(only.text.trim()))
    });
    if let Some((request, only)) = asks {
        let key = format!("question {request}");
        talk.add(
            ui,
            Spoken {
                me: false,
                sender: None,
                ..spoken(key, &only.text, Ticks::Taken)
            },
        );
    }
    let quiet = !thread.view.working && thread.view.pending.is_empty();
    if nothing && quiet && talk.is_empty() && brief.is_empty() {
        talk.note(thread.silence(true));
    }
    (brief, talk.turns())
}

fn outgoing(row: &QueuedMessage) -> String {
    format!("outgoing {}", row.id)
}

/// What the conversation shows. The page borrows it while the parts over the
/// reply box change the rest.
#[derive(Clone, Copy)]
struct Shown<'a> {
    original: &'a Session,
    view: &'a Chat,
    history: Option<&'a ChatPage>,
    sending: &'a [sending::Sending],
}

/// What someone did there.
#[derive(Default)]
struct Drawn {
    pressed: Pressed,
    /// Everything that is not about the conversation.
    actions: Vec<TasksAction>,
    focused: bool,
}

/// How the reply box stands in this frame.
#[derive(Clone, Copy)]
struct Writing<'a> {
    field: Id,
    /// The box shows.
    writes: bool,
    /// The app from before owns the conversation. Its terminal takes the
    /// replies.
    #[cfg_attr(not(windows), allow(dead_code))]
    console: bool,
    /// The agent waits for words. What someone sends now is the answer.
    answers: Option<u64>,
    /// What waits and needs a card.
    cards: &'a [ChatRequest],
    reveal: Reveal,
}

impl ChatPanel {
    /// Hands the conversation to `draw`, which puts it on the page of its task
    /// and returns what someone pressed there.
    pub(crate) fn on_page(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        original: &Session,
        about: About<'_>,
        echoes: &mut Echoes,
        draw: impl FnOnce(&mut Ui, Conversation<'_>) -> Vec<TasksAction>,
    ) -> Answered {
        self.poll_screenshot(ui, client, original.id);
        self.poll_opening();
        if self.view.is_none() {
            let words = self.error.as_deref();
            let words = words.unwrap_or("Reading the conversation…").to_owned();
            let shown = Conversation {
                text: about.notes.trim().to_owned(),
                turns: vec![Turn::Note(words)],
                ..Conversation::default()
            };
            return Answered {
                actions: draw(ui, shown),
                ..Answered::default()
            };
        }
        #[cfg(windows)]
        self.console.update(ui.ctx(), client, original, false);
        let arrived = self.arrived;
        // One that waits stands over the reply box after the next look.
        let taken = self
            .sending
            .extract_if(.., |sending| sending.taken && !sending.waits);
        echoes.arrive(taken);
        let mut drawn = Drawn::default();
        let show = |panel: &mut Self, shown: Shown<'_>| {
            drawn = panel.draw_page(ui, client, shown, about, echoes, draw);
        };
        lend::open(
            self,
            |panel| &mut panel.view,
            |panel, view| {
                lend::part(
                    panel,
                    |panel| &mut panel.history,
                    |panel, history| {
                        lend::part(
                            panel,
                            |panel| &mut panel.sending,
                            |panel, sending| {
                                let shown = Shown {
                                    original,
                                    view,
                                    history: history.as_ref(),
                                    sending,
                                };
                                show(panel, shown);
                            },
                        );
                    },
                );
                true
            },
        );
        self.arrived = false;
        self.apply(ui.ctx(), client, original.id, drawn.pressed);
        let view = self.view.as_ref().filter(|_| self.error.is_none());
        Answered {
            actions: drawn.actions,
            sent: echoes.settle(view) || arrived,
            terminal: self.take_open_terminal(),
            focused: drawn.focused,
        }
    }

    fn draw_page(
        &mut self,
        ui: &mut Ui,
        client: &Client,
        shown: Shown<'_>,
        about: About<'_>,
        echoes: &mut Echoes,
        draw: impl FnOnce(&mut Ui, Conversation<'_>) -> Vec<TasksAction>,
    ) -> Drawn {
        let Shown {
            original,
            view,
            history,
            sending,
        } = shown;
        let reveal = self.requests.reveal(&view.pending);
        if reveal == Reveal::Expired && !view.disconnected {
            self.error = Some("That request is no longer pending.".into());
        }
        let console = self.has_console();
        let (question, cards) = asked(&view.pending);
        let answers = requests::question(&view.pending).map(|(request, _)| request);
        let writing = Writing {
            field: reply_field(original.id),
            writes: console || !original.elsewhere() && self.writes(view, false),
            console,
            answers: answers.filter(|_| !console),
            cards,
            reveal,
        };
        let focused = writing.writes && about.focus;
        if std::mem::take(&mut self.focus_reply) || focused {
            ui.memory_mut(|memory| memory.request_focus(writing.field));
        }

        let more = history.map_or(view.earlier, |page| page.earlier);
        let unseen = sending::unseen(sending, view);
        let thread = Thread {
            sending: &unseen,
            session: original,
            view,
            loaded: history.map_or(&[], |page| &page.messages[..]),
            earlier: match more {
                false => Earlier::Complete,
                true if self.history_failed => Earlier::Failed,
                true => Earlier::Offered,
            },
            can_quote: client.supports_chat_quotes()
                && writing.writes
                && !console
                && writing.answers.is_none()
                && view.queue.accepts
                && !self.draft.conflict,
        };
        echoes.keep(thread);
        let mut pictures = std::mem::take(&mut self.pictures);
        let (endpoint, generation) = (client.endpoint(), client.generation());
        pictures.begin(ui.ctx(), endpoint, generation, original.id);
        let pictures = RefCell::new(pictures);
        let pressed = RefCell::new(Pressed::default());
        let draws = Draws {
            pressed: &pressed,
            pictures: &pictures,
        };
        let done = about.done;
        let (words, turns) = turns(ui, thread, echoes, about, question, draws);

        // A program outside Togle can go on while nobody can reach it here.
        let reached = !view.disconnected || original.outside.is_some();
        let working = view.working && reached && !done;
        let answered = view.messages.last().is_some_and(|row| !row.user);
        let sends = echoes.waits() || thread.outgoing().any(|row| row.state == Delivery::Sending);
        let progress = page::work(working, view.progress.as_deref(), answered)
            .or_else(|| sends.then(|| "Sending…".to_owned()));
        let choices = question.map(|(request, only)| {
            let open = !view.disconnected && !self.requests.waits(request);
            (only.options.clone(), open)
        });

        let voice = talk(ui.ctx());
        let mut text = self.words(console).to_owned();
        let rules = self.rules(original, view, writing, voice.as_ref());
        let kind = if rules.can_attach && !console {
            Takes::Files
        } else {
            Takes::Words
        };
        takes(ui.ctx(), writing.field, kind);
        let quoting = self.draft.quote.clone();
        let quoting = quoting.filter(|_| writing.writes && writing.answers.is_none());
        let dropped = quoting.is_some() && page::unquotes(ui, writing.field);
        let quoting = quoting.filter(|_| !dropped);
        let stale = quoting.as_ref().is_some_and(|quote| {
            let said = thread.messages().filter(|row| !row.user);
            !page::still_said(ui, said.map(|row| row.text.as_str()), more, quote)
        });
        let (mut reply, means, problem) = if writing.writes {
            let field = writing.field;
            let (reply, means, problem) = page::reply(ui, field, REPLY_HINT, rules, &mut text);
            (Some(reply), means, problem)
        } else {
            Default::default()
        };
        if let Some(reply) = &mut reply {
            page::answers_to(reply, quoting.as_ref(), stale);
        }
        let mut last = None;
        let above = self.has_above(original, view, writing).then(|| {
            let (panel, last) = (&mut *self, &mut last);
            Box::new(|ui: &mut Ui| {
                let mut dock = Dock {
                    panel,
                    original,
                    view,
                    task: true,
                    writes: writing.writes,
                    pressed: &mut pressed.borrow_mut(),
                };
                *last = dock.above(ui, client, writing);
            }) as page::Slot<'_>
        });
        let shown = Conversation {
            text: words,
            turns,
            choices: choices.unwrap_or_default(),
            progress,
            warning: None,
            foot: (above.is_some() || reply.is_some()).then_some(Foot {
                above,
                reply,
                problem,
            }),
        };
        let actions = draw(ui, shown);

        let (mut pressed, mut pictures) = (pressed.into_inner(), pictures.into_inner());
        pictures.finish(ui.ctx(), writing.field);
        self.pictures = pictures;
        let written = means.of(&actions);
        let written = written.filter(|&action| !(stale && action == MessageAction::Send));
        if dropped {
            pressed.unquote = true;
        }
        let mut rest = Vec::new();
        for action in actions {
            if page::unfold(ui.ctx(), &action) {
                continue;
            }
            let said = |key: &str| thread.messages().find(|row| row.id == key);
            match action {
                TasksAction::Copy(key) => {
                    if let Some(row) = said(&key) {
                        ui.ctx().copy_text(row.text.clone());
                    }
                }
                TasksAction::Unquote => pressed.unquote = true,
                TasksAction::Quote(key) => {
                    pressed.quote = said(&key).and_then(|row| page::quote(ui, &row.text));
                }
                TasksAction::Choose(index) => {
                    let answer = question.and_then(|(request, only)| {
                        let answer = self.requests.choose(original.id, request, only, index)?;
                        Some((Box::new(answer), only.options.get(index)?.clone()))
                    });
                    if let Some((answer, chosen)) = answer {
                        pressed.request = Some(Request::Choose(answer, chosen));
                    }
                }
                TasksAction::Earlier => {
                    pressed.earlier = thread.messages().next().map(|row| row.id.clone());
                }
                TasksAction::Remark(key, index) => {
                    let row = thread.outgoing().find(|row| outgoing(row) == key);
                    let next = row.and_then(|row| {
                        let (_, buttons) = uncertain(thread, row)?;
                        Some((row, buttons.get(index)?.1))
                    });
                    match next {
                        Some((_, Next::Open)) => self.open_terminal = true,
                        Some((row, Next::Edit)) => {
                            pressed.request = Some(Request::Edit(row.id));
                        }
                        Some((row, Next::Forget)) => pressed.act(thread.forget(row)),
                        None => {}
                    }
                }
                TasksAction::Send | TasksAction::Stop | TasksAction::Tool(_) => {}
                other => rest.push(other),
            }
        }
        let mut dock = Dock {
            panel: self,
            original,
            view,
            task: true,
            writes: writing.writes,
            pressed: &mut pressed,
        };
        dock.written(ui, writing, text, written, last, echoes);
        Drawn {
            pressed,
            actions: rest,
            focused,
        }
    }

    fn has_console(&self) -> bool {
        #[cfg(windows)]
        return self.console.ready() || self.console.unfinished();
        #[cfg(not(windows))]
        false
    }

    /// The reply that someone writes.
    fn words(&self, console: bool) -> &str {
        #[cfg(windows)]
        if console {
            return &self.console.draft;
        }
        let _ = console;
        &self.draft.text
    }

    /// What the reply box takes now.
    fn rules<'a>(
        &self,
        original: &Session,
        view: &Chat,
        writing: Writing<'_>,
        voice: Option<&'a Talk>,
    ) -> ReplyBox<'a> {
        let agent = provider(original).label();
        let talk = voice.map(TalkKey::from);
        #[cfg(windows)]
        if writing.console {
            let console = &self.console;
            let ready = console.ready() && !console.sending;
            return ReplyBox {
                agent,
                can_attach: ready && console.files.len() < PICTURES,
                attached: !console.files.is_empty(),
                can_send: ready,
                waits: false,
                turn: (ready && view.working).then_some(RunningTurn {
                    stopping: false,
                    interrupts: false,
                }),
                task: true,
                talk,
            };
        }
        let images = &view.draft.images;
        let answers = writing.answers.is_some();
        let conflict = self.draft.conflict;
        ReplyBox {
            agent,
            can_attach: !answers && !conflict && images.len() < PICTURES,
            attached: !answers && self.draft.quote.is_none() && !images.is_empty(),
            can_send: !conflict
                && (answers || view.queue.accepts && !images.iter().any(|image| image.copied)),
            waits: !answers && view.queue.holds,
            turn: (view.can_interrupt && view.asks.is_none()).then_some(RunningTurn {
                stopping: view.queue.stopping,
                interrupts: !answers,
            }),
            task: true,
            talk,
        }
    }

    /// Whether anything stands over the reply box.
    fn has_above(&self, original: &Session, view: &Chat, writing: Writing<'_>) -> bool {
        #[cfg(windows)]
        {
            let console = &self.console;
            if writing.console {
                return console.message.is_some() || !console.files.is_empty();
            }
            // Its terminal was lost, and someone can connect it again.
            if original.elsewhere() && console.can_retry() {
                return true;
            }
        }
        let _ = original;
        let connected = !view.disconnected;
        let held = view.queued.iter().any(QueuedMessage::waits);
        let draft = &self.draft;
        let answers = writing.answers.is_some();
        view.notice.is_some()
            || !writing.cards.is_empty()
            || view.can_resume
            || self.error.is_some()
            || self.post.late().is_some()
            || connected && view.asks.is_some()
            || held
            || !view.queue.taken.is_empty()
            || writing.writes
                && (connected && !view.queue.accepts && !answers
                    || draft.conflict
                    || !view.draft.images.is_empty())
    }
}

impl Dock<'_> {
    /// What stands over the reply box. Returns the message that the Up arrow
    /// brings back.
    fn above(&mut self, ui: &mut Ui, client: &Client, writing: Writing<'_>) -> Option<u64> {
        ui.spacing_mut().item_spacing.y = 8.;
        #[cfg(windows)]
        {
            if self.original.elsewhere() {
                self.panel.console.retry(ui);
            }
            if writing.console {
                self.console_files(ui);
                return None;
            }
        }
        if let Some(notice) = &self.view.notice {
            foot_note(ui, notice);
        }
        let asked = Asked {
            session: self.original.id,
            folder: &self.original.folder,
            agent: provider(self.original),
            pending: writing.cards,
            reveal: writing.reveal,
        };
        self.panel.requests.show(ui, asked, self.pressed);
        let reopen = match self.panel.opening {
            Some(_) => Reopen::Running,
            None => Reopen::Offered,
        };
        if self.view.can_resume && shared::continue_session(ui, None, reopen, None) {
            self.panel.resume(ui.ctx(), client, self.original);
        }
        if let Some(error) = &self.panel.error {
            foot_problem(ui, error);
        }
        if let Some(late) = self.panel.post.late() {
            foot_note(ui, late);
        }
        self.question(ui);
        let last = self.queue(ui);
        if !writing.writes {
            return last;
        }
        let answers = writing.answers.is_some();
        let connected = !self.view.disconnected;
        if connected && !self.view.queue.accepts && !answers {
            foot_note(ui, PairedQueue::FULL);
        }
        let images = &self.view.draft.images;
        let copies = self.view.can_save_copied_images;
        images::attached(ui, images, copies, self.original.id, self.pressed);
        if self.panel.draft.conflict {
            // The person decides which words stay.
            self.pressed.keep = keeps_draft(ui, connected);
        }
        last
    }

    /// Follows what someone wrote and pressed in the reply box.
    fn written(
        &mut self,
        ui: &Ui,
        writing: Writing<'_>,
        text: String,
        action: Option<MessageAction>,
        last: Option<u64>,
        echoes: &mut Echoes,
    ) {
        if !writing.writes {
            return;
        }
        #[cfg(windows)]
        if writing.console {
            return self.write_console(ui, writing.field, text, action, echoes);
        }
        #[cfg(not(windows))]
        let _ = echoes;
        let draft = &mut self.panel.draft;
        self.pressed.changed |= text != draft.text;
        draft.text = text;
        if std::mem::take(&mut self.pressed.unquote) {
            self.pressed.changed |= draft.quote.take().is_some();
            self.panel.focus_reply = true;
        }
        let draft = &mut self.panel.draft;
        if let Some(quote) = self.pressed.quote.take() {
            draft.quote = Some(quote);
            self.pressed.changed = true;
            self.panel.focus_reply = true;
        }
        let conflict = self.panel.draft.conflict;
        if conflict {
            self.pressed.changed = false;
        }
        let answers = writing.answers.is_some();
        let connected = !self.view.disconnected;
        self.pressed.files = dropped(ui, connected && !answers);
        let refused = if answers {
            Some("The agent waits for an answer in words. Paste the picture after that.")
        } else if conflict {
            Some("Save this draft first. Then paste the picture.")
        } else {
            None
        };
        match self.pasted(ui, writing.field, refused.filter(|_| connected)) {
            Ok(files) => self.pressed.files.extend(files),
            Err(error) => self.panel.error = Some(error.to_string()),
        }
        match action {
            Some(MessageAction::Attach) => {
                let choosing = &mut self.panel.choosing;
                choosing.open(ui.ctx(), images::choose(), Wants::Reply);
            }
            Some(MessageAction::Send) => {
                self.pressed.request = Some(match writing.answers {
                    Some(request) => Request::Answer(request),
                    None => Request::Send { interrupt: false },
                });
            }
            Some(MessageAction::Interrupt) => {
                self.pressed.request = Some(Request::Send { interrupt: true });
            }
            Some(MessageAction::Stop) => self.control(TurnControl::Stop),
            Some(MessageAction::Talk) => press_talk(ui.ctx(), writing.field),
            Some(MessageAction::Recall) => {
                if let Some(message) = last.filter(|_| !answers) {
                    self.edit(message);
                }
            }
            _ => {}
        }
    }
}

#[cfg(windows)]
impl Dock<'_> {
    /// What goes along with a reply to the terminal of the earlier app.
    fn console_files(&mut self, ui: &mut Ui) {
        let console = &mut self.panel.console;
        if let Some(error) = &console.message {
            foot_problem(ui, error);
        }
        let remove = images::taken_out(ui, &console.files);
        if let Some(index) = remove.filter(|_| !console.sending) {
            console.files.remove(index);
        }
    }

    /// The earlier app still owns this conversation. The draft stays in this
    /// window and goes only to the verified original terminal.
    fn write_console(
        &mut self,
        ui: &Ui,
        field: Id,
        text: String,
        action: Option<MessageAction>,
        echoes: &mut Echoes,
    ) {
        let pasted = self.pasted(ui, field, None);
        let console = &mut self.panel.console;
        let ready = console.ready() && !console.sending;
        if !console.sending {
            console.draft = text;
        }
        let mut files = dropped(ui, ready);
        match pasted {
            Ok(pasted) => files.extend(pasted),
            Err(error) => console.message = Some(error.to_string()),
        }
        match action {
            Some(MessageAction::Attach) => {
                let choosing = &mut self.panel.choosing;
                choosing.open(ui.ctx(), images::choose(), Wants::Original);
            }
            Some(MessageAction::Send) if ready => {
                match crate::local_console::reply(&console.draft, &console.files) {
                    Ok(keys) => {
                        console.send(keys, true);
                        let words = console.sending.then(|| console.draft.clone());
                        echoes.hold(words);
                    }
                    Err(error) => console.message = Some(error.to_string()),
                }
            }
            Some(MessageAction::Stop) if ready && self.view.working => {
                console.send("\x1b".into(), false);
            }
            Some(MessageAction::Talk) => press_talk(ui.ctx(), field),
            _ => {}
        }
        console.attach(files, PICTURES);
    }
}

#[cfg(test)]
mod tests;
