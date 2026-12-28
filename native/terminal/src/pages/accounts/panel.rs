//! The part of Ask Geni that goes to one account: the list of the accounts'
//! agents, and the direct chat and controls of one of them.
use super::{Area, symbol};
use crate::{
    pages::{
        geni::{Send, at_work, quoted, written},
        recover::{self, Failure, Recovery, Step},
    },
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::{self, *},
};
use egui::{Align, Color32, Id};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};
use togle_session::{InboxRole, Service};

/// What someone pressed in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelAction {
    Back,
    Close,
    /// Talk to the agent at this place of the list.
    Open(usize),
    /// Show the controls of the agent at this place of the list.
    Controls(usize),
    /// The coordinator of the area.
    Coordinator,
    ConnectedTools,
    CheckSources,
    /// Choose another account's agent.
    Switch,
    Tab(Tab),
    /// Asks the suggestion at this place.
    Suggest(usize),
    Send,
    /// Ends the answer that is on its way.
    Stop,
    /// Copies the words of an answer.
    Copy(String),
    /// Ask the question of an earlier turn again, by its place.
    Again(usize),
    /// Open the message or event of a result, by its place.
    Item(usize),
    /// Look at the checks of the source at this place.
    Review(usize),
    CloseReview,
    /// Shows what was said before, or the part before that.
    Earlier,
    /// The agent and tool of the source at this place.
    Connection(usize),
    /// A button of a failed check.
    Recover(Step, Failure),
}

pub type Piece<'a> = El<'a, PanelAction>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Chat,
    Controls,
}

pub struct Panel<'a> {
    pub title: String,
    /// The button that leads back, by its name. None hides it.
    pub back: Option<String>,
    pub body: Body<'a>,
}

// One is built for each frame and drawn at once.
#[allow(clippy::large_enum_variant)]
pub enum Body<'a> {
    Agents(Agents),
    /// The checks of every source of an area.
    Sources(Controls),
    /// The assignment that was open is not there any more.
    Changed,
    Chat {
        identity: Identity,
        tab: Tab,
        content: Content<'a>,
    },
}

// Built for each frame too.
#[allow(clippy::large_enum_variant)]
pub enum Content<'a> {
    Chat(Chat<'a>),
    Controls(Controls),
    /// The agent can't answer. Says why and what helps.
    Unavailable {
        state: String,
        words: String,
        /// The failed checks that keep it away, with their buttons.
        recover: Vec<Recovery>,
    },
}

/// The agents of the area's accounts.
pub struct Agents {
    pub area: Area,
    /// Opened from "Manage": the coordinator comes first and each agent has
    /// its controls.
    pub manage: bool,
    pub rows: Vec<AgentRow>,
    /// Some account is read by more than one agent.
    pub split: bool,
    /// On the computer, and not on a paired phone.
    pub desk: bool,
}

pub struct AgentRow {
    pub mark: AgentMark,
    pub account: String,
    pub sources: String,
    /// "Codex · Studio PC", with what is wrong.
    pub agent: String,
    /// The names of its two buttons.
    pub open: String,
    pub controls: String,
}

/// Who the chat is with.
pub struct Identity {
    pub mark: AgentMark,
    /// "Codex · Studio PC"
    pub name: String,
    pub sources: String,
    pub ready: bool,
}

pub struct Chat<'a> {
    pub warning: Option<String>,
    /// The failed checks of this agent's account, with their buttons.
    pub recover: Vec<Recovery>,
    /// What the agent reported and what people asked it before. None when no
    /// computer keeps that for this agent.
    pub past: Option<Past>,
    pub welcome: Option<Welcome>,
    pub turns: Vec<Turn>,
    /// Scrolls to the last turn in this frame.
    pub reveal: bool,
    pub compose: Compose<'a>,
}

#[derive(Default)]
pub struct Past {
    pub turns: Vec<PastTurn>,
    /// There are some before these.
    pub more: bool,
    pub reading: bool,
    /// Everything was read, and there is nothing.
    pub none: bool,
}

pub struct PastTurn {
    /// A question, or what the agent said.
    pub role: InboxRole,
    pub text: String,
    /// "Update · Yesterday, 9:14 AM"
    pub when: String,
}

pub struct Welcome {
    pub mark: AgentMark,
    pub title: String,
    pub text: String,
    pub suggestions: Vec<(Symbol, String)>,
}

