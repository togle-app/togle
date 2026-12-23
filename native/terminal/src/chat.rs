//! An agent's conversation, in the Agents window and under a task. The agent
//! runs in its own terminal, and this panel reads and answers it.
#[cfg(feature = "voice")]
mod dictation;
mod images;
mod outside;
mod reply;
mod requests;
#[cfg(test)]
mod tests;
mod thread;
mod usage;

use crate::tasks::ReviewPane;
use eframe::egui::{self, Ui};
pub(crate) use outside::Place;
use requests::{Requests, Reveal};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use thread::Thread;
use togle_native_host::Client;
use togle_native_terminal::ui::{self as shared, Density, Earlier, ReplyDock, page::Words};
use togle_session::{Action, Chat, ChatPage, Draft, Quote, Reply, Session, keep_older};

const DESKTOP: Density = Density::Desktop;

/// The reply in the box. The host keeps a copy for the next window.
#[derive(Default)]
struct LocalDraft {
    text: String,
    quote: Option<Quote>,
    version: u64,
    /// The copy changed in another window. These words stay here until a
    /// person saves them.
    conflict: bool,
}

impl LocalDraft {
    fn load(&mut self, saved: &Draft) {
        self.text.clone_from(&saved.text);
        self.quote.clone_from(&saved.quote);
        self.version = saved.version;
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.quote.is_none()
    }
}

#[derive(Default)]
pub struct ChatPanel {
    view: Option<Chat>,
    /// Turns from before the ones that the host sends all the time.
    history: Option<ChatPage>,
    /// The last request for them brought nothing.
    history_failed: bool,
    draft: LocalDraft,
    requests: Requests,
    yolo: shared::YoloControl<(u64, u32, u64)>,
    updated: Option<Instant>,
    error: Option<String>,
    terminal_history: bool,
    resumed_cli: Option<Box<Session>>,
    open_terminal: bool,
    /// The agent asks something, and the person writes a reply for later.
    queue_box: bool,
    /// The keys go into the reply box in the next frame.
    focus_reply: bool,
    screenshot: crate::screenshot::Screenshot,
    #[cfg(feature = "voice")]
    dictation: Option<dictation::Dictation>,
}

/// What the host gets after a frame. The draft is saved first.
enum Request {
    Act(Box<Action>),
    /// Sends the draft. The turn that runs can end for it.
    Send {
        interrupt: bool,
    },
    /// Puts a queued message back into the empty box.
    Edit(u64),
    RemoveImage(u64),
}

/// What a person did in one frame.
#[derive(Default)]
struct Pressed {
    request: Option<Request>,
    /// Asks for the turns before this message.
    earlier: Option<String>,
    quote: Option<Quote>,
    /// The words or the quote changed.
    changed: bool,
    /// Saves the words of this window over the ones of another.
    keep: bool,
    files: Vec<PathBuf>,
}

impl Pressed {
    fn act(&mut self, action: Action) {
        self.request = Some(Request::Act(Box::new(action)));
    }
}

struct UnfinishedReply {
    draft: LocalDraft,
    error: Option<String>,
}

pub struct UnfinishedChatInput {
    reply: Option<UnfinishedReply>,
    requests: Requests,
}

impl ChatPanel {
    pub fn new(terminal_history: bool) -> Self {
        Self {
            terminal_history,
            ..Self::default()
        }
    }

    pub fn pending(&self) -> usize {
        self.view.as_ref().map_or(0, |view| view.pending.len())
    }

    pub fn attached_cli(&mut self) {
        if !self.terminal_history {
            self.terminal_history = true;
            self.history = None;
            self.requests = Requests::default();
            self.updated = None;
        }
    }

    pub fn take_resumed_cli(&mut self) -> Option<Box<Session>> {
        let resumed = self.resumed_cli.take();
        if resumed.is_some() {
            self.attached_cli();
        }
        resumed
    }

    /// Whether someone asked for the agent's own screen.
    pub fn take_open_terminal(&mut self) -> bool {
        std::mem::take(&mut self.open_terminal)
    }

    pub fn take_unfinished_input(mut self) -> Option<UnfinishedChatInput> {
        self.requests.forget_empty();
        let reply = self.draft.conflict.then_some(UnfinishedReply {
            draft: self.draft,
            error: self.error,
        });
        (reply.is_some() || self.requests.answering()).then_some(UnfinishedChatInput {
            reply,
            requests: self.requests,
        })
    }

