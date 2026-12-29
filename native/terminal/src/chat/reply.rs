//! What stands over the foot of a conversation: what the agent asks, what
//! waits for it and the reply box.
mod page;

use super::{
    Asked, ChatPanel, DESKTOP, Pressed, Request, Reveal, Wants, images, provider, requests,
};
use crate::clipboard::Pasting;
use eframe::egui::{Id, Ui};
pub(crate) use page::Echoes;
use std::path::PathBuf;
use togle_native_host::Client;
use togle_native_terminal::ui::{
    self as shared, Asks, BannerButton, MessageAction, MessageQueue, QueueAction, Reopen, ReplyBox,
    TalkKey, TerminalQuestion, Turn, Waiting, chat_foot, foot_note, foot_problem,
    page::SmallStyle,
    typing::{Takes, press_talk, takes, talk},
};
use togle_session::{Action, Chat, PairedQueue, Session, TurnControl};

/// The most pictures that go with one message.
pub(super) const PICTURES: usize = 4;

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
        provider(self.original).label()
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
        #[cfg(windows)]
        if self.task && self.original.elsewhere() {
            self.panel.console.retry(ui);
        }
        #[cfg(windows)]
        if self.task && (self.panel.console.ready() || self.panel.console.unfinished()) {
            self.original_reply(ui, id.with("reply"));
            return;
        }
        if let Some(notice) = &self.view.notice {
            foot_note(ui, notice);
        }
        let asked = Asked {
            session: self.original.id,
            folder: &self.original.folder,
            agent: provider(self.original),
            pending: &self.view.pending,
            reveal,
        };
        self.panel.requests.show(ui, asked, self.pressed);
        // The line over the conversation offers it, and says what went wrong.
        let above = self.original.outside.is_some() && !self.task;
        let reopen = if self.panel.opening.is_some() {
            Reopen::Running
        } else {
            Reopen::Offered
        };
        if self.view.can_resume && !above && shared::continue_session(ui, None, reopen, None) {
            self.panel.resume(ui.ctx(), client, self.original);
        }
        if let Some(error) = self.panel.error.as_ref().filter(|_| !above) {
            foot_problem(ui, error);
        }
        if let Some(late) = self.panel.post.late() {
            foot_note(ui, late);
        }
        self.question(ui);
        let last = self.queue(ui);
        if self.writes {
            let answers = requests::question(&self.view.pending).is_some();
            if !self.view.disconnected && !self.view.queue.accepts && !answers {
                foot_note(ui, PairedQueue::FULL);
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
            // A request that Togle knows has its card here.
            Some(Asks::Refuse) | None => {}
        }
    }

    /// Returns the message that the Up arrow brings back.
    fn queue(&mut self, ui: &mut Ui) -> Option<u64> {
        let view = self.view;
        let rows = view
            .queued
            .iter()
            .filter(|row| row.waits() && row.legacy_receipt.is_none());
        let agents = rows.clone().any(|row| row.by_session());
        let person = rows.clone().any(|row| !row.by_session());
        // Saved reminders are collected through Agent messages. Never
        // offer Send now or Interrupt for a mailbox notification.
        let waits = rows
            .filter(|row| !row.agent_reminder())
            .filter(|row| !row.by_session() || !person && view.queue.paused)
            .map(|row| Waiting {
                id: row.id,
                text: if row.by_session() {
                    "Agent reminder"
                } else {
                    &row.text
                },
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
            editable: connected && person && empty && !self.panel.draft.conflict,
            removable: connected && person,
            clearable: connected && !agents,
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
        // The agent waits for an answer. What someone sends now is one, in
        // words only.
        let question = requests::question(&view.pending).map(|(request, _)| request);
        let answers = question.is_some();
        if let Some(quote) = self.pressed.quote.take() {
            self.panel.draft.quote = Some(quote);
            self.pressed.changed = true;
            self.panel.focus_reply = true;
        }
        if std::mem::take(&mut self.panel.focus_reply) {
            ui.memory_mut(|memory| memory.request_focus(field));
        }
        if !answers {
            self.pressed.changed |= shared::reply_quote(ui, field, &mut self.panel.draft.quote);
        }
        let session = self.original.id;
        let images = &view.draft.images;
        let conflict = self.panel.draft.conflict;
        let can_attach = !answers && !conflict && images.len() < PICTURES;
        let kind = if can_attach {
            Takes::Files
        } else {
            Takes::Words
        };
        takes(ui.ctx(), field, kind);
        let voice = talk(ui.ctx());
        let reply = ReplyBox {
            agent: self.agent(),
            can_attach,
            attached: !answers && self.panel.draft.quote.is_none() && !images.is_empty(),
            can_send: !conflict
                && (answers || view.queue.accepts && !images.iter().any(|image| image.copied)),
            waits: !answers && view.queue.holds,
            turn: (view.can_interrupt && view.asks.is_none()).then_some(Turn {
                stopping: view.queue.stopping,
                interrupts: !answers,
            }),
            task: self.task,
            talk: voice.as_ref().map(TalkKey::from),
        };
        let (draft, pressed) = (&mut self.panel.draft.text, &mut *self.pressed);
        let output = ui.add_enabled_ui(connected, |ui| {
            reply.show(ui, DESKTOP, field, draft, |ui| {
                images::attached(ui, images, view.can_save_copied_images, session, pressed);
            })
        });
        let output = output.inner;
        self.pressed.changed |= output.changed;
        self.pressed.files = dropped(ui, connected && !answers);
        let refused = if answers {
            Some("The agent waits for an answer in words. Paste the picture after that.")
        } else if conflict {
            Some("Save this draft first. Then paste the picture.")
        } else {
            None
        };
        match self.pasted(ui, field, refused.filter(|_| connected)) {
            Ok(files) => self.pressed.files.extend(files),
            Err(error) => self.panel.error = Some(error.to_string()),
        }
        match output.action {
            Some(MessageAction::Attach) => {
                let choosing = &mut self.panel.choosing;
                choosing.open(ui.ctx(), images::choose(), Wants::Reply);
            }
            Some(MessageAction::Send) => {
                self.pressed.request = Some(match question {
                    Some(request) => Request::Answer(request),
                    None => Request::Send { interrupt: false },
                });
            }
            Some(MessageAction::Interrupt) => {
                self.pressed.request = Some(Request::Send { interrupt: true });
            }
            Some(MessageAction::Stop) => self.control(TurnControl::Stop),
            Some(MessageAction::Talk) => press_talk(ui.ctx(), field),
            Some(MessageAction::Recall) => {
                if let Some(message) = last.filter(|_| !answers) {
                    self.edit(message);
                }
            }
            _ => {}
        }
        if conflict {
            // The person decides which words stay.
            self.pressed.changed = false;
            self.pressed.keep = keeps_draft(ui, connected);
        }
    }

    /// Pictures and files that someone pastes into the reply. `refused` says
    /// why it takes none now.
    fn pasted(
        &mut self,
        ui: &Ui,
        field: Id,
        refused: Option<&str>,
    ) -> anyhow::Result<Vec<PathBuf>> {
        if pastes_here(ui, field) {
            if let Some(refused) = refused {
                anyhow::bail!("{refused}");
            }
            self.panel.pasting.start()?;
        }
        self.panel.pasting.poll(ui.ctx()).unwrap_or(Ok(Vec::new()))
    }
}

/// The host has other words for this reply. Returns whether someone keeps the
/// ones in the box.
fn keeps_draft(ui: &mut Ui, connected: bool) -> bool {
    let keep = BannerButton {
        label: "Save this draft",
        style: SmallStyle::Main,
        enabled: connected,
        action: (),
    };
    shared::offers(ui, "keep-draft", vec![keep]).is_some()
}

/// A paste without words goes into the reply, also while no field has the
/// keyboard.
fn pastes_here(ui: &Ui, field: Id) -> bool {
    let focused = ui.memory(|memory| memory.focused());
    focused.is_none_or(|focused| focused == field) && ui.input(Pasting::asked)
}

#[cfg(windows)]
impl Dock<'_> {
    /// The earlier app still owns this conversation. Keep the draft in
    /// this window and submit it only to the verified original CLI.
    fn original_reply(&mut self, ui: &mut Ui, field: Id) {
        let agent = self.agent();
        let pasted = self.pasted(ui, field, None);
        let console = &mut self.panel.console;
        if let Some(error) = &console.message {
            foot_problem(ui, error);
        }
        let ready = console.ready() && !console.sending;
        takes(ui.ctx(), field, Takes::Words);
        let voice = talk(ui.ctx());
        let reply = ReplyBox {
            agent,
            can_attach: ready && console.files.len() < PICTURES,
            attached: !console.files.is_empty(),
            can_send: ready,
            waits: false,
            turn: (ready && self.view.working).then_some(Turn {
                stopping: false,
                interrupts: false,
            }),
            task: true,
            talk: voice.as_ref().map(TalkKey::from),
        };
        let mut remove = None;
        let result = ui
            .add_enabled_ui(!console.sending, |ui| {
                reply.show(ui, DESKTOP, field, &mut console.draft, |ui| {
                    remove = images::taken_out(ui, &console.files);
                })
            })
            .inner;
        if let Some(index) = remove {
            console.files.remove(index);
        }
        let mut files = dropped(ui, ready);
        match pasted {
            Ok(pasted) => files.extend(pasted),
            Err(error) => console.message = Some(error.to_string()),
        }
        match result.action {
            Some(MessageAction::Attach) => {
                let choosing = &mut self.panel.choosing;
                choosing.open(ui.ctx(), images::choose(), Wants::Original);
            }
            Some(MessageAction::Send) if ready => {
                match crate::local_console::reply(&console.draft, &console.files) {
                    Ok(keys) => console.send(keys, true),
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

/// Pictures that someone dropped on the window.
fn dropped(ui: &Ui, connected: bool) -> Vec<PathBuf> {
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

#[cfg(test)]
mod tests {
    use super::super::tests::{session, working};
    use super::*;
    use crate::clipboard::Clip;
    use eframe::egui::{self, accesskit};
    use togle_session::{ChatRequest, Prompt, Question, Quote};

    /// The reply box of a session that works.
    struct Desk {
        ctx: egui::Context,
        panel: ChatPanel,
        view: Chat,
    }

    struct Seen {
        nodes: Vec<(accesskit::NodeId, String)>,
        request: Option<Request>,
        files: Vec<PathBuf>,
    }

    impl Seen {
        fn has(&self, name: &str) -> bool {
            self.nodes.iter().any(|(_, text)| text == name)
        }
    }

    impl Desk {
        fn new(prompt: Prompt) -> Self {
            let ctx = egui::Context::default();
            togle_native_terminal::theme::apply_desktop(&ctx);
            ctx.enable_accesskit();
            let mut desk = Self {
                ctx,
                panel: ChatPanel::default(),
                view: working(vec![ChatRequest { id: 7, prompt }]),
            };
            desk.look();
            desk
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Seen {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let (original, mut pressed) = (session(), Pressed::default());
            let (panel, view) = (&mut self.panel, &self.view);
            let output = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut dock = Dock {
                        panel: &mut *panel,
                        original: &original,
                        view,
                        task: false,
                        writes: true,
                        pressed: &mut pressed,
                    };
                    let _ = dock.queue(ui);
                    dock.reply(ui, Id::new("reply"), Some(5));
                });
            });
            let update = output.platform_output.accesskit_update.unwrap();
            let nodes = update.nodes.iter().filter_map(|(id, node)| {
                let name = node.label().or(node.value())?;
                Some((*id, name.to_owned()))
            });
            Seen {
                nodes: nodes.collect(),
                request: pressed.request,
                files: pressed.files,
            }
        }

        fn look(&mut self) -> Seen {
            self.frame(Vec::new())
        }

        fn press(&mut self, name: &str) -> Option<Request> {
            let seen = self.look();
            let node = seen.nodes.iter().find(|(_, text)| text == name);
            let request = accesskit::ActionRequest {
                target: node
                    .unwrap_or_else(|| panic!("no {name} in {:?}", seen.nodes))
                    .0,
                action: accesskit::Action::Click,
                data: None,
            };
            self.frame(vec![egui::Event::AccessKitActionRequest(request)])
                .request
        }

        fn write(&mut self, words: &str) {
            self.panel.draft.text = words.into();
            self.panel.draft.quote = Quote::from_visible_text("Earlier words");
        }
    }

    #[test]
    fn automatic_reminders_offer_no_edit_or_send_even_after_a_stop() {
        let mut desk = Desk::new(Prompt::Command {
            command: "cargo test".into(),
            folder: "/work/project".into(),
            approve: true,
            deny: true,
            details: Default::default(),
        });
        let reminder = serde_json::json!({
            "id": 9, "state": "queued", "text": togle_session::collab::LEGACY_REMINDER,
            "paired_reply": {
                "device": togle_session::collab::SENDER, "membership": 0, "request": "a"
            }
        });
        desk.view.queued = vec![serde_json::from_value(reminder).unwrap()];
        let normal = desk.look();
        assert!(
            !normal.has(togle_session::collab::LEGACY_REMINDER) && !normal.has("Agent reminder")
        );
        assert!(!normal.has("Edit queued message 1"));
        desk.view.queue.paused = true;
        let stopped = desk.look();
        assert!(!stopped.has("Agent reminder") && !stopped.has("Send now"));
        assert!(!stopped.has("Edit queued message 1"));
        assert!(!stopped.has("Remove queued message 1"));
        let mine = serde_json::json!({"id": 10, "state": "queued", "text": "My own draft"});
        desk.view
            .queued
            .insert(0, serde_json::from_value(mine).unwrap());
        let both = desk.look();
        assert!(both.has("My own draft") && both.has("Edit queued message 1"));
        assert!(!both.has("Remove all") && !both.has("Edit queued message 2"));
    }

    #[test]
    fn words_answer_the_question_that_the_agent_asks() {
        let mut desk = Desk::new(Prompt::Questions {
            questions: vec![Question {
                id: "0".into(),
                text: "Which name?".into(),
                options: vec!["The old one".into()],
                free: true,
                secret: false,
                plan: false,
            }],
        });
        // It asks at its prompt, so nothing would wait for a later turn.
        desk.view.queue.holds = true;
        let seen = desk.look();
        assert!(seen.has("Stop") && !seen.has("Attach image"));
        // The clipboard stays as it is.
        desk.frame(vec![egui::Event::Paste(String::new())]);
        assert!(!desk.panel.pasting.busy());
        let refused = desk.panel.error.take().unwrap();
        assert!(refused.contains("waits for an answer"), "{refused}");
        desk.write("Both for one release");
        let seen = desk.look();
        assert!(seen.has("Send") && !seen.has("Interrupt"));
        assert!(!seen.has("Earlier words"));
        assert!(matches!(desk.press("Send"), Some(Request::Answer(7))));
        // A queue that is full does not keep someone from answering.
        desk.view.queue.accepts = false;
        assert!(matches!(desk.press("Send"), Some(Request::Answer(7))));
    }

    #[test]
    fn a_message_beside_an_approval_stays_a_message() {
        let mut desk = Desk::new(Prompt::Command {
            command: "cargo test".into(),
            folder: "/work/project".into(),
            approve: true,
            deny: true,
            details: Default::default(),
        });
        desk.view.queue.holds = true;
        assert!(desk.look().has("Attach image"));
        desk.write("Then clean up");
        assert!(desk.look().has("Earlier words"));
        let request = desk.press("Send when it finishes");
        assert!(matches!(request, Some(Request::Send { interrupt: false })));

        let picture = PathBuf::from("paste-1.png");
        desk.panel.pasting = Pasting::from(Ok(Clip::Files(vec![picture.clone()])));
        assert_eq!(desk.look().files, [picture]);
        assert!(desk.look().files.is_empty());
        desk.panel.pasting = Pasting::from(Err(anyhow::anyhow!("Too big")));
        assert!(desk.look().files.is_empty());
        assert_eq!(desk.panel.error.as_deref(), Some("Too big"));
    }

    #[test]
    fn a_picture_goes_into_the_reply_unless_another_field_has_the_keyboard() {
        let (reply, search) = (Id::new("reply"), Id::new("search"));
        let cases = [
            (None, "", true),
            (Some(reply), "", true),
            (Some(search), "", false),
            (Some(reply), "words", false),
        ];
        for (focused, words, here) in cases {
            let input = egui::RawInput {
                events: vec![egui::Event::Paste(words.into())],
                ..Default::default()
            };
            let mut seen = None;
            let _ = egui::Context::default().run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(id) = focused {
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                    seen = Some(pastes_here(ui, reply));
                });
            });
            assert_eq!(seen, Some(here), "{focused:?} {words}");
        }
    }
}
