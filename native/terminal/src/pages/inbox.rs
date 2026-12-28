//! What people wrote to the accounts and what their messages ask for. Someone
//! looks a reply over before it leaves the page. The desktop window and the
//! phone show it from the same data.
use super::{
    recover::{self, Failure, Recovery, Step},
    route::Route,
};
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::{Align, Color32, Id, Key, Modifiers, Rect, Ui, Vec2, vec2};
use taffy::prelude::{AlignItems, AlignSelf, Dimension, JustifyContent};

mod cards;
mod dialogs;
mod list;
mod message;
mod start;
mod words;
pub use cards::{
    Release, ReleaseState, Said, TakeDraft, Times, TimesAction, TimesState, Timing, times,
    waits_for_checks,
};
pub use dialogs::{
    Compose, ComposeAction, Connection, ConnectionAction, Fields as ComposeFields, Review,
    ReviewAction, Sent, Snooze, SnoozeAction, compose, compose_start, connection, review, sent,
    snooze,
};
pub use dialogs::{NewTask, NewTaskAction, new_task, new_task_start};
pub use list::{Filter, Group, List, Mailbox, Nothing, Row, Source};
pub use message::{Card, Drafting, Line, Message, Notice, Reply, Summary, TaskLink};
pub use start::{Connect, Start, StartAccount, StartAction, start};
pub use words::{
    Here, Words, asks_for, comments, copied, copy_review, kind, replies, snooze_times, thing,
    until, valid_address, when,
};

/// What someone did on the page.
#[derive(Clone, Debug, PartialEq)]
pub enum InboxAction {
    /// Opens the search, or closes it and forgets its words.
    Search(bool),
    Compose,
    /// Shows when the sources were checked.
    CheckStatus,
    /// Opens Geni on everything in the Inbox.
    Manage,
    /// Opens Geni's conversation about the message.
    Thread,
    /// One of the accounts, by its place in the list.
    Account(usize),
    Source(usize),
    /// The connected tools that read the accounts.
    Connections,
    Mailbox(Mailbox),
    /// One of the problems above the list, by its place.
    Trouble(usize),
    /// A button of a failed check, with its schedule.
    Recover(Step, Failure),
    /// Opens a message.
    Open(String),
    ShowAll,
    /// Shows the matches that another view of the list holds.
    ShowMatches,
    /// Lets Geni find an agent for the account.
    Find,
    /// Opens the form for one more agent.
    Connect,
    Agents,
    Summarize,
    /// Opens Geni on the phone.
    Geni,
    /// Goes back to the list, where only one of both fits.
    Back,
    /// Asks until when, or brings the message back.
    Snooze,
    /// Makes a task from the message, or opens the one that it has.
    Task,
    /// Takes the message off the list of open ones, or puts it back.
    Handle,
    /// Goes up or down the list.
    Step(isize),
    Details,
    /// Opens the box for a reply.
    Reply,
    /// Closes the empty box.
    Fold,
    Discard,
    /// Takes the draft for a message that is gone.
    CopyDraft,
    /// Lets the agent write the reply, or write it better.
    Draft,
    Review,
    /// Keeps the draft of this window, or takes the one of another device.
    Keep(bool),
    /// Puts the agent's wording into the box, or drops it.
    Suggestion(bool),
    Retry,
    Card(CardAction),
}

/// What someone did with Geni's card in a message.
#[derive(Clone, Debug, PartialEq)]
pub enum CardAction {
    /// Opens the session that a result comes from.
    Proof,
    /// Opens the plan that the result belongs to.
    Plan,
    Timing(Timing),
    /// Waits for the checks, or stops that.
    Watch(bool),
    UseDraft,
    Times(TimesAction),
}

/// Everything that the page shows.
pub struct Inbox {
    /// It has the layout of a phone: the list and a message take turns.
    pub narrow: bool,
    /// It shows on a phone, where Geni has no button of its own.
    pub phone: bool,
    /// The panel of Geni is open.
    pub geni: bool,
    /// The size of the whole window.
    pub window: Vec2,
    /// The message has the room, where only one of both fits.
    pub reading: bool,
    pub list: List,
    pub detail: Detail,
}

pub enum Detail {
    Message(Box<Message>),
    /// A message of which only the summary is shared with this window.
    Summary(Box<Summary>),
    /// Nothing is open. The words of a button follow the text.
    Nothing(Nothing),
}

/// An account with its color.
#[derive(Clone, PartialEq)]
pub struct Account {
    pub name: String,
    pub color: Color32,
}

/// Who wrote something.
#[derive(Clone, PartialEq)]
pub enum Face {
    Person { letters: String, tone: Color32 },
    Service(Symbol),
}

impl Face {
    pub fn of(name: &str) -> Self {
        Self::Person {
            letters: initials(name),
            tone: face_of(name),
        }
    }
}

/// What someone types on the page.
pub struct InboxFields<'a> {
    pub search: &'a mut String,
    pub reply: &'a mut String,
}

type Part<'a> = El<'a, InboxAction>;

/// The sizes that decide how the page looks.
#[derive(Clone, Copy)]
struct Room {
    window: Vec2,
    narrow: bool,
    phone: bool,
    /// There is little room between the sidebar and Geni.
    tight: bool,
    /// The window is low.
    low: bool,
    list: f32,
    /// The width of the message with its scroll bar.
    detail: f32,
}