pub struct Turn {
    /// None when the agent says something by itself.
    pub question: Option<String>,
    /// The answer of the last turn. Earlier ones are asked again.
    pub answer: Option<Answer>,
}

pub struct Answer {
    pub mark: AgentMark,
    /// "Codex · Work"
    pub by: String,
    pub parts: Vec<Part>,
    /// What its Copy button takes. Empty words have no button.
    pub copy: String,
}

pub enum Part {
    Title(String),
    Words(String),
    /// A quiet line.
    Small(String),
    /// What the agent wrote, with its lists and headings. The key tells it
    /// from the other answers.
    Prose(Id, String),
    /// Text that someone can use as it is, such as a reply.
    Quote(String),
    /// What the agent does now.
    Working {
        words: String,
        phase: f32,
    },
    Warning(String),
    Choose(String),
    Result(Found),
    /// A free time.
    Slot(String),
    Source(SourceCard),
}

/// Something that a press opens: a message or an event.
pub struct Found {
    pub mark: FoundMark,
    pub title: String,
    pub detail: String,
    /// Its place for [`PanelAction::Item`].
    pub item: usize,
}

pub enum FoundMark {
    Face(String, Color32),
    Time(String),
    Icon(Symbol),
}

/// The end of a result: what a press on it does.
pub enum Tail {
    /// Opens it beside the chat.
    Away,
    /// Goes to it. The size of the arrow.
    Into(f32),
    /// "Schedule here"
    Words(String),
}

/// The controls of the direct chat.
pub struct Controls {
    /// The address of the account, or its name.
    pub account: String,
    /// "work-codex · Studio PC · Connected"
    pub facts: String,
    pub sources: Vec<SourceCard>,
}

/// The checks and the connection of one source.
pub struct SourceCard {
    pub service: Service,
    /// "Email", or "Work · Email".
    pub title: String,
    /// Its place for the presses of the card.
    pub place: usize,
    /// Where its checks change, after "Review checks" on a device that can't
    /// change them.
    pub note: Option<String>,
    /// "Scheduled", "Paused", "Unavailable" or what is next.
    pub state: String,
    /// Why nothing can be read from it. It stands in for the last update.
    pub problem: Option<String>,
    /// "Last update · 9:14 AM · Next Tomorrow at 9:00 AM"
    pub updated: String,
    /// "Review checks" or "Check status", and the name of that button.
    pub review: String,
    pub review_label: String,
    /// The connection can be changed here.
    pub connection: bool,
}

pub struct Compose<'a> {
    pub id: Id,
    pub draft: &'a mut String,
    pub rows: usize,
    pub hint: String,
    pub focused: bool,
    /// "Email · Slack", or how long the chat lasts.
    pub scope: String,
    pub send: Send,
    /// A quiet line below the box.
    pub note: String,
}

pub fn panel<'a>(p: &'static Palette, page: Panel<'a>, narrow: bool) -> Piece<'a> {
    let head = header(p, page.title, page.back, narrow);
    let body = col().fill(p.list).kid(head);
    match page.body {
        Body::Agents(agents) => body.kid(list(p, agents)),
        Body::Sources(controls) => body.kid(controls_tab(p, controls)),
        Body::Changed => body.kid(changed(p)),
        Body::Chat {
            identity,
            tab,
            content,
        } => {
            let body = body.kid(who(p, identity)).kid(tabs(p, tab));
            match content {
                Content::Chat(chat) => body.kids(chat_parts(p, chat, narrow)),
                Content::Controls(controls) => body.kid(controls_tab(p, controls)),
                Content::Unavailable {
                    state,
                    words,
                    recover,
                } => body.kid(unavailable(p, state, words, recover)),
            }
        }
    }
}

fn header<'a>(p: &'static Palette, title: String, back: Option<String>, narrow: bool) -> Piece<'a> {
    let (pad, tall) = if narrow {
        ((9., 13.), 53.)
    } else {
        ((13., 15.), 61.)
    };
    let back =
        back.map(|label| btn_icon(p, Look::Plain, Symbol::Back, 16., label).on(PanelAction::Back));
    row()
        .gap(4.)
        .pad(pad)
        .min_h(tall)
        .no_shrink()
        .border_b(1., p.line)
        .maybe(back)
        .kid(h2(p, title).px(17.).ellipsis().grow().ml(4.))
        .kid(btn_icon(p, Look::Plain, Symbol::SmallX, 16., "Close Ask Geni").on(PanelAction::Close))
}

