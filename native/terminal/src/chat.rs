//! An agent's conversation, in the Sessions window and under a task. The agent
//! runs in its own terminal, and this panel reads and answers it.
mod images;
mod output;
mod outside;
pub(crate) mod post;
pub(crate) mod refresh;
mod reply;
mod requests;
mod sending;
#[cfg(test)]
mod tests;
mod thread;
mod usage;

use crate::{
    file_dialog::Choosing,
    launcher::steady::Working,
    notes::{self, Tone},
    pane_sync::Opening,
};
use eframe::egui::{self, Ui};
pub(crate) use output::{Handed, Place, READS};
use outside::Banner;
pub(crate) use outside::{Go, Vacancy, can_return, opening};
use post::{Back, Event, Line, Order, Picture, Post, Words as Said};
pub(crate) use reply::Echoes;
use requests::{Asked, Requests, Reveal};
use sending::Sending;
use std::{path::PathBuf, time::Instant};
use thread::Thread;
use togle_native_host::Client;
#[cfg(windows)]
use togle_native_terminal::view;
use togle_native_terminal::{
    lend,
    pages::team::command,
    ui::{self as shared, Density, Earlier, ReplyDock},
};
use togle_session::{
    Action, Chat, ChatPage, ImageAttachment, Prompt, Provider, Quote, Reply, SeenRequest, Session,
    in_another_folder, keep_older,
};

const DESKTOP: Density = Density::Desktop;
const QUOTE: &str = "Update Togle on this computer to keep this quote.";
/// Where a person decides what YOLO leaves alone.
const HERE: &str = "this computer";

/// The reply in the box. The host keeps a copy for the next window.
#[derive(Default)]
struct LocalDraft {
    text: String,
    quote: Option<Quote>,
    /// The copy changed in another window. These words stay here until a
    /// person saves them.
    conflict: bool,
}

impl LocalDraft {
    fn put(&mut self, words: Said) {
        self.text = words.text;
        self.quote = words.quote;
    }

    fn words(&self) -> Said {
        Said {
            text: self.text.clone(),
            quote: self.quote.clone(),
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.quote.is_none()
    }
}

#[derive(Default)]
pub struct ChatPanel {
    /// A saved first reminder can outlive its withdrawn letters on disk.
    pub(crate) archived_start: bool,
    #[cfg(windows)]
    pub(crate) console: crate::local_console::LocalConsole,
    view: Option<Chat>,
    figures: usage::Figures,
    /// Turns from before the ones that the host sends all the time.
    history: Option<ChatPage>,
    /// The last request for them brought nothing.
    history_failed: bool,
    draft: LocalDraft,
    /// Everything that changes something goes through it.
    post: Post,
    /// What left the box and is not in `view` yet.
    sending: Vec<Sending>,
    /// So many messages left the box.
    sent: u64,
    /// The host took one of them since the page of the task looked.
    arrived: bool,
    /// The one with the output of a shell.
    handed: Option<output::Message>,
    requests: Requests,
    above: Above,
    /// Ask Geni can point to a request that arrived after the last snapshot.
    review_after_read: Option<u64>,
    yolo: shared::YoloControl<(u64, u32, u64)>,
    /// Why YOLO did not change.
    yolo_problem: Option<String>,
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
    /// What the box had when the frame that is drawn now began. It is still
    /// here after a frame that failed, which could not save what someone wrote
    /// in it.
    began: Option<Said>,
    screenshot: crate::screenshot::Screenshot,
    pictures: images::Pictures,
    /// A picture on its way from the clipboard into the reply.
    pasting: crate::clipboard::Pasting,
    /// A dialog of the system that someone opened from here.
    choosing: Choosing<Wants>,
}

/// What a dialog of a conversation asks for.
enum Wants {
    /// Pictures for the reply.
    Reply,
    /// The same for the terminal of the earlier app.
    #[cfg(windows)]
    Original,
    /// The place of a copy of this picture.
    Copy { session: u64, image: u64 },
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
    /// One of the listed answers, with its words for the conversation.
    Choose(Box<Action>, String),
    /// Puts a queued message back into the empty box.
    Edit(u64),
    RemoveImage(u64),
}

/// What the line above a terminal says about its agent. It leads to the
/// answers, so the requests of that kind have no card below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Above {
    #[default]
    Nothing,
    Command,
    Question,
}