    pub fn restore_unfinished_input(&mut self, input: UnfinishedChatInput) {
        self.requests = input.requests;
        if let Some(UnfinishedReply { draft, error }) = input.reply {
            self.draft = draft;
            self.error = error;
        }
    }

    pub fn has_unfinished_input(&self) -> bool {
        #[cfg(feature = "voice")]
        if self.dictation.is_some() {
            return true;
        }
        self.draft.conflict
            || self.yolo.is_open()
            || self.screenshot.has_unfinished_input()
            || self.requests.answering()
    }

    /// Brings a request into view.
    pub fn review(&mut self, request: u64) {
        self.requests.review(request);
        self.updated = None;
    }

    pub fn yolo_control(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        master: &Session,
    ) -> Option<String> {
        let mode = if master.ended || master.imported.is_some() {
            shared::YoloMode::unavailable(shared::STOPPED_PERMISSIONS)
        } else if self.terminal_history || master.cli.is_some() {
            shared::YoloMode::unavailable(shared::CLI_PERMISSIONS)
        } else if let Some(view) = self
            .view
            .as_ref()
            .filter(|view| view.ready && !view.disconnected)
        {
            shared::YoloMode {
                enabled: view.yolo.enabled,
                control: Ok((master.id, master.pid, view.yolo.version)),
            }
        } else {
            shared::YoloMode::unavailable("Wait for this session to reconnect.")
        };
        let title = master.label.as_deref().unwrap_or("Agent session");
        let ((session, _, version), enabled) = self.yolo.show(ui, DESKTOP, mode, title)?;
        self.updated = None;
        match client.call(Action::SetCodexYolo {
            session,
            enabled,
            version,
        }) {
            Ok(Reply::Ok) => None,
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not change YOLO for this session.".into()),
        }
    }

    pub fn show_usage(&self, ui: &mut Ui) {
        if let Some(view) = &self.view {
            usage::show(ui, &view.usage);
        }
    }

    pub fn cancel_dictation(&mut self, client: &mut Client, session: u64) {
        #[cfg(feature = "voice")]
        self.drop_dictation(client, session);
        #[cfg(not(feature = "voice"))]
        let _ = (client, session);
    }

    pub fn refresh(&mut self, ctx: &egui::Context, client: &mut Client, session: u64) {
        let interval = Duration::from_millis(180);
        ctx.request_repaint_after(interval);
        if self.updated.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        self.updated = Some(Instant::now());
        match client.call(Action::CodexChat { session }) {
            Ok(Reply::Chat(view)) => {
                self.keep_history(&view);
                self.requests.keep(&view.pending);
                if (self.view.is_none() || self.draft.version != view.draft.version)
                    && !self.draft.conflict
                {
                    self.draft.load(&view.draft);
                }
                if view.asks.is_none() {
                    self.queue_box = false;
                }
                self.view = Some(view);
            }
            _ => {
                if let Some(view) = &mut self.view {
                    view.disconnected = true;
                    view.pending.clear();
                }
                self.error =
                    Some("Could not read the conversation. Reopen the window to reconnect.".into());
            }
        }
    }

