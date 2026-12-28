//! The coordinator of an area in Ask Geni: it answers from all the accounts of
//! the Inbox or of the Calendar, within the filters of the page.
use super::{
    AreaLine, AreaPress, area_line,
    panel::{FoundMark, Tail, again, bubble, found, suggestion, writing},
};
use crate::{
    pages::recover::{self, Failure, Recovery, Step},
    theme::Palette,
    ui::{GeniMark, Symbol},
    view::*,
};
use egui::{Align, Color32, Id};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};

/// What someone pressed in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoordinatorAction {
    Sessions,
    Settings,
    Close,
    Line(AreaPress),
    /// Asks the suggestion at this place.
    Suggest(usize),
    Send,
    /// The checks of the sources.
    CheckSources,
    LiveMeeting,
    /// Ask the question of an earlier turn again, by its place.
    Again(usize),
    /// A button or a result of the answer, by its place.
    Press(usize),
    /// A button of a failed check.
    Recover(Step, Failure),
    /// Clear the conversation, or keep it.
    Clear(bool),
}

pub type Piece<'a> = El<'a, CoordinatorAction>;

pub struct Coordinator<'a> {
    /// "Geni", or the name that someone gave it.
    pub name: String,
    pub mark: GeniMark,
    pub line: AreaLine,
    pub welcome: Option<Welcome>,
    pub turns: Vec<Turn>,
    /// Scrolls to the last turn in this frame.
    pub reveal: bool,
    pub compose: Compose<'a>,
    /// A live meeting can start from here. A phone shows no button for it.
    pub live: bool,
    /// Someone asked to clear the conversation. It shows alone until they
    /// decide.
    pub confirm: Option<Confirm>,
}

/// What clearing the conversation takes away.
pub struct Confirm {
    pub title: String,
    pub text: String,
    /// "Clear saved chat"
    pub yes: String,
}

pub struct Welcome {
    pub title: String,
    pub text: String,
    pub suggestions: Vec<(Symbol, String)>,
}

pub struct Turn {
    pub question: String,
    /// The answer of the last turn. Earlier ones are asked again.
    pub answer: Option<Vec<Part>>,
}

pub enum Part {
    /// "Work + Personal · Connected sources", and the gaps.
    Coverage {
        line: String,
        warnings: Vec<String>,
    },
    /// Each account with what is read there.
    Sources(Vec<(String, String)>),
    /// A failed check of this computer, with its buttons.
    Recover(Recovery),
    Title(String),
    Words(String),
    /// A message, an event or a free time that a press opens.
    Row {
        mark: FoundMark,
        title: String,
        detail: String,
        /// A message or an event of the summary, and not one of a choice.
        strong: bool,
        tail: Tail,
        press: usize,
    },
    Button {
        look: Look,
        symbol: Option<Symbol>,
        words: String,
        press: usize,
    },
}

pub struct Compose<'a> {
    pub id: Id,
    pub draft: &'a mut String,
    pub rows: usize,
    pub hint: String,
    pub focused: bool,
    pub ready: bool,
    /// A quiet line below the box.
    pub note: String,
}

pub fn coordinator<'a>(p: &'static Palette, page: Coordinator<'a>, narrow: bool) -> Piece<'a> {
    let head = header(p, page.name.clone(), page.mark, narrow);
    if let Some(one) = page.confirm {
        let buttons = [
            btn(p, Look::Outline, "Cancel").on(CoordinatorAction::Clear(false)),
            btn(p, Look::Danger, one.yes).on(CoordinatorAction::Clear(true)),
        ];
        // `.live-body`.
        let review = col()
            .id("clear")
            .grow()
            .scroll()
            .pad(if narrow { 12. } else { 18. })
            .gap(15.)
            .px(13.5)
            .kid(h3(p, one.title))
            .kid(para(one.text))
            .kid(row().wrap().kids(buttons));
        return col().fill(p.list).kid(head).kid(review);
    }
    let line = area_line(p, &page.line, CoordinatorAction::Line);
    let mut chat = block().id("chat").grow().scroll().pad((18., 18., 23., 18.));
    if let Some(one) = page.welcome {
        chat = chat.kid(welcome(p, one));
    } else {
        let last = page.turns.len().saturating_sub(1);
        let reveal = page.reveal;
        let name = page.name;
        let turns = page.turns.into_iter().enumerate().map(|(index, one)| {
            let current = index == last;
            turn(p, one, index, &name, page.mark, narrow)
                .id(("turn", index))
                .when(current && reveal, |el| {
                    // The design leaves 12 above the question in view.
                    let mark = block().at(Some(-12.), None, None, Some(0.)).square(1.);
                    el.kid(mark.reveal(Some(Align::TOP)))
                })
        });
        chat = chat.kids(turns);
    }
    col()
        .fill(p.list)
        .kid(head)
        .kid(line)
        .kid(chat)
        .kid(compose(p, page.compose, page.live, narrow))
}

/// The name of Geni with the ways to its sessions and settings.
fn header<'a>(p: &'static Palette, name: String, mark: GeniMark, narrow: bool) -> Piece<'a> {
    let (pad, tall) = if narrow {
        ((9., 13.), 53.)
    } else {
        ((13., 15.), 61.)
    };
    let sessions = btn_with(p, Look::Outline, Symbol::History, "Sessions")
        .px(12.5)
        .pad((5., 9.))
        .gap(6.)
        .min_h(34.)
        .label("Geni sessions")
        .on(CoordinatorAction::Sessions);
    let button = |symbol, size, label: &str| btn_icon(p, Look::Plain, symbol, size, label);
    row()
        .gap(4.)
        .pad(pad)
        .min_h(tall)
        .no_shrink()
        .border_b(1., p.line)
        .kids([
            face(mark),
            h2(p, format!("Ask {name}"))
                .px(19.)
                .ellipsis()
                .grow()
                .ml(4.),
            sessions,
            button(Symbol::Settings, 16., "Geni settings").on(CoordinatorAction::Settings),
            button(Symbol::SmallX, 19., "Close Ask Geni").on(CoordinatorAction::Close),
        ])
}

