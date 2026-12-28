//! What a person sends or changes in a conversation goes to the host beside
//! the drawing thread, one after the other in its order. The host answers a
//! message only after the agent's input box shows it.
use super::{Action, Quote, Reply};
use crate::parting::Open;
use eframe::egui::Context;
use std::{
    collections::VecDeque,
    io, mem,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};
use tempfile::TempPath;
use togle_native_host::Client;
use togle_native_terminal::lend::lock;
use togle_session::{ChatPage, TurnControl, quote::reply_words};

#[cfg(test)]
mod tests;

/// Without work the thread and its connection to the host end after this
/// time. The host serves a limited number of connections.
const IDLE: Duration = Duration::from_secs(2);
/// After this time the window says that an answer is missing.
const LATE: Duration = Duration::from_secs(10);
const UNCONFIRMED: &str = "The agent did not confirm receipt.";
const AGAIN: &str = "This was not sent. Check the words and send it again.";

/// The text of a reply and what it quotes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Words {
    pub text: String,
    pub quote: Option<Quote>,
}

impl Words {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.quote.is_none()
    }

    /// Both in one reply, with these first. It has room for one quote, so a
    /// second one becomes a part of its words.
    pub fn and(self, later: Self) -> Self {
        if self.is_empty() || later.is_empty() {
            return if self.is_empty() { later } else { self };
        }
        let (quote, later) = match self.quote {
            Some(quote) => {
                let later = reply_words(later.quote.as_ref(), &later.text);
                (Some(quote), later)
            }
            None => (later.quote, later.text),
        };
        let parts = [self.text, later];
        let parts: Vec<_> = parts.into_iter().filter(|text| !text.is_empty()).collect();
        Self {
            text: parts.join("\n\n"),
            quote,
        }
    }
}

/// A picture for the reply.
pub(super) enum Picture {
    File(PathBuf),
    /// Togle made it for this reply.
    Capture(TempPath),
}

impl Picture {
    fn path(&self) -> &Path {
        match self {
            Self::File(path) => path,
            Self::Capture(path) => path,
        }
    }
}

pub(super) enum Order {
    /// Keeps the words in the box for the next window. With the version of
    /// the host's words, they replace those of another window.
    Save(Words, Option<u64>),
    /// Sends the words that the host has just saved.
    Send {
        row: u64,
        words: Words,
        interrupt: bool,
    },
    /// Answers a question of the agent, with these words from the box.
    Answer {
        row: u64,
        words: Words,
        action: Box<Action>,
    },
    /// Puts a queued message back into the box.
    Edit(u64),
    Attach(Picture),
    RemoveImage(u64),
    Act(Box<Action>),
    Yolo(Box<Action>),
    /// Reads the turns before this message.
    Earlier(String),
}

/// What an order needs once the host answered.
enum Asked {
    Save,
    Send(u64, Words),
    Answer(u64, Words),
    Edit,
    /// Nobody reads the picture here. A capture deletes its file when it goes,
    /// so it stays until the host has its copy.
    Attach(#[expect(dead_code)] Picture),
    RemoveImage,
    Act,
    Question(u64),
    Yolo,
    Earlier(String),
}

fn question_card(action: &Action) -> Option<u64> {
    match action {
        Action::CodexAnswer {
            request, answers, ..
        } if matches!(answers.as_slice(), [(id, _)] if togle_session::codex_questions::is_async(id)) => {
            Some(*request)
        }
        _ => None,
    }
}

impl Order {
    fn sends(&self) -> bool {
        matches!(self, Self::Send { .. } | Self::Answer { .. })
    }