/// `.library-row`.
fn library_row<'a>(p: &'static Palette) -> Piece<'a> {
    press(p)
        .wide()
        .justify(JustifyContent::START)
        .text_align(Align::Min)
        .gap(11.)
        .pad((15., 6.))
}

/// `.account-choices`: the agents to talk to.
fn list<'a>(p: &'static Palette, page: Agents) -> Piece<'a> {
    let area = page.area.name();
    let mut body = block().id("agents").grow().scroll().pad(17.);
    if page.manage {
        let title = format!("Open {area} Geni");
        let shortcut = library_row(p)
            .radius(11.)
            .fill(p.tint)
            .border(1., p.accent_line)
            .label(title)
            .kids([
                orb(29.),
                block()
                    .grow()
                    .kid(
                        text(format!("{area} Geni"))
                            .font(14., 600)
                            .line(1.3)
                            .ink(p.ink),
                    )
                    .kid(
                        small(p, "Ask across all connected accounts")
                            .weight(440)
                            .mt(3.),
                    ),
                icon(Symbol::Right, 16.).ink(p.muted),
            ])
            .on(PanelAction::Coordinator);
        body = body.kid(shortcut).kid(
            h3(p, "Account agents")
                .font(13., 640)
                .ink(p.muted)
                .m((20., 7., 4.)),
        );
    } else {
        let words = format!(
            "Talk directly to one {area} agent. Your conversation with Geni stays where you left it."
        );
        body = body.kid(para(words).px(13.).line(1.5).ink(p.muted).m((8., 0., 15.)));
    }
    let empty = page.rows.is_empty();
    let manage = page.manage;
    let rows = page.rows.into_iter().enumerate().map(|(place, one)| {
        let open = library_row(p)
            .grow()
            .min_w(0.)
            .label(one.open)
            .kids([
                tool_mark(p, one.mark, 23.),
                block()
                    .grow()
                    .min_w(0.)
                    .kid(text(one.account).font(14., 600).line(1.3).ink(p.ink))
                    .kid(small(p, one.sources).weight(440).mt(3.))
                    .kid(small(p, one.agent).weight(440).mt(3.)),
                icon(Symbol::Right, 16.).ink(p.muted),
            ])
            .on(PanelAction::Open(place));
        let controls = manage.then(|| {
            btn_icon(p, Look::Quiet, Symbol::Sliders, 16., one.controls)
                .on(PanelAction::Controls(place))
        });
        row().gap(4.).border_b(1., p.line).kid(open).maybe(controls)
    });
    body = body.kid(block().kids(rows));
    if page.split {
        body = body.kid(
            para(
                "These tools run on different agents. Choose the one responsible for your source.",
            )
            .px(13.)
            .line(1.5)
            .ink(p.muted)
            .m((8., 0., 15.)),
        );
    }
    if empty {
        body = body.kid(nobody(p, page.desk, page.manage));
    }
    if page.manage {
        let tools = if page.desk {
            "Connected tools"
        } else {
            "Shared tools"
        };
        let button = |symbol, words: &str| {
            btn_with(p, Look::Outline, symbol, words)
                .grow()
                .min_h(34.)
                .px(12.)
                .pad((7., 8.))
        };
        body = body.kid(flex().wrap().gap(8.).pad((16., 0.)).kids([
            button(Symbol::Clock, "Check sources").on(PanelAction::CheckSources),
            button(Symbol::Plug, tools).on(PanelAction::ConnectedTools),
        ]));
    }
    body
}

/// `.library-empty`.
fn nobody<'a>(p: &'static Palette, desk: bool, manage: bool) -> Piece<'a> {
    let words = if desk {
        "Connect an account to open its agent."
    } else {
        "Ask the computer owner to share access to Geni and the account. Summary access does not include direct chat."
    };
    let connect = (!manage && desk)
        .then(|| btn(p, Look::Soft, "Connected tools").on(PanelAction::ConnectedTools));
    col()
        .align(AlignItems::CENTER)
        .gap(10.)
        .m((28., 0., 14.))
        .text_align(Align::Center)
        .kid(icon(Symbol::Lock, 24.).ink(p.accent))
        .kid(text("No agents available").font(14., 610).ink(p.ink))
        .kid(para(words).px(13.).ink(p.muted))
        .maybe(connect)
}