impl Room {
    fn of(page: &Inbox, width: f32) -> Self {
        let app = page.window.x;
        let cq = app / 100.;
        let narrow = page.narrow;
        let tight = !narrow && width < 863.;
        let list = if narrow {
            width
        } else {
            let list = if tight {
                clamp(254., 29. * cq, 298.)
            } else {
                clamp(276., 23. * cq, 336.)
            };
            list.min(if page.geni { 314. } else { f32::INFINITY })
        };
        Self {
            window: page.window,
            narrow,
            phone: page.phone,
            tight,
            low: page.window.y <= 840.,
            list,
            detail: if narrow { width } else { width - list },
        }
    }
}

/// Which text field has the cursor.
#[derive(Clone, Copy)]
struct Cursor {
    search: bool,
    reply: bool,
}

fn search_id() -> Id {
    Id::new("inbox-search")
}

fn reply_id() -> Id {
    Id::new("inbox-reply")
}

/// Puts the cursor into the box for a reply.
pub fn write_reply(ctx: &egui::Context) {
    ctx.memory_mut(|memory| memory.request_focus(reply_id()));
}

/// Shows the page in this place and returns what someone did on it.
pub fn show_inbox(
    ui: &mut Ui,
    rect: Rect,
    page: &Inbox,
    fields: InboxFields<'_>,
) -> Vec<InboxAction> {
    let p = colors(ui);
    let has = |id: Id| ui.memory(|memory| memory.has_focus(id));
    let cursor = Cursor {
        search: has(search_id()),
        reply: has(reply_id()),
    };
    let blank = fields.reply.trim().is_empty();
    let writing = matches!(&page.detail, Detail::Message(message)
        if message.reply.as_ref().is_some_and(|reply| reply.open));
    let mut keyed = Vec::new();
    let pressed =
        |ui: &mut Ui, key: Key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    if cursor.reply && blank && pressed(ui, Key::Escape) {
        ui.memory_mut(|memory| memory.surrender_focus(reply_id()));
        keyed.push(InboxAction::Fold);
    }
    if cursor.search && pressed(ui, Key::Escape) {
        keyed.push(InboxAction::Search(false));
    }
    let mut seen = show(ui, rect, inbox(p, page, fields, cursor, rect.width()));
    if cursor.reply && !writing {
        seen.actions.push(InboxAction::Reply);
    }
    let room = |key: &str| seen.answer(key).is_some_and(egui::Response::clicked);
    if room("reply-room") {
        write_reply(ui.ctx());
    }
    let list = &page.list;
    let chosen = |filter: &Filter, key: &str| {
        let taken = pick(seen.answer(key), &filter.options, Some(filter.chosen));
        taken.filter(|taken| *taken != filter.chosen)
    };
    let account = chosen(&list.accounts, "inbox-account").map(InboxAction::Account);
    let source = chosen(&list.sources, "inbox-source").map(InboxAction::Source);
    keyed.append(&mut seen.actions);
    keyed.extend(account.into_iter().chain(source));
    keyed
}

/// The list and the message that is open. `width` is the one of the page.
fn inbox<'a>(
    p: &'static Palette,
    page: &'a Inbox,
    fields: InboxFields<'a>,
    cursor: Cursor,
    width: f32,
) -> Part<'a> {
    let room = Room::of(page, width);
    let InboxFields { search, reply } = fields;
    let mut both = flex().align(AlignItems::STRETCH).fill(p.paper);
    if !page.narrow || !page.reading {
        both = both.kid(list::list(p, &page.list, search, cursor, room));
    }
    if !page.narrow || page.reading {
        let detail = col().align(AlignItems::STRETCH).grow().fill(p.paper).clip();
        both = both.kid(match &page.detail {
            Detail::Message(message) => {
                detail.kids(message::message(p, message, reply, cursor, room))
            }
            Detail::Summary(summary) => detail.kids(message::summary(p, summary, room)),
            Detail::Nothing(nothing) => {
                let words = match &page.list.nobody {
                    Some(nobody) => start::connect(p, nobody, room),
                    None => {
                        list::nothing(p, nothing).css(|css| css.flex_basis = Dimension::percent(0.))
                    }
                };
                detail.kid(message::plain_top(p, room)).kid(words)
            }
        });
    }
    both
}

/// `.tabs`: views of one thing, with a line below the one that shows.
fn tabs<'a, V: PartialEq + Clone>(
    p: &'static Palette,
    value: &V,
    options: impl IntoIterator<Item = (V, &'static str)>,
    (height, size): (f32, f32),
    set: impl Fn(V) -> InboxAction,
) -> impl Iterator<Item = Part<'a>> {
    options.into_iter().map(move |(option, words)| {
        let on = option == *value;
        press(p)
            .radius(0.)
            .h(height)
            .font(size, if on { 615 } else { 520 })
            .ink(if on { p.accent } else { p.muted })
            .nowrap()
            .hover(|skin| {
                skin.ink(p.ink);
            })
            .kid(text(words))
            .kid_if(on, || {
                block()
                    .at(None, Some(0.), Some(-1.), Some(0.))
                    .h(2.)
                    .radius(1.)
                    .fill(p.accent)
            })
            .selected(on)
            .on(set(option))
    })
}

/// The face of who wrote something.
fn face<'a, A>(p: &'static Palette, face: &Face, size: f32) -> El<'a, A> {
    match face {
        Face::Person { letters, tone } => avatar(letters, *tone, size),
        Face::Service(symbol) => flex()
            .center()
            .square(size)
            .fixed()
            .radius(size / 2.)
            .fill(p.tint)
            .ink(p.accent)
            .kid(icon(*symbol, size * 0.46)),
    }
}

/// The way to the account of a message, when it has an agent.
type Way = Option<Route>;
