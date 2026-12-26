//! The conversation with Geni: beside a page, over it, and on the phone.
use crate::{
    pages::{
        accounts::{AreaLine, AreaPress, area_line},
        route::warning,
    },
    theme::Palette,
    ui::{GeniMark, Symbol},
    view::{self, *},
};
use egui::{Align, Color32, Id, Painter, Rect, vec2};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};

mod answer;
mod dialogs;
mod overview;
pub use answer::*;
pub use dialogs::*;
pub use overview::*;

/// What someone did in the panel. `A` is what the answers can do.
#[derive(Clone, Debug, PartialEq)]
pub enum GeniAction<A> {
    Settings,
    Close,
    /// Shows the live meeting, or the conversation again.
    Live(bool),
    /// Helps a computer that can't answer.
    Help,
    /// Leaves the open page out of the next question, or takes it in again.
    Context,
    /// Asks whether to clear the conversation in front.
    Clear,
    /// The sessions in which Geni leads other agents, and the conversations
    /// with it.
    Sessions,
    /// Goes back to where the conversation came from.
    Main,
    /// Keeps the conversation in the list of sessions, or takes it out.
    Pin,
    /// Opens the message or the event that the conversation is about.
    Open,
    /// The line above a conversation about the whole Inbox or Calendar.
    Area(AreaPress),
    /// What waits for an answer.
    Decisions,
    /// What runs, and what happened lately.
    Activity,
    /// Asks one of the suggestions, by its place.
    Suggest(usize),
    /// Shows the answer of an earlier turn, by its place.
    Unfold(usize),
    /// Copies the answer of a turn, by its place.
    Copy(usize),
    /// Shows an older conversation, or goes back from it.
    Earlier(bool),
    /// Reads the turns from before the first one.
    Older,
    Tools,
    /// Whether the accounts of the area can be read.
    Sources,
    Talk,
    Send,
    Stop,
    Do(A),
}

/// A part of the panel.
pub type Piece<'a, A> = El<'a, GeniAction<A>>;

/// The room that the panel has.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub width: f32,
    pub height: f32,
    /// The height of the whole window.
    pub window: f32,
    /// The layout of a phone.
    pub narrow: bool,
}

pub struct Geni<'a, A> {
    /// "Geni", or the name that someone gave it.
    pub name: String,
    /// The panel manages the tasks of the page beside it.
    pub manage: bool,
    pub mark: GeniMark,
    pub head: Head,
    pub body: Body<'a, A>,
}

/// What stands below the name.
pub enum Head {
    /// Nothing: there is one conversation and nobody to choose.
    Plain,
    /// Beside a meeting in the desktop app.
    Modes {
        /// The live meeting shows instead of the conversation.
        live: bool,
        /// Someone is in a call now.
        call: bool,
        /// Why there is no live meeting to show.
        without: Option<String>,
    },
    /// On the phone: the computer that answers. Each one has a conversation
    /// of its own. The caller shows the list at the key "computer".
    Computer {
        symbol: Symbol,
        name: String,
        online: bool,
        standing: String,
    },
}

// One is built for each frame and none is kept.
#[allow(clippy::large_enum_variant)]
pub enum Body<'a, A> {
    Talk(Talk<'a, A>),
    Ask(Ask<'a, A>),
    Read(Reading<'a, A>),
    /// Something else takes the room, such as the live meeting.
    Own(Piece<'a, A>),
}

/// Something to read or to decide, in place of the conversation.
pub struct Ask<'a, A> {
    pub title: String,
    pub words: Vec<String>,
    /// What changed since it came up.
    pub warning: Option<String>,
    /// Anything else above the buttons.
    pub own: Option<Piece<'a, A>>,
    pub buttons: Vec<Piece<'a, A>>,
    /// The way on from here, as wide as the page.
    pub wide: Option<Piece<'a, A>>,
}

/// A draft that someone wrote for another connection.
pub struct Unsent<A> {
    /// Its words, once someone asks for them.
    pub text: Option<String>,
    /// Why nobody can go on with it here.
    pub stuck: Option<String>,
    pub review: A,
    pub take: A,
    pub discard: A,
}

/// A computer that can answer.
pub struct Host<A> {
    pub name: String,
    pub server: bool,
    /// What it said about this phone.
    pub detail: String,
    /// Someone can choose it.
    pub ready: bool,
    pub press: A,
}

/// An older conversation that nobody can go on with.
pub struct Reading<'a, A> {
    pub title: String,
    pub note: String,
    pub turns: Vec<Turn<'a, A>>,
}

pub struct Talk<'a, A> {
    /// The lines above the conversation, from the top.
    pub above: Vec<Above>,
    /// What happened with the item lately, the oldest one first.
    pub trail: Vec<String>,
    /// What shows before the first question.
    pub welcome: Welcome,
    /// The button that opens an older conversation, when there is one.
    pub earlier: Option<String>,
    /// The computer has turns from before these.
    pub older: bool,
    pub turns: Vec<Turn<'a, A>>,
    /// Scrolls to the last turn in this frame.
    pub reveal: bool,
    /// What Geni says between the conversation and the box.
    pub notes: Vec<Piece<'a, A>>,
    pub notices: Option<Notices>,
    pub compose: Compose<'a>,
}