    fn split(self, session: u64, version: u64) -> (Action, Asked) {
        match self {
            Self::Save(words, over) => {
                let action = Action::CodexDraft {
                    session,
                    text: words.text,
                    quote: words.quote,
                    version: over.unwrap_or(version),
                };
                (action, Asked::Save)
            }
            Self::Send {
                row,
                words,
                interrupt,
            } => {
                let (text, quote) = (words.text.clone(), words.quote.clone());
                let draft_version = Some(version);
                let action = if interrupt {
                    Action::InterruptAndSend {
                        session,
                        text,
                        quote,
                        draft_version,
                    }
                } else {
                    Action::CodexSend {
                        session,
                        text,
                        quote,
                        draft_version,
                    }
                };
                (action, Asked::Send(row, words))
            }
            Self::Answer { row, words, action } => (*action, Asked::Answer(row, words)),
            Self::Edit(message) => {
                let control = TurnControl::Edit { message };
                (Action::ControlTurn { session, control }, Asked::Edit)
            }
            Self::Attach(picture) => {
                let action = Action::AddCodexImage {
                    session,
                    source: picture.path().to_owned(),
                    version,
                };
                (action, Asked::Attach(picture))
            }
            Self::RemoveImage(image) => {
                let action = Action::RemoveCodexImage {
                    session,
                    image,
                    version,
                };
                (action, Asked::RemoveImage)
            }
            Self::Act(action) => {
                let asked = question_card(&action).map_or(Asked::Act, Asked::Question);
                (*action, asked)
            }
            Self::Yolo(action) => (*action, Asked::Yolo),
            Self::Earlier(before) => {
                let asked = Asked::Earlier(before.clone());
                (Action::EarlierChat { session, before }, asked)
            }
        }
    }
}

/// Words that come back into the box.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Back {
    pub words: Words,
    /// The messages that were not sent.
    pub rows: Vec<u64>,
    /// The host has no copy of all these words.
    pub unsaved: bool,
    pub error: Option<String>,
    /// The host did not take the words in the box. The person decides which
    /// ones stay.
    pub conflict: bool,
}

pub(super) enum Event {
    Saved,
    /// The host took this message.
    Sent(u64),
    /// Something other than the words of the reply changed.
    Done,
    Failed(String),
    QuestionFailed(u64, String),
    Back(Back),
    /// The turns before this message, or none when they could not be read.
    Earlier(String, Option<ChatPage>),
    Yolo(Option<String>),
}

/// The order that the host has now.
struct Out {
    since: Instant,
    sends: bool,
    /// Its words are still here when the thread fails.
    asked: Asked,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Order>,
    out: Option<Out>,
    /// Of the host's copy of the words in the box.
    version: u64,
    events: Vec<Event>,
    /// The thread runs.
    running: bool,
    /// The program waits for these orders when it ends.
    open: Option<Open>,
}

impl State {
    fn busy(&self) -> bool {
        !self.waiting.is_empty() || self.out.is_some()
    }

    /// Words wait here that the window has to put back into the box first.
    fn returns(&self) -> bool {
        self.events
            .iter()
            .any(|event| matches!(event, Event::Back(_)))
    }

    fn answered(&mut self, asked: Asked, reply: io::Result<Reply>) {
        let lost = reply.is_err();
        let refused = |reply, otherwise: &str| match reply {
            Ok(Reply::Error(error)) => error,
            _ => otherwise.to_owned(),
        };
        match (asked, reply) {
            (Asked::Save, Ok(Reply::Draft(saved))) => {
                self.version = saved.version;
                self.events.push(Event::Saved);
            }
            (Asked::Save, reply) => {
                let back = Back {
                    error: Some(refused(reply, "Could not save this draft.")),
                    conflict: true,
                    ..Back::default()
                };
                self.give_back(back, lost);
            }
            (Asked::Send(row, _), Ok(Reply::Queued | Reply::Ok)) => {
                // The host emptied its copy, and that counts as a change.
                self.version += 1;
                self.events.push(Event::Sent(row));
            }
            (Asked::Answer(row, words), Ok(Reply::Queued | Reply::Ok)) => {
                // The host still has the words that were an answer.
                let saves = |order: &Order| matches!(order, Order::Save(..));
                if !words.is_empty() && !self.waiting.iter().any(saves) {
                    let nothing = Order::Save(Words::default(), None);
                    self.waiting.push_front(nothing);
                }
                self.events.push(Event::Sent(row));
            }
            (Asked::Send(row, words) | Asked::Answer(row, words), reply) => {
                let back = Back {
                    words,
                    rows: vec![row],
                    error: Some(refused(reply, UNCONFIRMED)),
                    ..Back::default()
                };
                self.give_back(back, lost);
            }
            (Asked::Edit, Ok(Reply::Draft(saved))) => {
                self.version = saved.version;
                let back = Back {
                    words: Words {
                        text: saved.text,
                        quote: saved.quote,
                    },
                    ..Back::default()
                };
                self.give_back(back, false);
            }
            (Asked::Attach(_) | Asked::RemoveImage, Ok(Reply::Draft(saved))) => {
                self.version = saved.version;
                self.events.push(Event::Done);
            }
            (Asked::Attach(_), reply) => {
                self.waiting
                    .retain(|order| !matches!(order, Order::Attach(_)));
                self.pictures_differ(refused(reply, "Could not attach the image."), lost);
            }
            (Asked::RemoveImage, reply) => {
                self.pictures_differ(refused(reply, UNCONFIRMED), lost);
            }
            (Asked::Yolo, reply) => {
                let problem = match reply {
                    Ok(Reply::Ok) => None,
                    reply => Some(refused(reply, "Check the session before trying again.")),
                };
                self.events.push(Event::Yolo(problem));
                if lost {
                    self.lost();
                }
            }
            (Asked::Earlier(before), Ok(Reply::EarlierChat(page))) => {
                self.events.push(Event::Earlier(before, Some(page)));
            }
            (Asked::Earlier(before), _) => {
                self.events.push(Event::Earlier(before, None));
                if lost {
                    self.lost();
                }
            }
            (Asked::Act | Asked::Question(_), Ok(Reply::Queued | Reply::Ok)) => {
                self.events.push(Event::Done)
            }
            (Asked::Question(id), reply) => {
                let error = refused(reply, UNCONFIRMED);
                self.events.push(Event::QuestionFailed(id, error));
                if lost {
                    self.lost();
                }
            }
            (Asked::Act, Ok(Reply::Draft(saved))) => {
                self.version = saved.version;
                self.events.push(Event::Done);
            }
            (Asked::Edit | Asked::Act, reply) => {
                self.events.push(Event::Failed(refused(reply, UNCONFIRMED)));
                if lost {
                    self.lost();
                }
            }
        }
    }

