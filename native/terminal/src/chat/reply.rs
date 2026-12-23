//! What stands over the foot of a conversation: what the agent asks, what
//! waits for it and the reply box.
use super::{ChatPanel, DESKTOP, Pressed, Request, Reveal, images};
use eframe::egui::{Id, Ui};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    self as shared, Asks, MessageAction, MessageQueue, QueueAction, Reopen, ReplyBox,
    TerminalQuestion, Turn, Waiting, chat_foot, foot_line,
    page::{SmallStyle, Words, small_button},
};
use togle_session::{Action, Chat, Delivery, PairedQueue, Provider, Session, TurnControl};

/// The most pictures that go with one message.
const PICTURES: usize = 4;

pub(super) struct Dock<'a> {
    pub panel: &'a mut ChatPanel,
    pub original: &'a Session,
    pub view: &'a Chat,
    /// It stands under a task.
    pub task: bool,
    /// The reply box shows.
    pub writes: bool,
    pub pressed: &'a mut Pressed,
}

impl Dock<'_> {
    fn agent(&self) -> &'static str {
        let session = self.original;
        let cli = session.cli.as_ref().map(|cli| cli.provider);
        let copy = session.imported.as_ref().map(|source| source.provider);
        cli.or(copy).unwrap_or(Provider::Codex).label()
    }

    fn control(&mut self, control: TurnControl) {
        self.pressed.act(Action::ControlTurn {
            session: self.original.id,
            control,
        });
    }

    pub fn show(&mut self, ui: &mut Ui, client: &mut Client, id: Id, reveal: Reveal) {
        chat_foot(ui, self.task, |ui| self.parts(ui, client, id, reveal));
    }

    fn parts(&mut self, ui: &mut Ui, client: &mut Client, id: Id, reveal: Reveal) {
        #[cfg(feature = "voice")]
        if let Some(line) = self.panel.dictation_line() {
            foot_line(ui, Words::Note, line);
        }
        if let Some(notice) = &self.view.notice {
            foot_line(ui, Words::Note, notice);
        }
        self.panel.requests.show(
            ui,
            self.original.id,
            &self.view.pending,
            reveal,
            self.pressed,
        );
        // The line over the conversation offers it, and says what went wrong.
        let above = self.original.outside.is_some() && !self.task;
        if self.view.can_resume
            && !above
            && shared::continue_session(ui, DESKTOP, None, Reopen::Offered, None)
        {
            self.panel.resume(ui.ctx(), client, self.original);
        }
        if let Some(error) = self.panel.error.as_ref().filter(|_| !above) {
            foot_line(ui, Words::Problem, error);
        }
        self.question(ui);
        let last = self.queue(ui);
        if self.writes {
            if !self.view.disconnected && !self.view.queue.accepts {
                foot_line(ui, Words::Note, PairedQueue::FULL);
            }
            self.reply(ui, id.with("reply"), last);
        }
    }

    /// Only the agent's own screen can answer this.
    fn question(&mut self, ui: &mut Ui) {
        let view = self.view;
        let Some(need) = view.asks.filter(|_| !view.disconnected) else {
            return;
        };
        let yolo = view.yolo.enabled && !self.task;
        let text = shared::terminal_need(self.agent(), need, yolo);
        let banner = TerminalQuestion {
            text: &text,
            opens: Some("Open agent"),
            queue: view.queue.accepts.then_some(self.panel.queue_box),
            stop: view.can_interrupt.then_some(view.queue.stopping),
            ..TerminalQuestion::default()
        };
        match banner.show(ui, DESKTOP) {
            Some(Asks::Open) => self.panel.open_terminal = true,
            Some(Asks::Queue) => {
                self.panel.queue_box ^= true;
                self.panel.focus_reply = self.panel.queue_box;
            }
            Some(Asks::Stop) => self.control(TurnControl::Stop),
            None => {}
        }
    }

    /// Returns the message that the Up arrow brings back.
    fn queue(&mut self, ui: &mut Ui) -> Option<u64> {
        let view = self.view;
        let waits = view
            .queued
            .iter()
            .filter(|row| row.state == Delivery::Queued && row.legacy_receipt.is_none())
            .map(|row| Waiting {
                id: row.id,
                text: &row.text,
                pictures: row.images.len(),
            });
        let connected = !view.disconnected;
        let empty = self.panel.draft.is_empty() && view.draft.images.is_empty();
        let queue = MessageQueue {
            name: self.agent(),
            taken: view
                .queue
                .taken
                .iter()
                .map(|row| row.text.as_str())
                .collect(),
            held: waits.collect(),
            paused: view.queue.paused,
            note: view.queue.note.as_deref(),
            release: match (view.queue.paused, view.can_interrupt) {
                (true, _) => Some(QueueAction::Send),
                (false, true) => Some(QueueAction::Interrupt),
                (false, false) => None,
            }
            .filter(|_| connected),
            busy: view.queue.stopping.then_some(QueueAction::Interrupt),
            editable: connected && empty && !self.panel.draft.conflict,
            removable: connected,
            clearable: connected,
        };
        let last = queue.last();
        match queue.show(ui, DESKTOP) {
            Some(QueueAction::Interrupt) => self.control(TurnControl::StopAndSend),
            Some(QueueAction::Send) => self.control(TurnControl::Send),
            Some(QueueAction::Edit(message)) => self.edit(message),
            Some(QueueAction::Remove(message)) => self.control(TurnControl::Remove { message }),
            Some(QueueAction::RemoveAll) => self.control(TurnControl::RemoveAll),
            None => {}
        }
        last
    }

    fn edit(&mut self, message: u64) {
        self.pressed.request = Some(Request::Edit(message));
        // The words need their box while the agent asks something.
        self.panel.queue_box |= self.view.asks.is_some();
    }

    fn reply(&mut self, ui: &mut Ui, field: Id, last: Option<u64>) {
        let view = self.view;
        let connected = !view.disconnected;
        if let Some(quote) = self.pressed.quote.take() {
            self.panel.draft.quote = Some(quote);
            self.pressed.changed = true;
            self.panel.focus_reply = true;
        }
        if std::mem::take(&mut self.panel.focus_reply) {
            ui.memory_mut(|memory| memory.request_focus(field));
        }
        self.pressed.changed |= shared::reply_quote(ui, field, &mut self.panel.draft.quote);
        let session = self.original.id;
        let images = &view.draft.images;
        let conflict = self.panel.draft.conflict;
        let reply = ReplyBox {
            agent: self.agent(),
            can_attach: !conflict && images.len() < PICTURES,
            attached: self.panel.draft.quote.is_none() && !images.is_empty(),
            can_send: view.queue.accepts && !conflict && !images.iter().any(|image| image.copied),
            waits: view.queue.holds,
            turn: (view.can_interrupt && view.asks.is_none()).then_some(Turn {
                stopping: view.queue.stopping,
                interrupts: true,
            }),
            task: self.task,
            talk: cfg!(feature = "voice").then_some("F9"),
        };
        let (draft, pressed) = (&mut self.panel.draft.text, &mut *self.pressed);
        let output = ui.add_enabled_ui(connected, |ui| {
            reply.show(ui, DESKTOP, field, draft, |ui| {
                images::attached(ui, images, view.can_save_copied_images, session, pressed);
            })
        });
        let output = output.inner;
        self.pressed.changed |= output.changed;
        self.pressed.files = dropped(ui, connected);
        match output.action {
            Some(MessageAction::Attach) => self.pressed.files.extend(images::choose()),
            Some(MessageAction::Send) => {
                self.pressed.request = Some(Request::Send { interrupt: false });
            }
            Some(MessageAction::Interrupt) => {
                self.pressed.request = Some(Request::Send { interrupt: true });
            }
            Some(MessageAction::Stop) => self.control(TurnControl::Stop),
            Some(MessageAction::Recall) => {
                if let Some(message) = last {
                    self.edit(message);
                }
            }
            _ => {}
        }
        if conflict {
            // The person decides which words stay.
            self.pressed.changed = false;
            let keep = small_button(ui, DESKTOP, "Save this draft", SmallStyle::Main, connected);
            self.pressed.keep = keep.clicked();
        }
    }
}

/// Pictures that someone dropped on the window.
fn dropped(ui: &Ui, connected: bool) -> Vec<std::path::PathBuf> {
    if !connected {
        return Vec::new();
    }
    ui.input(|input| {
        let files = input.raw.dropped_files.iter();
        files
            .filter_map(|file| file.path.clone())
            .take(PICTURES)
            .collect()
    })
}