/// Geni's mark at the size of the header.
fn face<'a, A>(mark: GeniMark) -> El<'a, A> {
    if matches!(mark, GeniMark::Online { .. }) {
        return orb(28.);
    }
    widget(move |ui| mark.paint(ui, ui.max_rect().center(), 28. * 21. / 32.))
        .square(28.)
        .fixed()
}

/// `.g-welcome` of an area.
fn welcome<'a>(p: &'static Palette, page: Welcome) -> Piece<'a> {
    let options = page
        .suggestions
        .into_iter()
        .enumerate()
        .map(|(index, (symbol, words))| {
            suggestion(p, symbol, words).on(CoordinatorAction::Suggest(index))
        });
    block()
        .pad((36., 0., 0., 0.))
        .line(1.6)
        .ink(p.muted)
        .text_align(Align::Center)
        .kid(h2(p, page.title).px(21.).m((8., 0.)))
        .kid(para(page.text).px(13.).max_w(255.).centered().mb(18.))
        .kids(options)
}

fn turn<'a>(
    p: &'static Palette,
    one: Turn,
    index: usize,
    name: &str,
    mark: GeniMark,
    narrow: bool,
) -> Piece<'a> {
    let question = bubble(p, one.question);
    let answer = match one.answer {
        None => again(p).on(CoordinatorAction::Again(index)),
        Some(parts) => {
            let by = row()
                .gap(6.)
                .font(13., 620)
                .line(1.55)
                .ink(p.accent)
                .mb(8.)
                .kids([
                    if matches!(mark, GeniMark::Online { .. }) {
                        orb(20.)
                    } else {
                        face(mark).square(20.)
                    },
                    text(name.to_owned()),
                ]);
            // `.g-result:last-child` keeps 13 below it, inside the answer.
            let below = match parts.last() {
                Some(Part::Row { .. }) => 13.,
                _ => 0.,
            };
            let count = parts.len();
            let parts = parts.into_iter().enumerate();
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
        .kids([question, answer])
}

fn part<'a>(p: &'static Palette, part: Part, last: bool) -> Piece<'a> {
    match part {
        // `.area-inputs`.
        Part::Coverage { line, warnings } => {
            let warnings = warnings
                .into_iter()
                .map(|words| crate::pages::route::warning(p, words).m(0.));
            col()
                .gap(7.)
                .kid_if(!line.is_empty(), || small(p, line).weight(440))
                .kids(warnings)
        }
        Part::Sources(rows) => {
            let rows = rows.into_iter().map(|(account, sources)| {
                rich([
                    span(account).weight(590).ink(p.body),
                    span(format!(" · {sources}")),
                ])
                .px(12.)
                .line(1.45)
                .ink(p.muted)
            });
            col().gap(7.).kids(rows)
        }
        Part::Title(words) => h3(p, words).m((9., 0.)),
        Part::Recover(one) => recover::card(p, &one, CoordinatorAction::Recover).m((0., 0., 9.)),
        Part::Words(words) => para(words).px(13.5).m((9., 0., 13.)),
        Part::Row {
            mark,
            title,
            detail,
            strong,
            tail,
            press,
        } => found(p, mark, title, detail, strong, tail)
            .on(CoordinatorAction::Press(press))
            .mb(if last { 0. } else { 8. }),
        Part::Button {
            look,
            symbol,
            words,
            press,
        } => {
            let button = match symbol {
                Some(symbol) => btn_with(p, look, symbol, &words),
                None => btn(p, look, words),
            };
            flex()
                .align(AlignItems::START)
                .justify(JustifyContent::START)
                .kid(button.min_h(34.).on(CoordinatorAction::Press(press)))
        }
    }
}

/// `.g-compose` of a coordinator: its sources and the live meeting below the
/// box.
fn compose<'a>(p: &'static Palette, page: Compose<'a>, live: bool, narrow: bool) -> Piece<'a> {
    let edge = if page.focused { p.accent } else { p.border };
    let words = writing(p, page.id, page.draft, &page.hint, page.rows);
    let quiet = |symbol, words: &str| {
        press(p)
            .align_self(AlignSelf::CENTER)
            .border(1., Color32::TRANSPARENT)
            .gap(7.)
            .pad((5., 6.))
            .min_h(30.)
            .radius(8.)
            .px(12.)
            .weight(530)
            .ink(p.muted)
            .kids([icon(symbol, 16.), text(words)])
    };
    let sources = quiet(Symbol::Clock, "Sources")
        .label("Check sources")
        .on(CoordinatorAction::CheckSources);
    let live = live.then(|| quiet(Symbol::Mic, "Live meeting").on(CoordinatorAction::LiveMeeting));
    let send = btn_send(p, "Send to Geni", page.ready);
    let send = if page.ready {
        send.on(CoordinatorAction::Send)
    } else {
        send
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
                        .kid(sources)
                        .maybe(live)
                        .kid(space())
                        .kid(send),
                ),
        )
        .kid_if(!page.note.is_empty(), || {
            small(p, page.note)
                .px(10.5)
                .text_align(Align::Center)
                .mt(7.)
        })
}