    /// A message that waits would go out with other pictures than the person
    /// saw, so it comes back.
    fn pictures_differ(&mut self, error: String, lost: bool) {
        self.events.push(Event::Failed(error.clone()));
        if lost || self.waiting.iter().any(Order::sends) {
            let error = Some(error);
            self.give_back(
                Back {
                    error,
                    ..Back::default()
                },
                lost,
            );
        }
    }

    /// The connection is gone. Another host can listen at its place now, so
    /// nothing that waits goes there without the person.
    fn lost(&mut self) {
        self.give_back(Back::default(), true);
    }

    /// Nothing that waits is sent any more. Its words go back into the box,
    /// after those that came before them.
    fn give_back(&mut self, mut back: Back, lost: bool) {
        // What someone wrote after the last message.
        let mut newest = Words::default();
        let mut waiting = VecDeque::new();
        for order in mem::take(&mut self.waiting) {
            match order {
                Order::Save(words, _) => {
                    newest = words;
                    back.unsaved = true;
                }
                Order::Send { row, words, .. } | Order::Answer { row, words, .. } => {
                    back.rows.push(row);
                    back.words = mem::take(&mut back.words).and(words);
                    newest = Words::default();
                }
                Order::Act(action) if lost => self.events.push(match question_card(&action) {
                    Some(id) => Event::QuestionFailed(id, UNCONFIRMED.into()),
                    None => Event::Failed(UNCONFIRMED.into()),
                }),
                Order::Yolo(_) if lost => {
                    let problem = "Check the session before trying again.";
                    self.events.push(Event::Yolo(Some(problem.into())));
                }
                Order::Earlier(before) if lost => self.events.push(Event::Earlier(before, None)),
                Order::Edit(_) | Order::Attach(_) | Order::RemoveImage(_)
                    if lost || back.conflict => {}
                order => waiting.push_back(order),
            }
        }
        self.waiting = waiting;
        if back.error.is_none() && !back.rows.is_empty() {
            back.error = Some(AGAIN.into());
        }
        // The window does the same once it knows. Until then, the host has
        // all of the words for the next window.
        if back.unsaved && !back.conflict && !lost {
            let words = back.words.clone().and(newest);
            self.waiting.push_front(Order::Save(words, None));
        }
        if back != Back::default() {
            self.events.push(Event::Back(back));
        }
    }
}

/// Where the orders of a conversation go.
#[derive(Clone, Copy)]
pub(super) struct Line<'a> {
    pub ctx: &'a Context,
    pub endpoint: &'a Path,
    pub session: u64,
}

#[derive(Default)]
struct Desk {
    state: Mutex<State>,
    changed: Condvar,
}

/// The orders of one conversation. They go on when it closes.
#[derive(Default)]
pub(super) struct Post(Arc<Desk>);