/// A line above a conversation that says what it is about.
pub enum Above {
    /// `.area-context`: the conversation about the Inbox or the Calendar.
    Area(AreaLine),
    /// `.thread-context`: the conversation about one message or event.
    Item {
        symbol: Symbol,
        title: String,
        /// "Work · Meeting prep"
        place: String,
        /// The words of the button that opens it, when it is not open.
        open: Option<String>,
        /// None while nobody can keep it.
        pinned: Option<bool>,
        /// The words of the way back: "Main Geni", "Back to Inbox" or the
        /// agent that opened the item.
        back: String,
    },
    /// `.phone-history`: how long the phone keeps what was said.
    History { temporary: bool, words: String },
    /// `.geni-context`: the tasks that the conversation is about.
    Tasks {
        symbol: Symbol,
        words: String,
        /// The panel manages them and can go back to Ask Geni.
        back: bool,
    },
    /// The private checklist of the phone stays out.
    Private,
    /// The session or the task beside the panel, which the next question is
    /// about. None when the question is about everything.
    Context(Option<String>),
}

/// What waits and what happened, in two buttons above the box.
pub struct Notices {
    pub decisions: usize,
    /// One of them was not on the screen yet.
    pub unseen: bool,
}

pub struct Welcome {
    /// It stands above the tasks, a little higher than elsewhere.
    pub tasks: bool,
    pub title: String,
    pub text: String,
    pub suggestions: Vec<Suggestion>,
    /// How many of the suggestions stand below the others, without a box.
    pub extra: usize,
}

pub struct Suggestion {
    pub symbol: Symbol,
    pub words: String,
}

pub struct Turn<'a, A> {
    /// None for something that came without a question.
    pub question: Option<String>,
    pub answer: Answer<'a, A>,
    /// The answer can go into the clipboard.
    pub copy: bool,
}

pub enum Answer<'a, A> {
    /// An earlier answer, behind a button with these words.
    Folded(String),
    Open(Vec<Part<'a, A>>),
}

/// The box that someone writes in.
pub struct Compose<'a> {
    pub id: Id,
    pub draft: &'a mut String,
    /// How many lines the draft has. [`rows`] counts them.
    pub rows: usize,
    pub hint: String,
    pub focused: bool,
    pub lead: Lead,
    /// The button that starts to follow a meeting.
    pub meeting: Option<Meeting>,
    /// The conversation has turns that someone can clear.
    pub clears: bool,
    /// Speaking instead of writing. None without a microphone key.
    pub talk: Option<Speech>,
    pub send: Send,
    /// A quiet line below the box.
    pub note: String,
}

/// What stands at the start of the row below the box.
pub enum Lead {
    Nothing,
    /// The button that shows which tools the agents reach.
    Tools,
    /// The button that shows whether the accounts of the area can be read.
    Sources,
    /// Where the question stays.
    Scope(String),
}

pub struct Meeting {
    /// Why it can't start now.
    pub without: Option<String>,
}