fn changed<'a>(p: &'static Palette) -> Piece<'a> {
    block()
        .grow()
        .pad(17.)
        .alert()
        .kid(h3(p, "Agent access changed"))
        .kid(
            para("Choose the current assignment again. The previous conversation and draft stay with the original connection.")
                .px(13.)
                .line(1.5)
                .ink(p.muted)
                .m((8., 0., 15.)),
        )
        .kid(btn(p, Look::Soft, "Choose agent").on(PanelAction::Switch))
}

/// `.direct-identity`: the agent, and the way to another one.
fn who<'a>(p: &'static Palette, one: Identity) -> Piece<'a> {
    library_row(p)
        .fixed()
        .no_shrink()
        .gap(10.)
        .pad((13., 17.))
        .radius(0.)
        .px(13.)
        .label("Switch account agent")
        .kids([
            tool_mark(p, one.mark, 20.),
            block()
                .grow()
                .min_w(0.)
                .kid(text(one.name).font(13., 610).line(1.3).ink(p.ink))
                .kid(small(p, one.sources).ellipsis().mt(3.)),
            dot(if one.ready { p.ok } else { p.faint }),
            icon(Symbol::Chevron, 14.).ink(p.accent),
        ])
        .on(PanelAction::Switch)
}

/// `.direct-tabs`.
fn tabs<'a>(p: &'static Palette, tab: Tab) -> Piece<'a> {
    let choice = |value: Tab, words: &str, symbol| {
        let on = value == tab;
        press(p)
            .grow()
            .pad((6., 12.))
            .ink(p.muted)
            .px(12.5)
            .min_h(29.)
            .nowrap()
            .kids([icon(symbol, 16.), text(words)])
            .when(on, |el| {
                el.fill(p.strong)
                    .ink(p.ink)
                    .shadow(0., 1., 3., 0., veil(Color32::BLACK, 0x11))
                    .inset(0., 0., 1., veil(Color32::WHITE, 0x05))
            })
            .label(words)
            .selected(on)
            .on(PanelAction::Tab(value))
    };
    // `.seg.fill`: the two choices share the whole width.
    let choices = flex()
        .pad(3.)
        .gap(2.)
        .radius(10.)
        .fill(p.field)
        .border(1., p.line)
        .align(AlignItems::STRETCH)
        .kids([
            choice(Tab::Chat, "Chat", Symbol::GeniSpark),
            choice(Tab::Controls, "Controls", Symbol::Sliders),
        ]);
    block()
        .pad((0., 15., 12.))
        .no_shrink()
        .border_b(1., p.hair)
        .kid(choices)
}

/// The cards of failed checks, with why they have no terminal.
fn failed<'a>(p: &'static Palette, recover: Vec<Recovery>) -> Option<Piece<'a>> {
    if recover.is_empty() {
        return None;
    }
    let why = para(recover::behind(&recover))
        .px(12.)
        .line(1.45)
        .ink(p.muted);
    let cards = recover
        .iter()
        .map(|one| recover::card(p, one, PanelAction::Recover));
    Some(
        col()
            .align(AlignItems::STRETCH)
            .gap(9.)
            .m((0., 0., 12.))
            .kids(cards)
            .kid(why),
    )
}

fn unavailable<'a>(
    p: &'static Palette,
    state: String,
    words: String,
    recover: Vec<Recovery>,
) -> Piece<'a> {
    block()
        .grow()
        .scroll()
        .pad(17.)
        .kid(h3(p, state))
        .kid(para(words).px(13.).line(1.5).ink(p.muted).m((8., 0., 15.)))
        .maybe(failed(p, recover))
        .kid(btn(p, Look::Soft, "Review controls").on(PanelAction::Tab(Tab::Controls)))
}