    /// The host sends the last turns. Those that leave its list stay with the
    /// earlier ones that a person asked for.
    fn keep_history(&mut self, next: &Chat) {
        let last = self.view.as_mut().map(|view| &mut view.messages);
        let before = last.map(std::mem::take).unwrap_or_default();
        if let Some(history) = &mut self.history
            && !keep_older(&mut history.messages, before, &next.messages, |row| {
                Some(&row.id)
            })
        {
            self.history = None;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        original: &Session,
        review: Option<&mut ReviewPane<'_>>,
    ) {
        #[cfg(feature = "voice")]
        self.poll_dictation(ui, client, original.id);
        self.poll_screenshot(ui, client, original.id);
        let Some(view) = self.view.take() else {
            self.connecting(ui, review);
            return;
        };
        let pressed = self.draw(ui, client, original, &view, review);
        let saved = view.draft.version;
        self.view = Some(view);
        self.apply(client, original.id, saved, pressed);
    }

    fn connecting(&self, ui: &mut Ui, review: Option<&mut ReviewPane<'_>>) {
        let words = |ui: &mut Ui| match &self.error {
            Some(error) => Words::Problem.show(ui, DESKTOP, error),
            None => Words::Note.show(ui, DESKTOP, "Reading the conversation…"),
        };
        let Some(pane) = review else {
            words(ui);
            return;
        };
        let page = shared::TaskPage::of(ui.available_width());
        shared::task_details(ui, ui.id().with("connecting"), |ui| {
            pane.heading(ui, page, None);
            words(ui);
            if pane.decides() {
                ui.add_space(13.);
                pane.actions(ui);
            }
        });
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        original: &Session,
        view: &Chat,
        review: Option<&mut ReviewPane<'_>>,
    ) -> Pressed {
        let mut pressed = Pressed::default();
        let task = review.is_some();
        let id = ui.id().with(("session-chat", original.id, task));
        let reveal = self.requests.reveal(&view.pending);
        if reveal == Reveal::Expired && !view.disconnected {
            self.error = Some("That request is no longer pending.".into());
        }
        let resolved = review.as_ref().is_some_and(|pane| pane.resolved());
        let writes = self.writes(view, resolved);
        if !task {
            if self.outside(ui, original, view.can_resume, Place::Chat) {
                self.resume(ui.ctx(), client, original);
            }
            let known = view.can_resume || view.notice.is_some() || original.outside.is_some();
            if view.disconnected && !known {
                ui.weak("Disconnected");
            }
            usage::show(ui, &view.usage);
            shared::chat_band(ui);
        }
        // The next frame knows the height.
        let estimate = 60. + if self.draft.quote.is_some() { 50. } else { 0. };
        let continues = view.can_resume && (task || original.outside.is_none());
        let dock = ReplyDock::new(ui, id, estimate + if continues { 40. } else { 0. });
        let history = self.history.as_ref();
        let thread = Thread {
            session: original,
            view,
            loaded: history.map_or(&[], |page| page.messages.as_slice()),
            earlier: match history.map_or(view.earlier, |page| page.earlier) {
                false => Earlier::Complete,
                true if self.history_failed => Earlier::Failed,
                true => Earlier::Offered,
            },
            can_quote: client.supports_chat_quotes()
                && writes
                && view.queue.accepts
                && !self.draft.conflict,
        };
        let opens = thread.show(ui, id, &dock, review, &mut pressed);
        self.open_terminal |= opens;
        dock.show(ui, |ui| {
            let mut dock = reply::Dock {
                panel: self,
                original,
                view,
                task,
                writes,
                pressed: &mut pressed,
            };
            dock.show(ui, client, id, reveal)
        });
        pressed
    }

    fn outside(&self, ui: &mut Ui, original: &Session, continues: bool, place: Place) -> bool {
        outside::show(ui, original, continues, place, self.error.as_deref())
    }

    /// What stands in place of the terminal of a conversation that Togle does
    /// not run.
    pub fn show_without_terminal(&mut self, ui: &mut Ui, client: &mut Client, original: &Session) {
        let view = self.view.as_ref();
        let continues = view.map_or(original.can_resume, |view| view.can_resume);
        if self.outside(ui, original, continues, Place::Terminal) {
            self.resume(ui.ctx(), client, original);
        }
    }

    /// Opens the agent of a saved conversation again.
    fn resume(&mut self, ctx: &egui::Context, client: &mut Client, original: &Session) {
        self.updated = None;
        match crate::pane_sync::continue_agent(client, original) {
            Ok(started) => {
                self.error = None;
                self.resumed_cli = Some(Box::new(started));
                ctx.request_repaint();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    /// Whether the reply box shows. A question of the agent takes its place
    /// until someone wants to write a reply for later. Words that could not
    /// be saved stay in sight.
    fn writes(&self, view: &Chat, resolved: bool) -> bool {
        self.draft.conflict
            || !resolved && !view.disconnected && (view.asks.is_none() || self.queue_box)
    }

    fn apply(&mut self, client: &mut Client, session: u64, saved: u64, pressed: Pressed) {
        if let Some(before) = pressed.earlier {
            self.read_earlier(client, session, before);
        }
        if pressed.changed || pressed.keep {
            let version = if pressed.keep {
                saved
            } else {
                self.draft.version
            };
            if !self.save_draft(client, session, version) {
                return;
            }
        }
        if !pressed.files.is_empty() && !self.draft.conflict {
            self.attach(client, session, pressed.files);
            return;
        }
        if let Some(request) = pressed.request {
            self.request(client, session, request);
        }
    }

    fn read_earlier(&mut self, client: &mut Client, session: u64, before: String) {
        match client.call(Action::EarlierChat { session, before }) {
            Ok(Reply::EarlierChat(mut page)) => {
                if let Some(loaded) = self.history.take() {
                    page.messages.extend(loaded.messages);
                }
                self.history = Some(page);
                self.history_failed = false;
            }
            _ => self.history_failed = true,
        }
    }

    /// Returns whether the host has these words now.
    fn save_draft(&mut self, client: &mut Client, session: u64, version: u64) -> bool {
        let quotes = self.draft.quote.is_none() || client.supports_chat_quotes();
        let error = if quotes {
            match client.call(Action::CodexDraft {
                session,
                text: self.draft.text.clone(),
                quote: self.draft.quote.clone(),
                version,
            }) {
                Ok(Reply::Draft(saved)) => {
                    self.draft.version = saved.version;
                    self.draft.conflict = false;
                    self.error = None;
                    return true;
                }
                Ok(Reply::Error(error)) => {
                    self.updated = None;
                    error
                }
                _ => "Could not save this draft.".into(),
            }
        } else {
            "Reconnect to the updated host to keep this quote.".into()
        };
        self.error = Some(error);
        self.draft.conflict = true;
        false
    }

    fn attach(&mut self, client: &mut Client, session: u64, files: Vec<PathBuf>) {
        for source in files {
            match client.call(Action::AddCodexImage {
                session,
                source,
                version: self.draft.version,
            }) {
                Ok(Reply::Draft(saved)) => {
                    self.draft.version = saved.version;
                    self.error = None;
                }
                Ok(Reply::Error(error)) => {
                    self.error = Some(error);
                    break;
                }
                _ => {
                    self.error = Some("Could not attach the image.".into());
                    break;
                }
            }
        }
        self.updated = None;
    }

    fn request(&mut self, client: &mut Client, session: u64, request: Request) {
        let sends = matches!(request, Request::Send { .. });
        let edits = matches!(request, Request::Edit(_));
        let text = || self.draft.text.clone();
        let quote = || self.draft.quote.clone();
        let action = match request {
            Request::Act(action) => *action,
            Request::Send { interrupt: false } => Action::CodexSend {
                session,
                text: text(),
                quote: quote(),
                draft_version: Some(self.draft.version),
            },
            Request::Send { interrupt: true } => Action::InterruptAndSend {
                session,
                text: text(),
                quote: quote(),
                draft_version: Some(self.draft.version),
            },
            Request::Edit(message) => Action::ControlTurn {
                session,
                control: togle_session::TurnControl::Edit { message },
            },
            Request::RemoveImage(image) => Action::RemoveCodexImage {
                session,
                image,
                version: self.draft.version,
            },
        };
        match client.call(action) {
            Ok(Reply::Queued | Reply::Ok) => {
                if sends {
                    self.draft.text.clear();
                    self.draft.quote = None;
                    self.queue_box = false;
                }
            }
            Ok(Reply::Draft(saved)) if edits => {
                self.draft.load(&saved);
                self.focus_reply = true;
            }
            Ok(Reply::Draft(saved)) => self.draft.version = saved.version,
            Ok(Reply::Error(error)) => {
                self.error = Some(error);
                return;
            }
            _ => {
                self.error = Some("The agent did not confirm receipt.".into());
                return;
            }
        }
        self.error = None;
        self.updated = None;
    }

    /// F8 takes a picture of the screen for the reply.
    fn poll_screenshot(&mut self, ui: &Ui, client: &mut Client, session: u64) {
        if ui.input(|input| input.focused && input.key_pressed(egui::Key::F8))
            && self.view.as_ref().is_some_and(|view| !view.disconnected)
            && let Err(error) = self.screenshot.start()
        {
            self.error = Some(error.to_string());
        }
        match self.screenshot.preview(ui.ctx()) {
            Ok(Some(_)) if self.draft.conflict => {
                self.error = Some("Save the current draft before attaching a screenshot.".into())
            }
            Ok(Some(file)) => self.attach(client, session, vec![file.to_path_buf()]),
            Ok(None) => {}
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}