pub struct Speech {
    pub on: bool,
    pub label: String,
    /// It can start now.
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Send {
    /// There is nothing to send, or nobody to send it to.
    Empty,
    Ready,
    /// Geni answers now.
    Stop,
    /// Geni answers and can't be stopped.
    Busy,
}

/// A line between the conversation and the box.
pub struct Notice<A> {
    pub symbol: Symbol,
    pub ink: Color32,
    pub words: String,
    /// What helps, with the words of the button.
    pub press: Option<(String, A)>,
    /// Takes the line away.
    pub close: Option<A>,
}

/// The size of the words in the box.
const WRITING: f32 = 14.;
/// The height of one line there.
const LINE: f32 = 20.72;
/// The box grows up to this many lines.
const LINES: usize = 7;

/// How many lines a draft takes in a panel of this width.
pub fn rows(ui: &egui::Ui, draft: &str, width: f32) -> usize {
    let kind = Type {
        size: WRITING,
        ..Default::default()
    };
    // The box, its border and its padding.
    let room = (width - 2. * (14. + 1. + 9. + 5.)).max(1.);
    typed_rows(ui.ctx(), &kind, draft, room)
}

/// The handle on the line between a page and the panel beside it.
pub fn grip(painter: &Painter, panel: Rect, color: Color32) {
    let at = panel.left_center() + vec2(0.5, 0.);
    let bar = Rect::from_center_size(at, vec2(3., 46.));
    painter.rect_filled(snap(bar, painter.pixels_per_point()), 1.5, color);
}

pub fn geni<'a, A: 'a>(p: &'static Palette, page: Geni<'a, A>, room: Room) -> Piece<'a, A> {
    let head = match page.head {
        Head::Plain => None,
        Head::Modes {
            live,
            call,
            without,
        } => Some(modes(p, live, call, without, room)),
        Head::Computer {
            symbol,
            name,
            online,
            standing,
        } => Some(computer(p, symbol, name, online, standing)),
    };
    let title = match page.manage {
        true => "Manage Tasks".to_owned(),
        false => format!("Ask {}", page.name),
    };
    let shell = top(p, title, page.mark, page.manage, room).maybe(head);
    match page.body {
        Body::Talk(talk) => shell.kids(conversation(p, talk, &page.name, room)),
        Body::Ask(one) => shell.kid(ask(p, one)),
        Body::Read(old) => shell.kids(reading(p, old, &page.name, room)),
        Body::Own(own) => shell.kid(own),
    }
}

fn top<'a, A: 'a>(
    p: &'static Palette,
    title: String,
    mark: GeniMark,
    manage: bool,
    room: Room,
) -> Piece<'a, A> {
    let (pad, tall) = if room.narrow {
        ((9., 13.), 53.)
    } else {
        ((13., 15.), 61.)
    };
    let button = |symbol, size, label: &str| btn_icon(p, Look::Plain, symbol, size, label);
    // The name of the tasks' panel needs the room in a narrow one.
    let short = manage && room.width <= 364.;
    let sessions = match short {
        true => btn_icon(p, Look::Plain, Symbol::History, 16., "Geni sessions"),
        false => press(p)
            .gap(6.)
            .min_h(34.)
            .pad((5., 9.))
            .radius(9.)
            .px(12.5)
            .nowrap()
            .no_shrink()
            .border(1., p.line)
            .hover(|skin| {
                skin.fill(p.tint).ink(p.accent);
            })
            .kids([icon(Symbol::History, 16.), text("Sessions")])
            .label("Geni sessions")
            .tip("Geni sessions"),
    };
    col().fill(p.list).kid(
        row()
            .gap(4.)
            .pad(pad)
            .min_h(tall)
            .no_shrink()
            .border_b(1., p.line)
            .kids([
                geni_mark(mark, 28.),
                h2(p, title)
                    .px(if short { 17. } else { 19. })
                    .ellipsis()
                    .grow()
                    .ml(4.),
                sessions.on(GeniAction::Sessions),
                button(Symbol::Settings, 16., "Geni settings").on(GeniAction::Settings),
                button(Symbol::SmallX, 19., "Close Ask Geni").on(GeniAction::Close),
            ]),
    )
}

/// `.geni-modes`.
fn modes<'a, A: 'a>(
    p: &'static Palette,
    live: bool,
    call: bool,
    without: Option<String>,
    room: Room,
) -> Piece<'a, A> {
    let small = room.width <= 335.;
    let tab = |on: bool, symbol, words: &str| {
        press(p)
            .stretch()
            .h(if room.height <= 530. { 24. } else { 32. })
            .min_h(29.)
            .gap(6.)
            .pad((6., 5.))
            .px(if small { 12. } else { 12.5 })
            .nowrap()
            .ink(p.muted)
            .kid_if(!small, || icon(symbol, 16.))
            .kid(text(words))
            .when(on, |el| {
                el.fill(p.tint)
                    .ink(p.accent)
                    .shadow(0., 1., 2., 0., veil(Color32::BLACK, 0x22))
                    .hover(|_| {})
            })
            .label(words)
            .selected(on)
    };
    let meeting = tab(live, Symbol::Mic, "Live meeting")
        .kid_if(call, || dot(p.ok).shadow(0., 0., 0., 3., p.ok_bg))
        .on(GeniAction::Live(true));
    let meeting = match without {
        Some(why) => meeting.disabled(true).tip(why),
        None => meeting,
    };
    let pad = if room.height <= 670. { 5. } else { 10. };
    block()
        .pad((pad, 15.))
        .no_shrink()
        .border_b(1., p.line)
        .kid(
            flex()
                .pad(3.)
                .gap(2.)
                .radius(10.)
                .fill(p.rail)
                .border(1., p.line)
                .kids([
                    tab(!live, Symbol::GeniSpark, "Normal").on(GeniAction::Live(false)),
                    meeting,
                ]),
        )
}