fn controls_tab<'a>(p: &'static Palette, page: Controls) -> Piece<'a> {
    let cards = page.sources.into_iter().map(|card| source(p, card, 1.48));
    block()
        .id("controls")
        .grow()
        .scroll()
        .pad(17.)
        .kid_if(!page.account.is_empty(), || {
            text(page.account).font(14., 610).line(1.48).ink(p.ink)
        })
        .kid_if(!page.facts.is_empty(), || small(p, page.facts).mt(3.))
        .kid(
            para("Check a source once or review its schedule. Changes apply only to the selected source.")
                .px(13.)
                .line(1.5)
                .ink(p.muted)
                .m((8., 0., 15.)),
        )
        .kid(col().gap(9.).kids(cards))
}

/// `.direct-source`.
/// `line` is the height of the lines around the card.
fn source<'a>(p: &'static Palette, card: SourceCard, line: f32) -> Piece<'a> {
    let place = card.place;
    let head = row().gap(7.).kids([
        icon(symbol(card.service), 17.),
        text(card.title.clone())
            .font(13., 610)
            .line(line)
            .ink(p.ink)
            .grow(),
        small(p, card.state),
    ]);
    let news = match card.problem {
        Some(words) => crate::pages::route::warning(p, words).m(0.),
        None => small(p, card.updated),
    };
    let small_btn = |look, words: &str| btn(p, look, words).px(12.).pad((7., 9.));
    let review = small_btn(Look::Soft, &card.review)
        .label(card.review_label)
        .on(PanelAction::Review(place));
    let connection = card.connection.then(|| {
        small_btn(Look::Text, "Connection")
            .label(format!("Manage {} connection", card.service.label()))
            .on(PanelAction::Connection(place))
    });
    let note = card.note.map(|words| {
        let close = small_btn(Look::Text, "Close").on(PanelAction::CloseReview);
        col()
            .gap(8.)
            .pad((8., 0., 0., 0.))
            .border_t(1., p.hair)
            .kid(small(p, words))
            .kid(row().gap(7.).kid(close))
    });
    col()
        .gap(8.)
        .pad(13.)
        .radius(11.)
        .fill(p.paper)
        .border(1., p.line)
        .px(13.)
        .kid(head)
        .kid(news)
        .kid(row().wrap().gap(7.).kid(review).maybe(connection))
        .maybe(note)
}

fn chat_parts<'a>(p: &'static Palette, page: Chat<'a>, narrow: bool) -> Vec<Piece<'a>> {
    let warning = page
        .warning
        .map(|words| crate::pages::route::warning(p, words).m((0., 0., 12.)));
    let mut chat = block().id("chat").grow().scroll().pad((18., 18., 23., 18.));
    chat = chat
        .maybe(warning)
        .maybe(failed(p, page.recover))
        .maybe(page.past.map(|past| before(p, past, narrow)));
    if let Some(one) = page.welcome {
        chat = chat.kid(welcome(p, one));
    } else {
        let last = page.turns.len().saturating_sub(1);
        let reveal = page.reveal;
        let turns = page.turns.into_iter().enumerate().map(|(index, one)| {
            let current = index == last;
            turn(p, one, index, narrow)
                .id(("turn", index))
                .when(current && reveal, |el| {
                    // The design leaves 10 above the question in view.
                    let mark = block().at(Some(-10.), None, None, Some(0.)).square(1.);
                    el.kid(mark.reveal(Some(Align::TOP)))
                })
        });
        chat = chat.kids(turns);
    }
    vec![chat, compose(p, page.compose, narrow)]
}

/// What was said before, above the questions of now.
fn before<'a>(p: &'static Palette, past: Past, narrow: bool) -> Piece<'a> {
    let first = match past.reading || past.more {
        true => Some(view::earlier(
            p,
            "messages",
            past.reading,
            narrow,
            PanelAction::Earlier,
        )),
        false => past
            .none
            .then(|| small(p, "This agent has no earlier messages.").px(12.)),
    };
    let turns = past.turns.into_iter().map(|one| {
        // The parts before it change its place, and not its words.
        let key = Id::new(("past", &one.when, &one.text));
        let when = small(p, one.when).px(11.5);
        let when = match one.role {
            InboxRole::Question => when.align_self(AlignSelf::END),
            _ => when,
        };
        let said = match one.role {
            InboxRole::Question => bubble(p, one.text),
            InboxRole::Update => para(one.text).px(13.5).line(1.55).ink(p.body),
            InboxRole::Answer => written(key, one.text),
            InboxRole::Draft => quoted(p, one.text).px(13.5).line(1.55).ink(p.body),
        };
        col().gap(5.).pad((0., 0., 18., 0.)).kids([said, when])
    });
    block().maybe(first.map(|one| one.mb(16.))).kids(turns)
}