/// Whether the agent waits for words or a choice and does nothing meanwhile.
pub(crate) fn asks(view: &Chat) -> bool {
    requests::question(&view.pending).is_some()
}

/// What a person did in one frame.
#[derive(Default)]
struct Pressed {
    request: Option<Request>,
    /// Asks for the turns before this message.
    earlier: Option<String>,
    quote: Option<Quote>,
    /// Takes the quote out of the reply.
    unquote: bool,
    /// The words or the quote changed.
    changed: bool,
    /// Saves the words of this window over the ones of another.
    keep: bool,
    files: Vec<PathBuf>,
    /// Someone wants a copy of this picture, which this session has.
    copy: Option<(u64, ImageAttachment)>,
}

impl Pressed {
    fn act(&mut self, action: Action) {
        self.request = Some(Request::Act(Box::new(action)));
    }
}

struct UnfinishedReply {
    draft: LocalDraft,
    error: Option<String>,
    post: Post,
    sending: Vec<Sending>,
    sent: u64,
}

pub struct UnfinishedChatInput {
    reply: Option<UnfinishedReply>,
    requests: Requests,
    #[cfg(windows)]
    console: Option<crate::local_console::LocalConsole>,
}

impl UnfinishedChatInput {
    /// Only this window has something in it. An order that the host carried
    /// out in the meantime left nothing.
    pub fn stays(&self) -> bool {
        #[cfg(windows)]
        if self.console.is_some() {
            return true;
        }
        let reply = self.reply.as_ref();
        reply.is_some_and(|reply| reply.draft.conflict || reply.post.open())
            || self.requests.answering()
    }
}

impl ChatPanel {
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
        let reply = (self.draft.conflict || self.post.open()).then_some(UnfinishedReply {
            draft: self.draft,
            error: self.error,
            post: self.post,
            sending: self.sending,
            sent: self.sent,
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
        if let Some(reply) = input.reply {
            self.draft = reply.draft;
            self.error = reply.error;
            self.post = reply.post;
            self.sending = reply.sending;
            self.sent = reply.sent;
        }
    }

    pub fn has_unfinished_input(&self) -> bool {
        #[cfg(windows)]
        if self.console.unfinished() {
            return true;
        }
        self.draft.conflict
            || self.post.open()
            || self.yolo.is_open()
            || self.screenshot.has_unfinished_input()
            || self.requests.answering()
    }

    /// Someone still chooses a file for it.
    pub fn chooses(&self) -> bool {
        #[cfg(windows)]
        if self.console.chooses() {
            return true;
        }
        self.choosing.waits()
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
            shared::no_yolo_here(ui, "The original app manages this agent’s YOLO setting.");
            return None;
        }
        let view = self.view.as_ref();
        let mode = yolo_mode(master, view);
        let waiting = view.map(|view| waiting(master, view)).unwrap_or_default();
        let page = || yolo_page(master, &waiting);
        let changed = self.yolo.show(ui, DESKTOP, mode, page);
        if let Some(((session, _, version), enabled)) = changed {
            let action = Action::SetCodexYolo {
                session,
                enabled,
                version,
                seen: enabled.then_some(waiting.seen),
            };
            let line = Line {
                ctx: ui.ctx(),
                endpoint: client.endpoint(),
                session: master.id,
            };
            self.order(line, client, Order::Yolo(Box::new(action)));
        }
        self.yolo_problem.take()
    }

    /// The line with what the conversation used. It always has the same
    /// height.
    pub fn show_usage(&self, ui: &mut Ui) {
        self.figures.show(ui);
    }

    pub fn model(&self) -> Option<String> {
        self.figures.model()
    }