/// `.geni-computer`.
fn computer<'a, A>(
    p: &'static Palette,
    symbol: Symbol,
    name: String,
    online: bool,
    standing: String,
) -> Piece<'a, A> {
    row()
        .gap(6.)
        .pad((10., 14.))
        .no_shrink()
        .border_b(1., p.line)
        .kids([
            choice(p, "Geni computer", name, Some(symbol), false)
                .h(34.)
                .min_h(35.)
                .max_w_part(0.63)
                .fill(p.paper)
                .pad((5., 10.))
                .sense(egui::Sense::click())
                .id("computer"),
            space(),
            dot(if online { p.ok } else { p.faint }),
            small(p, standing),
        ])
}

/// `.live-body`.
fn ask<'a, A>(p: &'static Palette, page: Ask<'a, A>) -> Piece<'a, A> {
    asked(p, page).id("ask").grow().scroll().pad(18.).px(13.5)
}

/// What someone reads or decides, also below something else.
pub fn asked<'a, A>(p: &'static Palette, page: Ask<'a, A>) -> Piece<'a, A> {
    col()
        .gap(15.)
        .kid(h3(p, page.title))
        .kids(page.words.into_iter().map(para))
        .maybe(page.warning.map(|words| warning(p, words)))
        .maybe(page.own)
        .maybe(page.wide)
        .kid_if(!page.buttons.is_empty(), || row().wrap().kids(page.buttons))
}

/// Nobody sees the words of the draft before someone asks for them, and
/// nothing here sends it.
pub fn unsent<'a, A>(p: &'static Palette, draft: Unsent<A>) -> Ask<'a, A> {
    let button = |look, words: &str, press| btn(p, look, words).on(GeniAction::Do(press));
    let stuck = draft.stuck.filter(|_| draft.text.is_some());
    let first = match draft.text {
        None => button(Look::Soft, "Review draft", draft.review),
        Some(_) => button(Look::Soft, "Use draft here", draft.take).disabled(stuck.is_some()),
    };
    let quote = draft.text.map(|text| {
        view::text(text)
            .border_l(2., p.accent_line)
            .pad((5., 12.))
            .selectable()
    });
    Ask {
        title: "Unsent draft".to_owned(),
        words: vec![
            "Your connection or access changed. Your draft is still on this device.".to_owned(),
        ],
        warning: None,
        own: quote.map(|quote| {
            col()
                .gap(15.)
                .kid(quote)
                .maybe(stuck.map(|words| small(p, words)))
        }),
        buttons: vec![first, button(Look::Text, "Discard draft", draft.discard)],
        wide: None,
    }
}

/// The computers to choose from, as an answer lists what it found.
pub fn hosts<'a, A: 'a>(p: &'static Palette, all: Vec<Host<A>>) -> Piece<'a, A> {
    col().gap(8.).kids(all.into_iter().map(|one| {
        let (symbol, kind) = match one.server {
            true => (Symbol::Server, "VPS"),
            false => (Symbol::Monitor, "Computer"),
        };
        let detail = format!("{kind} · {}", one.detail);
        let label = format!("{}, {detail}", one.name);
        let row = Row {
            mark: Mark::Icon(symbol),
            title: one.name,
            strong: true,
            detail,
            end: End::Arrow(14.),
            press: one.press,
        };
        answer::result(p, row).label(label).disabled(!one.ready)
    }))
}

fn conversation<'a, A: 'a>(
    p: &'static Palette,
    talk: Talk<'a, A>,
    name: &str,
    room: Room,
) -> Vec<Piece<'a, A>> {
    // A card with a form needs the room, so the rest moves closer.
    let form = talk.turns.last().is_some_and(Turn::is_form);
    let chat = block().id("chat").grow().scroll();
    let chat = if talk.turns.is_empty() {
        chat.pad((18., 18., 23., 18.))
            .kid_if(!talk.trail.is_empty(), || trail(p, talk.trail))
            .kid(welcome(p, talk.welcome, talk.earlier, room))
    } else {
        // The space below the last turn scrolls with it.
        let chat = chat.pad(if form {
            (12., 18., 14., 18.)
        } else {
            (18., 18., 45., 18.)
        });
        let last = talk.turns.len() - 1;
        let reveal = talk.reveal;
        let turns = talk.turns.into_iter().enumerate().map(|(index, one)| {
            let current = index == last;
            turn(p, one, index, current, name, form, room)
                .id(("turn", index))
                .when(current && reveal, |el| {
                    // The question stays a little below the edge.
                    let mark = block().at(Some(-12.), None, None, Some(0.)).square(1.);
                    el.kid(mark.reveal(Some(Align::TOP)))
                })
        });
        chat.maybe(talk.earlier.map(|words| {
            let open = btn(p, Look::Quiet, words).on(GeniAction::Earlier(true));
            row().ml(-7.).mb(16.).kid(open)
        }))
        .kid_if(!talk.trail.is_empty(), || trail(p, talk.trail))
        .kid_if(talk.older, || {
            view::earlier(p, "messages", false, room.narrow, GeniAction::Older).mb(16.)
        })
        .kids(turns)
    };
    // A window that is not tall keeps the room for the conversation.
    let above = talk.above.into_iter();
    let above = above.filter(|one| {
        let always = matches!(
            one,
            Above::Area(_) | Above::Item { .. } | Above::History { .. }
        );
        room.window > 500. || always
    });
    let mut parts: Vec<_> = above.map(|one| line_above(p, one, room)).collect();
    parts.push(chat);
    parts.extend(talk.notes);
    parts.push(compose(p, talk.compose, talk.notices, form, room));
    parts
}