/// `.g-welcome` of one account.
fn welcome<'a>(p: &'static Palette, page: Welcome) -> Piece<'a> {
    let options = page
        .suggestions
        .into_iter()
        .enumerate()
        .map(|(index, (symbol, words))| {
            suggestion(p, symbol, words).on(PanelAction::Suggest(index))
        });
    block()
        .pad((36., 0., 0., 0.))
        .line(1.6)
        .ink(p.muted)
        .text_align(Align::Center)
        .kid(
            flex()
                .justify(JustifyContent::CENTER)
                .kid(tool_mark(p, page.mark, 34.)),
        )
        .kid(h2(p, page.title).px(21.).m((8., 0.)))
        .kid(para(page.text).px(13.).max_w(255.).centered().mb(18.))
        .kids(options)
}

/// `.g-option`: a question to start with.
pub(super) fn suggestion<'a, A>(p: &'static Palette, symbol: Symbol, words: String) -> El<'a, A> {
    press(p)
        .wide()
        .justify(JustifyContent::START)
        .text_align(Align::Min)
        .px(13.)
        .pad((11., 12.))
        .gap(11.)
        .mb(9.)
        .radius(11.)
        .fill(p.paper)
        .border(1., p.line)
        .hover(|skin| {
            skin.fill(p.tint).edge(p.accent_line).ink(p.ink);
        })
        .kids([
            icon(symbol, 17.).ink(p.accent),
            text(words).min_w(0.),
            space(),
            icon(Symbol::ArrowNe, 14.).ink(p.muted),
        ])
}

/// `.ask-bubble`.
pub(super) fn bubble<'a, A>(p: &'static Palette, words: String) -> El<'a, A> {
    text(words)
        .align_self(AlignSelf::END)
        .max_w_part(0.87)
        .px(13.5)
        .line(1.62)
        .pad((11., 15.))
        .radius(14.)
        .fill(p.tint2)
        .ink(p.ink)
}

/// The way to ask an earlier question again.
pub(super) fn again<'a, A>(p: &'static Palette) -> El<'a, A> {
    press(p)
        .align_self(AlignSelf::START)
        .px(12.)
        .ink(p.muted)
        .kids([icon(Symbol::History, 14.), text("Show current result")])
}

fn turn<'a>(p: &'static Palette, one: Turn, index: usize, narrow: bool) -> Piece<'a> {
    let bubble = one.question.map(|words| bubble(p, words));
    let answer = match one.answer {
        None => again(p).on(PanelAction::Again(index)),
        Some(answer) => {
            let by = row()
                .gap(6.)
                .font(13., 620)
                .line(1.55)
                .ink(p.accent)
                .mb(8.)
                .kids([tool_mark(p, answer.mark, 16.), text(answer.by)])
                .kid_if(!answer.copy.is_empty(), || {
                    btn_icon(p, Look::Quiet, Symbol::Copy, 14., "Copy")
                        .w(24.)
                        .min_h(24.)
                        .m((-2., 0.))
                        .to_end()
                        .on(PanelAction::Copy(answer.copy))
                });
            // `.g-result:last-child` keeps 13 below it, inside the answer.
            let below = match answer.parts.last() {
                Some(Part::Result(_)) => 13.,
                _ => 0.,
            };
            let count = answer.parts.len();
            let parts = answer.parts.into_iter().enumerate();
            let parts = parts.map(|(place, one)| part(p, one, place + 1 == count));
            block()
                .pad((0., 0., below, 0.))
                .px(if narrow { 14. } else { 13.5 })
                .line(1.55)
                .ink(p.body)
                .kid(by)
                .kids(parts)
        }
    };
    // The space below the turn scrolls with it.
    col()
        .gap(12.)
        .mt(5.)
        .pad((0., 0., 22., 0.))
        .maybe(bubble)
        .kid(answer)
}