impl Post {
    /// Hands `order` over, unless words came back that belong into the box
    /// before it.
    pub fn push(&self, line: Line<'_>, order: Order) -> Result<(), Order> {
        let mut state = lock(&self.0.state);
        if state.returns() {
            return Err(order);
        }
        match (order, state.waiting.back_mut()) {
            // Only the newest words matter.
            (Order::Save(words, over), Some(Order::Save(last, version))) => {
                *last = words;
                *version = over.or(*version);
            }
            (order, _) => state.waiting.push_back(order),
        }
        state.open.get_or_insert_with(Open::new);
        if !state.running {
            state.running = true;
            let desk = Arc::clone(&self.0);
            let (ctx, session) = (line.ctx.clone(), line.session);
            let endpoint = line.endpoint.to_owned();
            let started = std::thread::Builder::new()
                .name("togle-chat-post".into())
                .spawn(move || {
                    let mut client = None;
                    desk.run(&ctx, session, |action| call(&mut client, &endpoint, action));
                });
            if let Err(error) = started {
                state.running = false;
                if let Some(order) = state.waiting.pop_back() {
                    let version = state.version;
                    let (_, asked) = order.split(line.session, version);
                    state.answered(asked, Err(error));
                }
                if !state.busy() {
                    state.open = None;
                }
            }
        }
        self.0.changed.notify_all();
        Ok(())
    }

    /// What happened since the last look.
    pub fn take(&self) -> Vec<Event> {
        mem::take(&mut lock(&self.0.state).events)
    }

    /// Whether the host still has to answer, or words wait to come back.
    pub fn open(&self) -> bool {
        let state = lock(&self.0.state);
        state.busy() || state.returns()
    }

    /// The version of the words that the host has from this window.
    pub fn version(&self) -> u64 {
        lock(&self.0.state).version
    }

    /// The window shows the host's words of this version now.
    pub fn follow(&self, version: u64) {
        lock(&self.0.state).version = version;
    }

    /// What to say when the host does not answer.
    pub fn late(&self) -> Option<&'static str> {
        let state = lock(&self.0.state);
        let out = state.out.as_ref()?;
        if out.since.elapsed() < LATE {
            return None;
        }
        Some(if out.sends || state.waiting.iter().any(Order::sends) {
            "Togle has no answer yet. Your message goes out only once."
        } else {
            "Togle has no answer yet. Your words stay in this window."
        })
    }
}

impl Desk {
    /// Works until nothing is left to do. `call` asks the host.
    fn run(&self, ctx: &Context, session: u64, call: impl FnMut(Action) -> io::Result<Reply>) {
        let work = AssertUnwindSafe(|| self.work(ctx, session, call));
        if catch_unwind(work).is_err() {
            self.failed(ctx);
        }
    }

    /// The thread failed. Nobody knows whether the host got what was out, the
    /// same as after a lost connection. All words go back into the box, and the
    /// person decides about them. The next order starts another thread.
    fn failed(&self, ctx: &Context) {
        let mut state = lock(&self.state);
        state.running = false;
        match state.out.take() {
            Some(out) => state.answered(out.asked, Err(io::Error::other(UNCONFIRMED))),
            None => state.lost(),
        }
        if !state.busy() {
            state.open = None;
        }
        ctx.request_repaint();
    }

    fn work(&self, ctx: &Context, session: u64, mut call: impl FnMut(Action) -> io::Result<Reply>) {
        let mut state = lock(&self.state);
        loop {
            let Some(order) = state.waiting.pop_front() else {
                let waited = self.changed.wait_timeout(state, IDLE);
                let (next, waited) = waited.unwrap_or_else(PoisonError::into_inner);
                state = next;
                if waited.timed_out() && state.waiting.is_empty() {
                    state.running = false;
                    return;
                }
                continue;
            };
            let sends = order.sends();
            let (action, asked) = order.split(session, state.version);
            state.out = Some(Out {
                since: Instant::now(),
                sends,
                asked,
            });
            drop(state);
            let reply = call(action);
            state = lock(&self.state);
            if let Some(out) = state.out.take() {
                state.answered(out.asked, reply);
            }
            if !state.busy() {
                state.open = None;
            }
            ctx.request_repaint();
        }
    }
}

fn call(client: &mut Option<Client>, endpoint: &Path, action: Action) -> io::Result<Reply> {
    let mut connected = match client.take() {
        Some(client) => client,
        None => Client::connect(endpoint)?,
    };
    // Nothing is asked twice. The person sees what went wrong.
    let reply = connected.call(action);
    if reply.is_ok() {
        *client = Some(connected);
    }
    reply
}