/// What someone can ask a computer first, from the phone. A suggestion is
/// [`GeniAction::Suggest`] with its place in this list.
pub const PHONE_SUGGESTIONS: [(Symbol, &str); 4] = [
    (Symbol::Inbox, "What needs my attention?"),
    (Symbol::Calendar2, "Prepare my next meeting"),
    (Symbol::Branch, "Plan a goal"),
    (Symbol::Sun, "Set up a morning briefing"),
];

/// What an empty chat on the phone says.
pub fn phone_welcome() -> Welcome {
    let suggestions = PHONE_SUGGESTIONS.into_iter();
    let suggestions = suggestions.map(|(symbol, words)| Suggestion {
        symbol,
        words: words.to_owned(),
    });
    Welcome {
        tasks: false,
        title: "How can I help?".to_owned(),
        text: "Tell me what you need. Add a time to schedule it.".to_owned(),
        suggestions: suggestions.collect(),
        extra: 1,
    }
}

fn line_above<'a, A>(p: &'static Palette, line: Above, room: Room) -> Piece<'a, A> {
    let link = |words: String, symbol| {
        press(p)
            .gap(4.)
            .pad((4., 0.))
            .px(12.)
            .ink(p.accent)
            .nowrap()
            .no_shrink()
            .kids([icon(symbol, 14.), text(words)])
    };
    // `.geni-context`
    let context = |symbol| {
        row()
            .gap(7.)
            .pad((if room.narrow { 8. } else { 11. }, 18.))
            .no_shrink()
            .px(12.)
            .ink(p.muted)
            .border_b(1., p.hair)
            .kid(icon(symbol, 14.))
    };
    let toggle = |words: &str, action| {
        press(p)
            .ink(p.accent)
            .pad(4.)
            .nowrap()
            .no_shrink()
            .kid(text(words))
            .on(action)
    };
    match line {
        Above::Area(line) => area_line(p, &line, GeniAction::Area),
        Above::Item {
            symbol,
            title,
            place,
            open,
            pinned,
            back,
        } => {
            let open = open.map(|words| {
                btn_icon(p, Look::Quiet, Symbol::ArrowNe, 16., words)
                    .ink(p.accent)
                    .on(GeniAction::Open)
            });
            let pin = pinned.map(|on| {
                let words = if on {
                    "Unpin conversation"
                } else {
                    "Pin conversation"
                };
                btn_icon(p, Look::Quiet, Symbol::Pin, 16., words)
                    .selected(on)
                    .when(on, |el| el.ink(p.accent).fill(p.tint2))
                    .on(GeniAction::Pin)
            });
            col()
                .pad((4., 17., 8., 17.))
                .no_shrink()
                .fill(veil(p.tint, 102))
                .border_b(1., p.line)
                .kid(
                    row()
                        .ink(p.muted)
                        .kids([
                            icon(symbol, 15.),
                            text(title).font(13., 610).ink(p.ink).ellipsis().grow(),
                        ])
                        .maybe(open)
                        .maybe(pin),
                )
                .kid(row().kids([
                    small(p, place).grow(),
                    link(back, Symbol::Back).on(GeniAction::Main),
                ]))
        }
        Above::History { temporary, words } => {
            let symbol = if temporary {
                Symbol::Clock
            } else {
                Symbol::History
            };
            row()
                .gap(7.)
                .align(AlignItems::FLEX_START)
                .pad((7., 14., 8., 14.))
                .no_shrink()
                .ink(p.muted)
                .border_b(1., p.hair)
                .kids([
                    icon(symbol, 14.).mt(2.),
                    text(words).font(12., 440).line(1.45).min_w(0.).grow(),
                ])
        }
        Above::Tasks {
            symbol,
            words,
            back,
        } => context(symbol)
            .kid(text(words).ellipsis().min_w(0.).grow())
            .kid_if(back, || toggle("Back to Ask Geni", GeniAction::Main)),
        Above::Private => context(Symbol::Lock).kid(
            text("Private checklist excluded. Use Send to computer to share a copy.")
                .min_w(0.)
                .grow(),
        ),
        Above::Context(title) => {
            let local = title.is_some();
            let words = if local {
                "Remove context"
            } else {
                "Use current view"
            };
            let symbol = if local { Symbol::Link } else { Symbol::Globe };
            context(symbol).kids([
                text(title.unwrap_or_else(|| "My workspace".to_owned())).ellipsis(),
                space(),
                toggle(words, GeniAction::Context),
            ])
        }
    }
}