    /// The requests that need more than the agent's own screen, over its
    /// terminal. Only asynchronous Codex questions leave the live editor
    /// running underneath the cards.
    pub fn show_approvals(&mut self, ui: &mut Ui, client: &mut Client, original: &Session) -> bool {
        let agent = provider(original);
        let above = std::mem::take(&mut self.above);
        let shows = |view: &Chat| {
            !view.disconnected && !requests::over_terminal(agent, &view.pending, above).is_empty()
        };
        let Some(view) = self.view.as_ref().filter(|view| shows(view)) else {
            return false;
        };
        let keeps_editor = agent == Provider::Codex && view.pending.iter().all(|request| {
            matches!(&request.prompt, Prompt::Questions { questions } if requests::asynchronous(questions))
        });
        let mut pressed = Pressed::default();
        lend::open(
            self,
            |chat| &mut chat.view,
            |chat, view| {
                let pending = requests::over_terminal(agent, &view.pending, above);
                let asked = Asked {
                    session: original.id,
                    folder: &original.folder,
                    agent,
                    pending: &pending,
                    reveal: chat.requests.reveal(&view.pending),
                };
                egui::ScrollArea::vertical()
                    .id_salt("terminal-requests")
                    .max_height(ui.available_height() * 0.45)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.;
                        chat.requests.show(ui, asked, &mut pressed);
                    });
                if let Some(error) = &chat.error {
                    shared::foot_problem(ui, error);
                }
                true
            },
        );
        self.apply(ui.ctx(), client, original.id, pressed);
        keeps_editor
    }

    /// The line stands above the terminal in this frame.
    pub fn says_above(&mut self, above: Above) {
        self.above = above;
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
                // The number of a picture can mean another one now.
                if matches!(self.choosing.place(), Some(Wants::Copy { .. })) {
                    self.choosing = Choosing::default();
                }
            }
        }
        self.steady = (!terminal && !client.knows_agent_states())
            .then(|| self.steady.take().unwrap_or_default());
        self.reads.terminal(terminal);
        let line = Line {
            ctx,
            endpoint: client.endpoint(),
            session: session.id,
        };
        self.collect(line, client);
        self.chosen(line, client);
        if let Some(snapshot) = self.reads.poll(ctx, self.post.version()) {
            self.snapshot(snapshot);
        }
        self.figures.follow(session, self.view.as_ref());
    }

    /// Takes what someone chose in a dialog that they opened from here. The
    /// conversation doesn't have to be on the screen for it.
    fn chosen(&mut self, line: Line<'_>, client: &Client) {
        let later = match self.choosing.place() {
            // The person decides first which words stay.
            Some(Wants::Reply) => self.draft.conflict,
            // What is on its way goes as it is.
            #[cfg(windows)]
            Some(Wants::Original) => self.console.sending,
            Some(Wants::Copy { .. }) | None => false,
        };
        if later {
            return;
        }
        let Some(answer) = self.choosing.take() else {
            return;
        };
        let mut paths = answer.paths.into_iter();
        match answer.place {
            Wants::Reply => {
                for file in paths.take(reply::PICTURES) {
                    self.order(line, client, Order::Attach(Picture::File(file)));
                }
            }
            #[cfg(windows)]
            Wants::Original => self.console.attach(paths, reply::PICTURES),
            Wants::Copy { session, image } => {
                if let Some(destination) = paths.next() {
                    let copy = Action::SaveCopiedImage {
                        session,
                        image,
                        destination,
                    };
                    self.order(line, client, Order::Act(Box::new(copy)));
                }
            }
        }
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
                self.sending.retain(|sending| !sending.taken);
                // Its pictures left the box with it.
                if self.sending.iter().any(|sending| !sending.answer) {
                    view.draft.images.clear();
                }
                // While an order is open, the box is newer than this.
                if (self.view.is_none() || self.post.version() != view.draft.version)
                    && !self.draft.conflict
                    && !self.post.open()
                {
                    self.draft.text.clone_from(&view.draft.text);
                    self.draft.quote.clone_from(&view.draft.quote);
                    self.post.follow(view.draft.version);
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

    pub fn show(&mut self, ui: &mut Ui, client: &mut Client, original: &Session) {
        self.poll_screenshot(ui, client, original.id);
        self.poll_opening();
        let late = self.began.take();
        self.began = Some(late.clone().unwrap_or_else(|| self.draft.words()));
        let pressed = lend::part(
            self,
            |chat| &mut chat.view,
            |chat, view| {
                let view = view.as_ref()?;
                if chat.archived_start && view.disconnected {
                    // Only the display changes. Restore can use the same snapshot.
                    let mut history = view.clone();
                    history.can_resume = false;
                    history.queued.clear();
                    history.queue = Default::default();
                    history.notice = Some("Restore this session to continue.".into());
                    return Some(chat.draw(ui, client, original, &history));
                }
                Some(chat.draw(ui, client, original, view))
            },
        );
        self.began = None;
        let Some(mut pressed) = pressed else {
            match &self.error {
                Some(error) => shared::foot_problem(ui, error),
                None => shared::foot_note(ui, "Reading the conversation…"),
            }
            return;
        };
        let unsaved = late.is_some_and(|before| before != self.draft.words());
        pressed.changed |= unsaved && !self.draft.conflict;
        self.apply(ui.ctx(), client, original.id, pressed);
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        original: &Session,
        view: &Chat,
    ) -> Pressed {
        let mut pressed = Pressed::default();
        let id = ui.id().with(("session-chat", original.id));
        let reveal = self.requests.reveal(&view.pending);
        if reveal == Reveal::Expired && !view.disconnected {
            self.error = Some("That request is no longer pending.".into());
        }
        let writes = !original.elsewhere() && self.writes(view, false);
        self.outside(ui, client, original, view.can_resume);
        let known = view.can_resume || view.notice.is_some() || original.outside.is_some();
        if view.disconnected && !known {
            notes::line(ui, Tone::Quiet, "Disconnected", notes::NONE);
        }
        self.figures.show(ui);
        shared::chat_band(ui);
        // The next frame knows the height.
        let estimate = 60. + if self.draft.quote.is_some() { 50. } else { 0. };
        let continues = view.can_resume && original.outside.is_none();
        let dock = ReplyDock::new(ui, id, estimate + if continues { 40. } else { 0. });
        let history = self.history.as_ref();
        let sending = sending::unseen(&self.sending, view);
        let thread = Thread {
            sending: &sending,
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
        let opens = thread.show(ui, id, &dock, &mut pressed, &mut self.pictures);
        self.pictures.finish(ui.ctx(), id);
        self.open_terminal |= opens;
        dock.show(ui, |ui| {
            let mut dock = reply::Dock {
                panel: self,
                original,
                view,
                task: false,
                writes,
                pressed: &mut pressed,
            };
            dock.show(ui, client, id, reveal)
        });
        pressed
    }

    pub(crate) fn original_ready(&self) -> bool {
        #[cfg(windows)]
        return self.console.ready();
        #[cfg(not(windows))]
        false
    }

    /// The line about a conversation that Togle does not run.
    fn outside(&mut self, ui: &mut Ui, client: &Client, original: &Session, continues: bool) {
        if original.elsewhere() && self.original_ready() {
            return;
        }
        #[cfg(windows)]
        if original.elsewhere() {
            self.console.retry(ui);
        }
        #[cfg(windows)]
        if original.elsewhere() && self.console.released {
            let open = [(view::Look::Text, "Open original terminal", ())];
            let words = "The original terminal has this session.";
            if notes::line(ui, Tone::Quiet, words, open).is_some() {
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
        let mut vacancy = self
            .banner(client, original, self.continues(original))
            .vacancy();
        if self.archived_start {
            vacancy.text = "Restore this session to continue.".into();
        } else if !vacancy.busy
            && vacancy.problem.is_none()
            && original.outside.is_none()
            && let Some(view) = self.view.as_ref().filter(|v| v.disconnected)
            && let Some(notice) = view.notice.as_deref()
            && matches!(
                notice,
                togle_session::CODEX_VERIFIED | togle_session::CODEX_REVIEW
            )
        {
            vacancy.text = notice.to_owned();
        }
        vacancy
    }

    /// Whether the agent can go on with this conversation.
    pub fn continues(&self, original: &Session) -> bool {
        let view = self.view.as_ref();
        !self.archived_start && view.map_or(original.can_resume, |view| view.can_resume)
    }

    /// Opens the agent of a saved conversation again.
    pub fn resume(&mut self, ctx: &egui::Context, client: &Client, original: &Session) {
        if !self.archived_start {
            self.open_here(ctx, client, original, false);
        }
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

    /// Its agent is on the way into this window.
    pub fn opens(&self) -> bool {
        self.opening.is_some()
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

    fn apply(&mut self, ctx: &egui::Context, client: &Client, session: u64, pressed: Pressed) {
        let line = Line {
            ctx,
            endpoint: client.endpoint(),
            session,
        };
        if let Some(before) = pressed.earlier {
            self.order(line, client, Order::Earlier(before));
        }
        if let Some((session, picture)) = pressed.copy {
            let image = picture.id;
            let dialog = images::place_of(&picture);
            self.choosing
                .open(ctx, dialog, Wants::Copy { session, image });
        }
        if pressed.keep || pressed.changed {
            self.error = None;
        }
        if pressed.keep {
            self.draft.conflict = false;
            let over = self.view.as_ref().map(|view| view.draft.version);
            self.save(line, client, over);
        } else if pressed.changed {
            self.save(line, client, None);
        }
        if self.draft.conflict && (pressed.keep || pressed.changed) {
            return;
        }
        if !pressed.files.is_empty() && !self.draft.conflict {
            for file in pressed.files {
                self.order(line, client, Order::Attach(Picture::File(file)));
            }
            return;
        }
        if let Some(request) = pressed.request {
            self.request(line, client, request);
        }
    }

    /// Hands something over that does not need the words in the box.
    fn order(&mut self, line: Line<'_>, client: &Client, mut order: Order) {
        while let Err(back) = self.post.push(line, order) {
            self.collect(line, client);
            order = back;
        }
    }

    /// Gives the host the words in the box. `over` is the version of other
    /// words that they replace.
    fn save(&mut self, line: Line<'_>, client: &Client, over: Option<u64>) {
        loop {
            if self.draft.quote.is_some() && !client.supports_chat_quotes() {
                self.error = Some(QUOTE.into());
                self.draft.conflict = true;
                return;
            }
            let order = Order::Save(self.draft.words(), over);
            if self.post.push(line, order).is_ok() {
                return;
            }
            self.collect(line, client);
            if self.draft.conflict {
                return;
            }
        }
    }

    /// Returns the row of a message that is on its way.
    fn request(&mut self, line: Line<'_>, client: &Client, request: Request) -> Option<u64> {
        let order = match request {
            Request::Act(action) => Order::Act(action),
            Request::Edit(message) => Order::Edit(message),
            Request::RemoveImage(image) => Order::RemoveImage(image),
            Request::Send { interrupt } => {
                let words = self.draft.words();
                return self.send(line, client, words.clone(), false, |row| Order::Send {
                    row,
                    words,
                    interrupt,
                });
            }
            Request::Answer(request) => {
                let pending = self.view.as_ref().map_or(&[][..], |view| &view.pending);
                let words = self.draft.words();
                let answers = self.requests.answered_by(pending, request, &words.text)?;
                let action = Box::new(Action::CodexAnswer {
                    session: line.session,
                    request,
                    answers,
                });
                return self.send(line, client, words.clone(), true, |row| Order::Answer {
                    row,
                    words,
                    action,
                });
            }
            Request::Choose(action, text) => {
                let words = Said { text, quote: None };
                let row = self.next_row();
                let view = self.view.as_ref();
                self.sending.push(Sending::new(row, &words, true, view));
                Order::Answer {
                    row,
                    words: Said::default(),
                    action,
                }
            }
        };
        self.order(line, client, order);
        None
    }

    /// The host counts its own messages from one.
    fn next_row(&mut self) -> u64 {
        self.sent += 1;
        1 << 63 | self.sent
    }

    /// The words leave the box and show in the conversation at once.
    fn send(
        &mut self,
        line: Line<'_>,
        client: &Client,
        words: Said,
        answer: bool,
        order: impl FnOnce(u64) -> Order,
    ) -> Option<u64> {
        let row = self.next_row();
        if self.post.push(line, order(row)).is_err() {
            // An earlier message came back in this moment. The person reads
            // both before anything goes out.
            self.requests.refused();
            self.collect(line, client);
            return None;
        }
        let view = self.view.as_mut();
        let sending = Sending::new(row, &words, answer, view.as_deref());
        self.sending.push(sending);
        if let Some(view) = view.filter(|_| !answer) {
            view.draft.images.clear();
        }
        self.draft.put(Said::default());
        self.queue_box = false;
        self.error = None;
        Some(row)
    }

    /// Follows what the host answered since the last frame.
    fn collect(&mut self, line: Line<'_>, client: &Client) {
        if self.post.open() {
            self.requests.hold();
        }
        let mut save = false;
        for event in self.post.take() {
            if !matches!(event, Event::Saved) {
                // What was read before is out of date, also in the lists.
                self.reads.invalidate();
                client.changed();
            }
            match event {
                Event::Saved => {}
                Event::Done => self.error = None,
                Event::Sent(row) => {
                    self.told(&[row], &Handed::Taken);
                    let row = self
                        .sending
                        .iter_mut()
                        .find(|sending| sending.row.id == row);
                    if let Some(sending) = row {
                        sending.taken = true;
                    }
                    self.arrived = true;
                    self.error = None;
                }
                Event::Failed(error) => {
                    self.requests.refused();
                    self.error = Some(error);
                }
                Event::QuestionFailed(id, error) => self.requests.question_failed(id, error),
                Event::Back(back) => save |= self.take_back(back),
                Event::Earlier(before, page) => self.earlier(&before, page),
                Event::Yolo(problem) => self.yolo_problem = problem,
            }
        }
        if save && !self.draft.conflict {
            self.save(line, client, None);
        }
    }

    /// Puts words back into the box, before those that are there now. Returns
    /// whether the host lacks the result.
    fn take_back(&mut self, back: Back) -> bool {
        self.sending
            .retain(|sending| !back.rows.contains(&sending.row.id));
        self.requests.refused();
        let why = back.error.clone().unwrap_or_default();
        self.told(&back.rows, &Handed::Refused(why));
        self.error = back.error;
        self.draft.conflict |= back.conflict;
        if back.words.is_empty() {
            return back.unsaved;
        }
        let newer = self.draft.words();
        let unsaved = back.unsaved || !newer.is_empty();
        self.draft.put(back.words.and(newer));
        // The words need their box while the agent asks something.
        self.queue_box = true;
        // Someone asked for these.
        self.focus_reply |= self.error.is_none();
        unsaved
    }

    fn earlier(&mut self, before: &str, page: Option<ChatPage>) {
        let Some(mut page) = page else {
            self.history_failed = true;
            return;
        };
        self.history_failed = false;
        let loaded = self.history.as_ref().map(|page| &page.messages);
        let shown = self.view.as_ref().map(|view| &view.messages);
        let first = loaded.into_iter().chain(shown).flatten().next();
        // The conversation can start somewhere else by now.
        if first.is_none_or(|row| row.id != before) {
            return;
        }
        if let Some(loaded) = self.history.take() {
            page.messages.extend(loaded.messages);
        }
        self.history = Some(page);
    }

    /// F8 takes a picture of the screen for the reply.
    fn poll_screenshot(&mut self, ui: &Ui, client: &Client, session: u64) {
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
            Ok(Some(file)) => {
                let line = Line {
                    ctx: ui.ctx(),
                    endpoint: client.endpoint(),
                    session,
                };
                self.order(line, client, Order::Attach(Picture::Capture(file)));
            }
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

/// What this session waits with when someone reads about YOLO.
#[derive(Debug, Default, PartialEq)]
struct Waiting {
    /// YOLO approves these at once.
    included: Vec<command::Included>,
    /// The same ones for the host.
    seen: Vec<SeenRequest>,
    /// YOLO leaves another one to a person.
    person: bool,
}

fn waiting(master: &Session, view: &Chat) -> Waiting {
    let mut waiting = Waiting::default();
    let session = master.folder.display().to_string();
    for request in &view.pending {
        let Prompt::Command {
            command,
            folder,
            details,
            ..
        } = &request.prompt
        else {
            continue;
        };
        if details.here_only {
            waiting.person = true;
            continue;
        }
        let other = in_another_folder(folder, &session).then_some(folder);
        let about = [other, details.note.as_ref(), details.reason.as_ref()];
        waiting.included.push(command::Included {
            request: request.id,
            edits: false,
            command: command.clone(),
            about: about.into_iter().flatten().cloned().collect(),
        });
        waiting.seen.push(SeenRequest {
            request: request.id,
            mark: details.mark.clone(),
        });
    }
    waiting
}

/// What someone reads before the agent of this session stops to ask.
fn yolo_page(master: &Session, waiting: &Waiting) -> command::Yolo {
    let agent = master.cli.as_ref();
    command::Yolo {
        session: master.id,
        place: "This computer".to_owned(),
        title: master
            .label
            .clone()
            .unwrap_or_else(|| "Agent session".to_owned()),
        mark: agent.map(|agent| shared::AgentMark::from(agent.provider)),
        agent: agent.map_or_else(String::new, |agent| {
            format!("{} · {}", agent.provider.label(), agent.name)
        }),
        folder: master.folder.display().to_string(),
        claude: agent.is_some_and(|agent| agent.provider == Provider::Claude),
        pending: waiting.included.clone(),
        decides: waiting.person.then(|| HERE.to_owned()),
        ends: false,
    }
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
