//! An agent's conversation, in the Agents window and under a task. The agent
//! runs in its own terminal, and this panel reads and answers it.
mod images;
mod outside;
mod refresh;
mod reply;
mod requests;
#[cfg(test)]
mod tests;
mod thread;
mod usage;

use crate::{launcher::steady::Working, pane_sync::Opening, tasks::ReviewPane};
use eframe::egui::{self, Ui};
use outside::Banner;
pub(crate) use outside::{Go, Vacancy, opening};
use requests::{Asked, Requests, Reveal};
use std::{path::PathBuf, time::Instant};
use thread::Thread;
use togle_native_host::Client;
use togle_native_terminal::ui::{self as shared, Density, Earlier, ReplyDock, page::Words};
use togle_session::{Action, Chat, ChatPage, Draft, Provider, Quote, Reply, Session, keep_older};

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
    #[cfg(windows)]
    pub(crate) console: crate::local_console::LocalConsole,
    view: Option<Chat>,
    figures: usage::Figures,
    /// Turns from before the ones that the host sends all the time.
    history: Option<ChatPage>,
    /// The last request for them brought nothing.
    history_failed: bool,
    draft: LocalDraft,
    requests: Requests,
    /// Ask Geni can point to a request that arrived after the last snapshot.
    review_after_read: Option<u64>,
    yolo: shared::YoloControl<(u64, u32, u64)>,
    reads: refresh::Reader,
    /// Smooths what an older host says about the agent.
    steady: Option<Working>,
    error: Option<String>,
    terminal_history: bool,
    resumed_cli: Option<Box<Session>>,
    /// The conversation opens here at this moment.
    opening: Option<Opening>,
    /// Why it did not open here the last time.
    refused: Option<String>,
    /// Someone wants it here from its terminal, and reads what that does.
    takes_over: bool,
    open_terminal: bool,
    /// The agent asks something, and the person writes a reply for later.
    queue_box: bool,
    /// The keys go into the reply box in the next frame.
    focus_reply: bool,
    screenshot: crate::screenshot::Screenshot,
    pictures: images::Pictures,
    /// A picture on its way from the clipboard into the reply.
    pasting: crate::clipboard::Pasting,
}

/// What the host gets after a frame. The draft is saved first.
enum Request {
    Act(Box<Action>),
    /// Sends the draft. The turn that runs can end for it.
    Send {
        interrupt: bool,
    },
    /// The words in the box answer this request of the agent.
    Answer(u64),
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
    #[cfg(windows)]
    console: Option<crate::local_console::LocalConsole>,
}

impl ChatPanel {
    pub(crate) fn task_progress(&self) -> Option<&str> {
        self.view
            .as_ref()
            .filter(|view| view.working)?
            .progress
            .as_deref()
            .filter(|text| !text.trim().is_empty())
    }

    pub fn new(terminal_history: bool) -> Self {
        Self {
            terminal_history,
            ..Self::default()
        }
    }