/// `.thread-trail`.
fn trail<'a, A>(p: &'static Palette, rows: Vec<String>) -> Piece<'a, A> {
    let rows = rows.into_iter().map(|words| {
        row()
            .gap(6.)
            .kids([icon(Symbol::CheckCircle, 13.).ink(p.ok), small(p, words)])
    });
    col().gap(5.).mb(12.).kids(rows)
}

/// `.notice-links`.
fn notices<'a, A>(p: &'static Palette, page: Notices) -> Piece<'a, A> {
    let link = |symbol, words: &str| {
        press(p)
            .gap(6.)
            .min_h(27.)
            .px(12.)
            .ink(p.muted)
            .hover(|skin| {
                skin.ink(p.accent);
            })
            .kids([icon(symbol, 14.), text(words)])
            .label(words)
    };
    let count = text(page.decisions.to_string())
        .font(11., 610)
        .min_w(19.)
        .pad((1., 4.))
        .radius(6.)
        .fill(p.hair)
        .when(page.unseen, |el| el.ink(p.accent));
    row().gap(13.).m((0., 0., 5., 3.)).kids([
        link(Symbol::Bell, "Decisions")
            .kid_if(page.decisions > 0, || count)
            .on(GeniAction::Decisions),
        link(Symbol::History, "Activity").on(GeniAction::Activity),
    ])
}

/// An older conversation below a line that leads back.
fn reading<'a, A: 'a>(
    p: &'static Palette,
    page: Reading<'a, A>,
    name: &str,
    room: Room,
) -> Vec<Piece<'a, A>> {
    let bar = row()
        .gap(7.)
        .pad((if room.narrow { 8. } else { 11. }, 18.))
        .no_shrink()
        .px(12.)
        .ink(p.muted)
        .border_b(1., p.hair)
        .kids([
            icon(Symbol::History, 14.),
            text(page.title).ellipsis(),
            space(),
            press(p)
                .ink(p.accent)
                .pad(4.)
                .nowrap()
                .no_shrink()
                .kid(text("Back to chat"))
                .on(GeniAction::Earlier(false)),
        ]);
    let turns = page.turns.into_iter().enumerate();
    let turns = turns.map(|(index, one)| turn(p, one, index, false, name, false, room));
    let chat = block()
        .id("earlier")
        .grow()
        .scroll()
        .pad((18., 18., 23., 18.))
        .kid(small(p, page.note).mb(12.))
        .kids(turns);
    vec![bar, chat]
}

/// A line that says something about Geni itself.
pub fn notice<'a, A>(p: &'static Palette, one: Notice<A>) -> Piece<'a, A> {
    let press = one.press.map(|(words, act)| {
        press(p)
            .ink(p.accent)
            .pad(4.)
            .nowrap()
            .no_shrink()
            .kid(text(words))
            .on(GeniAction::Do(act))
    });
    let close = one.close.map(|act| {
        btn_icon(p, Look::Quiet, Symbol::SmallX, 14., "Dismiss")
            .w(24.)
            .min_h(24.)
            .m((-3., -6., -3., 0.))
            .on(GeniAction::Do(act))
    });
    row()
        .gap(7.)
        .pad((8., 18.))
        .no_shrink()
        .px(12.)
        .line(1.5)
        .ink(one.ink)
        .border_t(1., p.hair)
        .kids([icon(one.symbol, 14.), text(one.words).min_w(0.).grow()])
        .maybe(press)
        .maybe(close)
}