fn part<'a>(p: &'static Palette, part: Part, last: bool) -> Piece<'a> {
    match part {
        Part::Title(words) => h3(p, words).m((9., 0.)),
        Part::Words(words) => para(words).px(13.5).m((9., 0., 13.)),
        Part::Small(words) => small(p, words),
        Part::Prose(key, words) => written(key, words).m((9., 0., 13.)),
        Part::Quote(words) => quoted(p, words).m((15., 0.)),
        Part::Working { words, phase } => at_work(p, words, phase),
        Part::Warning(words) => crate::pages::route::warning(p, words),
        Part::Choose(words) => btn(p, Look::Soft, words).on(PanelAction::Switch),
        Part::Result(one) => {
            let press = PanelAction::Item(one.item);
            found(p, one.mark, one.title, one.detail, false, Tail::Away)
                .on(press)
                .mb(if last { 0. } else { 8. })
        }
        Part::Slot(words) => block()
            .pad((10., 3.))
            .border_t(1., p.line)
            .kid(text(words).ink(p.body)),
        Part::Source(card) => source(p, card, 1.55).mb(9.),
    }
}

/// `.g-result`. `strong` is a message of a coordinator's list, with a larger
/// face and a bold subject.
pub(super) fn found<'a, A>(
    p: &'static Palette,
    mark: FoundMark,
    title: String,
    detail: String,
    strong: bool,
    tail: Tail,
) -> El<'a, A> {
    let title = match strong {
        true => text(title).weight(610).ink(p.ink),
        false => text(title),
    };
    let mark = match mark {
        FoundMark::Face(letters, tone) => avatar(letters, tone, if strong { 29. } else { 26. }),
        FoundMark::Time(words) => text(words).min_w(60.).no_shrink().px(12.).ink(p.accent),
        FoundMark::Icon(symbol) => icon(symbol, 17.).ink(p.muted),
    };
    let tail = match tail {
        Tail::Away => icon(Symbol::ArrowNe, 14.).ink(p.muted),
        Tail::Into(size) => icon(Symbol::Right, size).ink(p.muted),
        Tail::Words(words) => text(words).no_shrink(),
    };
    press(p)
        .wide()
        .justify(JustifyContent::START)
        .text_align(Align::Min)
        .px(13.)
        .pad((11., 12.))
        .gap(10.)
        .radius(10.)
        .fill(p.paper)
        .border(1., p.line)
        .hover(|skin| {
            skin.fill(p.raised).edge(p.border).ink(p.ink);
        })
        .kids([
            mark,
            block()
                .grow()
                .min_w(0.)
                .kid(title)
                .kid_if(!detail.is_empty(), || small(p, detail).mt(3.)),
            tail,
        ])
}

/// The size of the words in the box, and the height of one line there.
const WRITING: f32 = 14.;
const LINE: f32 = 20.72;

/// The text field of a composer, at least two lines high.
pub(super) fn writing<'a, A>(
    p: &'static Palette,
    id: Id,
    draft: &'a mut String,
    hint: &str,
    rows: usize,
) -> El<'a, A> {
    let high = rows.clamp(2, 7) as f32 * LINE;
    let words = textarea(p, id, draft, hint, WRITING).h(high).wide();
    block().pad(5.).h(high + 10.).kid(words)
}

/// `.g-compose` of a direct chat.
fn compose<'a>(p: &'static Palette, page: Compose<'a>, narrow: bool) -> Piece<'a> {
    let edge = if page.focused { p.accent } else { p.border };
    let words = writing(p, page.id, page.draft, &page.hint, page.rows);
    let stop = || btn_icon(p, Look::Stop, Symbol::Stop, 14., "Stop answer");
    let send = match page.send {
        Send::Empty => btn_send(p, "Send to account agent", false),
        Send::Ready => btn_send(p, "Send to account agent", true).on(PanelAction::Send),
        Send::Stop => stop().on(PanelAction::Stop),
        Send::Busy => stop().disabled(true),
    };
    let bottom = if narrow { 10. } else { 12. };
    block()
        .pad((9., 14., bottom, 14.))
        .no_shrink()
        .kid(
            block()
                .id("box")
                .border(1., edge)
                .radius(15.)
                .pad((7., 9., 9., 9.))
                .fill(p.paper)
                .kid(words)
                .kid(
                    row()
                        .mt(4.)
                        .gap(3.)
                        .kids([small(p, page.scope).ellipsis().grow(), send]),
                ),
        )
        .kid_if(!page.note.is_empty(), || {
            small(p, page.note)
                .px(10.5)
                .text_align(Align::Center)
                .mt(7.)
        })
}