    pub fn attached_cli(&mut self) {
        self.takes_over = false;
        self.refused = None;
        if !self.terminal_history {
            self.terminal_history = true;
            self.history = None;
            self.requests = Requests::default();
            self.reads.invalidate();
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
        let keep = reply.is_some() || self.requests.answering();
        #[cfg(windows)]
        let console = self.console.unfinished().then_some(self.console);
        #[cfg(windows)]
        let keep = keep || console.is_some();
        keep.then_some(UnfinishedChatInput {
            reply,
            requests: self.requests,
            #[cfg(windows)]
            console,
        })
    }

    pub fn restore_unfinished_input(&mut self, input: UnfinishedChatInput) {
        #[cfg(windows)]
        if let Some(console) = input.console {
            self.console = console;
        }
        self.requests = input.requests;
        if let Some(UnfinishedReply { draft, error }) = input.reply {
            self.draft = draft;
            self.error = error;
        }
    }

    pub fn has_unfinished_input(&self) -> bool {
        #[cfg(windows)]
        if self.console.unfinished() {
            return true;
        }
        self.draft.conflict
            || self.yolo.is_open()
            || self.screenshot.has_unfinished_input()
            || self.requests.answering()
    }

    /// Brings a request into view.
    pub fn review(&mut self, request: u64) {
        self.review_after_read = Some(request);
        self.reads.invalidate();
    }

    pub fn yolo_control(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        master: &Session,
    ) -> Option<String> {
        if master.elsewhere() {
            ui.add_enabled(
                false,
                egui::Button::new(egui::RichText::new("YOLO").size(11.5)),
            )
            .on_disabled_hover_text("The original app manages this agent’s YOLO setting.");
            return None;
        }
        let mode = yolo_mode(master, self.view.as_ref());
        let title = master.label.as_deref().unwrap_or("Agent session");
        let ((session, _, version), enabled) = self.yolo.show(ui, DESKTOP, mode, title)?;
        self.reads.invalidate();
        match client.call(Action::SetCodexYolo {
            session,
            enabled,
            version,
        }) {
            Ok(Reply::Ok) => None,
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Check the session before trying again.".into()),
        }
    }

    /// The line with what the conversation used. It always has the same
    /// height.
    pub fn show_usage(&self, ui: &mut Ui) {
        self.figures.show(ui);
    }

    pub fn model(&self) -> Option<String> {
        self.figures.model()
    }

    /// The approvals that the agent shows on its own screen, over its
    /// terminal.
    pub fn show_approvals(&mut self, ui: &mut Ui, client: &mut Client, original: &Session) {
        let agent = provider(original);
        let shows = |view: &Chat| !view.pending.is_empty() && !view.disconnected;
        if agent == Provider::Claude || !self.view.as_ref().is_some_and(shows) {
            return;
        }
        let Some(view) = self.view.take() else {
            return;
        };
        let mut pressed = Pressed::default();
        let asked = Asked {
            session: original.id,
            agent,
            pending: &view.pending,
            reveal: self.requests.reveal(&view.pending),
        };
        egui::ScrollArea::vertical()
            .id_salt("terminal-requests")
            .max_height(ui.available_height() * 0.45)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.;
                self.requests.show(ui, asked, &mut pressed);
            });
        if let Some(error) = &self.error {
            shared::foot_line(ui, Words::Problem, error);
        }
        let saved = view.draft.version;
        self.view = Some(view);
        self.apply(client, original.id, saved, pressed);
    }

    pub fn refresh(&mut self, ctx: &egui::Context, client: &Client, session: &Session) {
        self.refresh_for(ctx, client, session, false);
    }

    pub fn pause_terminal(&mut self) {
        self.reads.pause();
        #[cfg(windows)]
        self.console.pause();
    }

    pub fn refresh_for(
        &mut self,
        ctx: &egui::Context,
        client: &Client,
        session: &Session,
        terminal: bool,
    ) {
        let change = self
            .reads
            .select(client.endpoint(), client.generation(), session);
        match change {
            refresh::Change::Same => {}
            refresh::Change::Different => {
                let reads = std::mem::take(&mut self.reads);
                *self = Self::new(session.terminal_history());
                self.reads = reads;
            }
            refresh::Change::Reconnected => {
                // The same conversation can resume on a new process. Keep
                // unsaved input, but do not expose its predecessor's actions.
                self.view = None;
                self.history = None;
                self.pictures = images::Pictures::default();
            }
        }
        self.steady = (!terminal && !client.knows_agent_states())
            .then(|| self.steady.take().unwrap_or_default());
        self.reads.terminal(terminal);
        if let Some(snapshot) = self.reads.poll(ctx, self.draft.version) {
            self.snapshot(snapshot);
        }
        self.figures.follow(session, self.view.as_ref());
    }

    fn snapshot(&mut self, snapshot: Result<Chat, ()>) {
        match snapshot {
            Ok(mut view) => {
                if let Some(steady) = &mut self.steady {
                    steady.settle(&mut view, Instant::now());
                }
                if self.error.as_deref() == Some(refresh::FAILED) {
                    self.error = None;
                }
                self.keep_history(&view);
                self.requests.keep(&view.pending);
                if let Some(request) = self.review_after_read.take() {
                    self.requests.review(request);
                }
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
                    view.working = false;
                    view.progress = None;
                    view.pending.clear();
                }
                self.error = Some(refresh::FAILED.into());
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
        self.poll_screenshot(ui, client, original.id);
        self.poll_opening();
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
        #[cfg(windows)]
        if task {
            self.console.update(ui.ctx(), client, original, false);
        }
        let id = ui.id().with(("session-chat", original.id, task));
        let reveal = self.requests.reveal(&view.pending);
        if reveal == Reveal::Expired && !view.disconnected {
            self.error = Some("That request is no longer pending.".into());
        }
        let resolved = review.as_ref().is_some_and(|pane| pane.resolved());
        let writes = self.writes(view, resolved);
        if !task {
            self.outside(ui, client, original, view.can_resume);
            let known = view.can_resume || view.notice.is_some() || original.outside.is_some();
            if view.disconnected && !known {
                ui.weak("Disconnected");
            }
            self.figures.show(ui);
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
                && requests::question(&view.pending).is_none()
                && view.queue.accepts
                && !self.draft.conflict,
        };
        self.pictures.begin(
            ui.ctx(),
            client.endpoint(),
            client.generation(),
            original.id,
        );
        let opens = thread.show(ui, id, &dock, review, &mut pressed, &mut self.pictures);
        self.pictures.finish(ui.ctx(), id);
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

    /// The line about a conversation that Togle does not run.
    fn outside(&mut self, ui: &mut Ui, client: &Client, original: &Session, continues: bool) {
        #[cfg(windows)]
        if original.elsewhere() {
            self.console.retry(ui);
        }
        #[cfg(windows)]
        if original.elsewhere() && self.console.released {
            if ui.button("Open original terminal").clicked() {
                self.console.released = false;
                ui.ctx().request_repaint();
            }
            return;
        }
        let banner = Banner {
            problem: self.error.as_deref(),
            ..self.banner(client, original, continues)
        };
        if let Some(go) = banner.show(ui) {
            self.go(ui.ctx(), client, original, go);
        }
    }

    fn banner<'a>(&'a self, client: &Client, original: &'a Session, continues: bool) -> Banner<'a> {
        Banner {
            session: original,
            continues,
            moves: client.supports_take_over() && original.can_move_here(),
            asked: self.takes_over,
            opening: self.opening.is_some(),
            problem: self.refused.as_deref(),
        }
    }

    /// Does what someone pressed about it.
    pub fn go(&mut self, ctx: &egui::Context, client: &Client, original: &Session, go: Go) {
        match go {
            Go::Here => self.resume(ctx, client, original),
            Go::TakeOver => self.open_here(ctx, client, original, true),
            Go::Ask(shown) => {
                self.takes_over = shown;
                self.error = None;
                self.refused = None;
            }
            Go::Read => {}
        }
    }

    /// Shows what a takeover does, for a press in the list of agents.
    pub fn ask_take_over(&mut self) {
        self.takes_over = true;
    }

    /// What stands in the pane of its terminal while Togle does not run it.
    pub fn vacancy(&self, client: &Client, original: &Session) -> Vacancy {
        self.banner(client, original, self.continues(original))
            .vacancy()
    }

    /// Whether the agent can go on with this conversation.
    pub fn continues(&self, original: &Session) -> bool {
        let view = self.view.as_ref();
        view.map_or(original.can_resume, |view| view.can_resume)
    }

    /// Opens the agent of a saved conversation again.
    pub fn resume(&mut self, ctx: &egui::Context, client: &Client, original: &Session) {
        self.open_here(ctx, client, original, false);
    }

    fn open_here(&mut self, ctx: &egui::Context, client: &Client, original: &Session, take: bool) {
        if self.opening.is_some() {
            return;
        }
        self.error = None;
        self.refused = None;
        match Opening::start(ctx, client, original, take) {
            Ok(opening) => self.opening = Some(opening),
            Err(error) => self.not_opened(error.to_string()),
        }
    }

    fn not_opened(&mut self, error: String) {
        self.error = Some(error.clone());
        self.refused = Some(error);
    }

    pub fn poll_opening(&mut self) {
        let Some(answer) = self.opening.as_ref().and_then(Opening::poll) else {
            return;
        };
        self.opening = None;
        self.reads.invalidate();
        self.takes_over = false;
        match answer {
            Ok(started) => self.resumed_cli = Some(Box::new(started)),
            Err(error) => self.not_opened(error.to_string()),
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
        self.reads.invalidate();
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
                    self.reads.invalidate();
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
        self.reads.invalidate();
    }

    fn request(&mut self, client: &mut Client, session: u64, request: Request) {
        let sends = matches!(request, Request::Send { .. });
        let answers = matches!(request, Request::Answer(_));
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
            Request::Answer(request) => {
                let pending = self.view.as_ref().map_or(&[][..], |view| &view.pending);
                let words = &self.draft.text;
                let Some(answers) = self.requests.answered_by(pending, request, words) else {
                    return;
                };
                Action::CodexAnswer {
                    session,
                    request,
                    answers,
                }
            }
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
        self.reads.invalidate();
        match client.call(action) {
            Ok(Reply::Queued | Reply::Ok) => {
                if sends || answers {
                    self.draft.text.clear();
                    self.draft.quote = None;
                    self.queue_box = false;
                }
                // The host still has the words that were an answer.
                if answers && !self.save_draft(client, session, self.draft.version) {
                    return;
                }
            }
            Ok(Reply::Draft(saved)) if edits => {
                self.draft.load(&saved);
                self.focus_reply = true;
            }
            Ok(Reply::Draft(saved)) => self.draft.version = saved.version,
            Ok(Reply::Error(error)) => {
                self.requests.refused();
                self.error = Some(error);
                return;
            }
            _ => {
                self.requests.refused();
                self.error = Some("The agent did not confirm receipt.".into());
                return;
            }
        }
        self.error = None;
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

/// The agent of this conversation.
pub(crate) fn provider(session: &Session) -> Provider {
    let cli = session.cli.as_ref().map(|cli| cli.provider);
    let copy = session.imported.as_ref().map(|source| source.provider);
    cli.or(copy).unwrap_or(Provider::Codex)
}

/// How YOLO stands for this session, and whether someone can switch it.
fn yolo_mode(master: &Session, view: Option<&Chat>) -> shared::YoloMode<'static, (u64, u32, u64)> {
    let connected = view.filter(|view| !view.disconnected);
    let reason = if master.ended || master.imported.is_some() {
        shared::STOPPED_PERMISSIONS
    } else {
        match connected.map(|view| view.yolo) {
            Some(yolo) if yolo.available => {
                return shared::YoloMode {
                    enabled: yolo.enabled,
                    control: Ok((master.id, master.pid, yolo.version)),
                };
            }
            Some(_) => shared::CLI_PERMISSIONS,
            None => "Wait for this session to reconnect.",
        }
    };
    shared::YoloMode::unavailable(reason)
}