/// `.g-welcome`: what shows before the first question.
fn welcome<'a, A>(
    p: &'static Palette,
    page: Welcome,
    earlier: Option<String>,
    room: Room,
) -> Piece<'a, A> {
    let tight = room.window <= 810.;
    let above = match () {
        () if room.narrow => 16.,
        () if tight => 0.,
        () if page.tasks => 12.,
        () => clamp(10., 0.04 * room.window, 45.),
    };
    let size = if room.width <= 350. { 12. } else { 13. };
    let more = page.suggestions.len().saturating_sub(page.extra);
    let quiet = |symbol, words: String| {
        press(p)
            .wide()
            .justify(JustifyContent::START)
            .pad((10., 13.))
            .gap(10.)
            .ink(p.muted)
            .kids([icon(symbol, 16.), text(words)])
    };
    let mut options = Vec::new();
    let mut extra = Vec::new();
    for (index, one) in page.suggestions.into_iter().enumerate() {
        let action = GeniAction::Suggest(index);
        if index < more {
            options.push(suggestion(p, one, size, tight).on(action));
        } else {
            extra.push(quiet(one.symbol, one.words).on(action));
        }
    }
    let open = GeniAction::Earlier(true);
    extra.extend(earlier.map(|words| quiet(Symbol::History, words).on(open)));
    block()
        .pad((above, 0., 0., 0.))
        .px(13.)
        .line(1.55)
        .ink(p.muted)
        .text_align(Align::Center)
        .kid(h2(p, page.title).m((if tight { 0. } else { 8. }, 0., 8.)))
        .kid(
            para(page.text)
                .max_w(255.)
                .centered()
                .mb(if tight { 12. } else { 18. }),
        )
        .kids(options)
        .kid_if(!extra.is_empty(), || {
            block().pad((9., 0., 0., 0.)).kids(extra)
        })
}

/// `.g-option`.
fn suggestion<'a, A>(p: &'static Palette, one: Suggestion, size: f32, tight: bool) -> Piece<'a, A> {
    press(p)
        .wide()
        .justify(JustifyContent::START)
        .text_align(Align::Min)
        .pad((if tight { 9. } else { 11. }, 12.))
        .gap(11.)
        .mb(if tight { 7. } else { 9. })
        .px(size)
        .radius(11.)
        .fill(p.paper)
        .border(1., p.line)
        .hover(|skin| {
            skin.fill(p.tint).edge(p.accent_line).ink(p.ink);
        })
        .kids([
            icon(one.symbol, 17.).ink(p.accent),
            text(one.words).min_w(0.),
            space(),
            icon(Symbol::ArrowNe, 14.).ink(p.muted),
        ])
}

impl<A> Turn<'_, A> {
    fn is_form(&self) -> bool {
        let form = |part: &Part<'_, A>| matches!(part, Part::Form(_));
        matches!(&self.answer, Answer::Open(parts) if parts.iter().any(form))
    }
}

/// `.g-turn`: a question and what came back.
fn turn<'a, A: 'a>(
    p: &'static Palette,
    one: Turn<'a, A>,
    index: usize,
    current: bool,
    name: &str,
    form: bool,
    room: Room,
) -> Piece<'a, A> {
    // A window that is not tall leaves the space to the form.
    let tight = form && current && room.window <= 790.;
    let bubble = one.question.map(|words| {
        text(words)
            .align_self(AlignSelf::END)
            .max_w_part(0.87)
            .px(13.5)
            .line(1.62)
            .pad((if tight { 6. } else { 11. }, 15.))
            .radius(14.)
            .fill(p.tint2)
            .ink(p.ink)
    });
    let answer = match one.answer {
        Answer::Folded(words) => press(p)
            .align_self(AlignSelf::START)
            .px(12.)
            .ink(p.muted)
            .kids([icon(Symbol::History, 14.), text(words)])
            .on(GeniAction::Unfold(index)),
        Answer::Open(parts) => {
            let by = row()
                .gap(6.)
                .font(13., 620)
                .ink(p.accent)
                .mb(if form { 4. } else { 8. })
                .kids([orb(20.), text(name)])
                .kid_if(one.copy, || {
                    btn_icon(p, Look::Quiet, Symbol::Copy, 14., "Copy")
                        .w(24.)
                        .min_h(24.)
                        .m((-2., 0.))
                        .to_end()
                        .on(GeniAction::Copy(index))
                });
            block()
                .px(if room.narrow { 14. } else { 13.5 })
                .line(1.55)
                .ink(p.body)
                .kid_if(!tight, || by)
                .kids(answer::answer(p, parts))
        }
    };
    let below = match (current, form) {
        (true, _) => 0.,
        (_, true) => 2.,
        _ => 22.,
    };
    col()
        .gap(if form { 8. } else { 12. })
        .m((5., 0., below))
        .maybe(bubble)
        .kid(answer)
}

/// `.g-compose`.
fn compose<'a, A: 'a>(
    p: &'static Palette,
    page: Compose<'a>,
    links: Option<Notices>,
    form: bool,
    room: Room,
) -> Piece<'a, A> {
    let edge = if page.focused { p.accent } else { p.border };
    let lines = page.rows.max(2);
    let shown = lines.min(LINES) as f32 * LINE + 10.;
    let words = textarea(p, page.id, page.draft, &page.hint, WRITING)
        .h(lines as f32 * LINE)
        .wide();
    let words = block()
        .id("writing")
        .pad(5.)
        .no_shrink()
        .h(if form && page.rows < 2 { 30. } else { shown })
        .when(lines > LINES, El::scroll)
        .when(form && page.rows < 2, El::clip)
        .kid(words);
    let send = match page.send {
        Send::Empty => btn_send(p, "Send to Geni", false),
        Send::Ready => btn_send(p, "Send to Geni", true).on(GeniAction::Send),
        Send::Stop => {
            btn_icon(p, Look::Stop, Symbol::Stop, 14., "Stop answer").on(GeniAction::Stop)
        }
        Send::Busy => btn_icon(p, Look::Stop, Symbol::Stop, 14., "Stop answer").disabled(true),
    };
    let speech = page.talk.map(|talk| {
        let look = if talk.on { Look::Stop } else { Look::Quiet };
        btn_icon(p, look, Symbol::Mic, 17., talk.label)
            .selected(talk.on)
            .disabled(!talk.ready)
            .on(GeniAction::Talk)
    });
    let bottom = if room.narrow { 10. } else { 12. };
    block()
        .pad((9., 14., bottom, 14.))
        .no_shrink()
        .maybe(links.map(|links| notices(p, links)))
        .kid(
            block()
                .id("box")
                .border(1., edge)
                .radius(15.)
                .pad((7., 9., 9., 9.))
                .fill(p.paper)
                .kid(words)
                .kid(below(p, page.lead, page.meeting, page.clears, speech, send)),
        )
        .kid_if(!page.note.is_empty(), || {
            small(p, page.note)
                .px(10.5)
                .text_align(Align::Center)
                .mt(7.)
        })
}

/// `.g-input .row`: the buttons below the box.
fn below<'a, A: 'a>(
    p: &'static Palette,
    lead: Lead,
    meeting: Option<Meeting>,
    clears: bool,
    speech: Option<Piece<'a, A>>,
    send: Piece<'a, A>,
) -> Piece<'a, A> {
    let quiet = |symbol, words: &str| {
        btn_with(p, Look::Quiet, symbol, words)
            .px(12.)
            .pad((5., 6.))
    };
    let lead = match lead {
        Lead::Nothing => None,
        Lead::Tools => Some(
            quiet(Symbol::Plug, "Tools")
                .label("Review connected tools")
                .on(GeniAction::Tools),
        ),
        Lead::Sources => Some(
            quiet(Symbol::Clock, "Sources")
                .label("Check sources")
                .on(GeniAction::Sources),
        ),
        Lead::Scope(words) => Some(small(p, words)),
    };
    let meeting = meeting.map(|meeting| {
        let button = quiet(Symbol::Mic, "Live meeting").on(GeniAction::Live(true));
        match meeting.without {
            Some(why) => button.disabled(true).tip(why),
            None => button,
        }
    });
    let clear = clears.then(|| {
        btn_icon(p, Look::Quiet, Symbol::Trash, 16., "Clear conversation")
            .min_h(30.)
            .on(GeniAction::Clear)
    });
    row()
        .mt(4.)
        .gap(3.)
        .wrap()
        .maybe(lead)
        .maybe(meeting)
        .kid(space())
        .maybe(clear)
        .maybe(speech)
        .kid(send)
}

/// Geni's mark in a box of this size, also while it rests.
fn geni_mark<'a, A>(mark: GeniMark, size: f32) -> El<'a, A> {
    if matches!(mark, GeniMark::Online { .. }) {
        return orb(size);
    }
    widget(move |ui| mark.paint(ui, ui.max_rect().center(), size * 21. / 32.))
        .square(size)
        .fixed()
}

/// A container whose lines keep the baselines of what stands in them.
fn line<'a, A>() -> El<'a, A> {
    flex().wrap().gap(0.).align(AlignItems::BASELINE)
}
