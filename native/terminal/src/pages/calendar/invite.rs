//! Plans or changes a meeting. Nothing changes in a calendar before someone
//! has reviewed what the dialog shows.
use super::Account;
use crate::{pages::route, theme::Palette, ui::Symbol, view::*};
use egui::{Color32, Id};
use taffy::prelude::{AlignItems, FlexDirection, fr};

/// What someone did in the dialog. Numbers are places in its lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteAction {
    /// Closes the dialog without a change.
    Close,
    /// Goes back from the review.
    Back,
    /// Goes on to the review, or does what it shows.
    Next,
    /// Adds or removes one of the guests.
    Guest(usize),
    /// Adds the address that someone typed.
    Add,
    /// Shows or hides the times of the day.
    Times,
    Time(usize),
}

pub struct Invite {
    /// The title of the dialog, such as "New meeting".
    pub title: String,
    /// The words on the main button.
    pub next: String,
    pub ready: bool,
    pub step: InviteStep,
}

pub enum InviteStep {
    Edit(Box<InviteEdit>),
    Review(Box<InviteReview>),
    /// Why it can't go on at all.
    Stop(String),
}

pub struct InviteEdit {
    pub calendar: InviteCalendar,
    /// What keeps the calendar from taking the change.
    pub problem: Option<String>,
    pub guests: Vec<Guest>,
    /// Someone can type other addresses. The text is why one is wrong.
    pub address: Option<Option<String>>,
    pub date: String,
    pub length: String,
    /// Such as "10:00 – 10:30 AM".
    pub range: String,
    pub zone: String,
    /// Whether the time is free, in words.
    pub free: Result<String, String>,
    /// Which calendars could not be looked at.
    pub unknown: Vec<String>,
    /// The times of the day while they show.
    pub times: Option<Vec<Time>>,
    /// There is a field for the agenda.
    pub agenda: bool,
}

pub enum InviteCalendar {
    /// The calendar that someone picked, and a note about it.
    Choice(String, Option<String>),
    /// The only one.
    Fixed(Account),
}

pub struct Guest {
    pub name: String,
    pub letters: String,
    pub tone: Color32,
    pub added: bool,
}

pub struct Time {
    pub label: String,
    /// Why nobody can take it.
    pub taken: Option<String>,
    pub chosen: bool,
}

pub struct InviteReview {
    /// Such as "From Work".
    pub from: String,
    pub address: String,
    /// What makes the change and from which computer, such as "Google
    /// Calendar" and "Studio PC · Confirm once for this action".
    pub via: Option<(String, String)>,
    pub title: String,
    /// Such as "Tuesday, September 15 · 10:00 – 10:30 AM · Berlin".
    pub when: String,
    pub agenda: String,
    /// The title over the people, such as "Recipients".
    pub heading: String,
    pub people: Vec<Person>,
    pub problems: Vec<String>,
    pub note: String,
}

pub struct Person {
    pub name: String,
    pub letters: String,
    pub tone: Color32,
    pub address: String,
}

/// What someone types in the dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InviteText {
    pub title: String,
    pub agenda: String,
    pub address: String,
}

/// The fields of the dialog that take text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InviteField {
    Title,
    Address,
    Agenda,
}

impl InviteField {
    pub fn id(self) -> Id {
        Id::new(("invite", self))
    }

    fn name(self) -> &'static str {
        match self {
            Self::Title => "Meeting title",
            Self::Address => "Guests",
            Self::Agenda => "Agenda",
        }
    }
}

type Part<'a> = El<'a, InviteAction>;

/// The dialog. `app` is the width of the whole window and `focused` the field
/// that has the cursor. The lists of the calendar, the date and the length
/// open at the keys "calendar", "date" and "length".
pub fn invite<'a>(
    p: &'static Palette,
    page: &'a Invite,
    typed: &'a mut InviteText,
    focused: Option<InviteField>,
    app: f32,
) -> Dialog<'a, InviteAction> {
    let review = matches!(page.step, InviteStep::Review(_));
    let body = match &page.step {
        InviteStep::Edit(one) => edit(p, one, typed, focused, app),
        InviteStep::Review(one) => review_of(p, one, app),
        InviteStep::Stop(why) => route::warning(p, why),
    };
    let next = if review {
        Symbol::Check
    } else {
        Symbol::ArrowRight
    };
    let (back, left) = if review {
        ("Back to edit", InviteAction::Back)
    } else {
        ("Cancel", InviteAction::Close)
    };
    Dialog {
        title: page.title.clone(),
        width: 478.,
        body,
        footer: vec![
            btn(p, Look::Plain, back).on(left),
            btn_of(p, Look::Primary, [text(&page.next), icon(next, 15.)])
                .disabled(!page.ready)
                .on(InviteAction::Next),
        ],
        close: InviteAction::Close,
    }
}

/// `.field-title`.
pub(crate) fn label<'a, A>(words: &str) -> El<'a, A> {
    text(words).font(13., 580).mb(7.)
}

/// `.field` with a `select`. The caller shows its list at the key.
pub(crate) fn drop_list<'a, A>(
    p: &'static Palette,
    key: &str,
    name: &str,
    value: &str,
    narrow: bool,
) -> El<'a, A> {
    let size = if narrow { 13. } else { 14. };
    crate::view::select(p, name, value, size)
        .id(key)
        .when(narrow, |el| el.pad((10., 23., 10., 11.)))
}

/// `.field input`.
fn line<'a>(
    p: &'static Palette,
    field: InviteField,
    value: &'a mut String,
    hint: &str,
    focused: bool,
    narrow: bool,
) -> Part<'a> {
    let (size, side) = if narrow { (13., 7.) } else { (14., 12.) };
    self::field(p, focused).pad((10., side)).kid(input_in(
        p,
        p.body,
        field.id(),
        field.name(),
        value,
        hint,
        size,
    ))
}

fn edit<'a>(
    p: &'static Palette,
    one: &'a InviteEdit,
    typed: &'a mut InviteText,
    focused: Option<InviteField>,
    app: f32,
) -> Part<'a> {
    let narrow = app < 740.;
    let calendar = match &one.calendar {
        InviteCalendar::Choice(name, note) => block()
            .kids([
                label("Calendar"),
                drop_list(p, "calendar", "Calendar", name, narrow),
            ])
            .maybe(note.as_ref().map(|note| small(p, note).pad((5., 0., 0.)))),
        InviteCalendar::Fixed(account) => row().wrap().kid(badge(p, account.color, &account.name)),
    };
    let InviteText {
        title,
        agenda,
        address,
    } = typed;
    let guests = one
        .guests
        .iter()
        .enumerate()
        .map(|(at, guest)| person(p, guest).on(InviteAction::Guest(at)));
    let other = one.address.as_ref().map(|wrong| {
        block()
            .mt(9.)
            .kid(
                row()
                    .kid(
                        line(
                            p,
                            InviteField::Address,
                            address,
                            "Add an email address",
                            focused == Some(InviteField::Address),
                            narrow,
                        )
                        .grow(),
                    )
                    .kid(btn(p, Look::Soft, "Add guest").on(InviteAction::Add)),
            )
            .maybe(
                wrong
                    .as_ref()
                    .map(|why| small(p, why).ink(p.bad).pad((5., 0., 0.))),
            )
    });
    let half = |key: &str, name: &str, value: &str| {
        block()
            .grow()
            .kids([label(name), drop_list(p, key, name, value, narrow)])
    };
    let when = row()
        .gap(if narrow { 6. } else { 9. })
        .kid(half("date", "Date", &one.date).css(|css| css.flex_grow = 1.4))
        .kid(half("length", "Duration", &one.length));
    let more = if one.times.is_some() {
        "Hide times"
    } else {
        "Change time"
    };
    let verdict = match &one.free {
        // One line is as high as the text of the dialog. A phone breaks the
        // sentence.
        Ok(words) => block().min_h(21.83).pad((0.61, 0., 0.)).kid(
            row()
                .gap(6.)
                .font(12., 450)
                .line(1.4)
                .ink(p.ok)
                .kids([icon(Symbol::Check, 14.), text(words)]),
        ),
        Err(words) => route::warning(p, words),
    };
    let time = block()
        .kid(row().kids([
            icon(Symbol::Clock, 16.),
            strong(p, &one.range),
            small(p, &one.zone),
            space(),
            btn(p, Look::Text, more).on(InviteAction::Times),
        ]))
        .kid(verdict)
        .kids(one.unknown.iter().map(|words| route::warning(p, words)))
        .maybe(
            one.times
                .as_ref()
                .map(|times| self::times(p, times, narrow)),
        );
    route::rows(app)
        .kid(calendar)
        .maybe(one.problem.as_ref().map(|why| route::warning(p, why)))
        .kid(block().kid(label("Meeting title")).kid(line(
            p,
            InviteField::Title,
            title,
            "What’s the meeting about?",
            focused == Some(InviteField::Title),
            narrow,
        )))
        .kid_if(!one.guests.is_empty() || one.address.is_some(), || {
            block()
                .kid(label("Guests"))
                .kid(row().wrap().kids(guests))
                .maybe(other)
        })
        .kids([when, time])
        .kid_if(one.agenda, || {
            let edge = focused == Some(InviteField::Agenda);
            block().kid(label("Agenda")).kid(
                self::field(p, edge).align(AlignItems::START).h(66.).kid(
                    textarea_in(
                        p,
                        p.body,
                        InviteField::Agenda.id(),
                        agenda,
                        "What should everyone prepare?",
                        14.,
                    )
                    .h(44.),
                ),
            )
        })
}

/// `.guest`.
fn person<'a>(p: &'static Palette, guest: &'a Guest) -> Part<'a> {
    let mark = if guest.added {
        Symbol::Check
    } else {
        Symbol::Plus
    };
    press(p)
        .gap(6.)
        .pad((5., 9., 5., 6.))
        .px(13.)
        .radius(20.)
        .border(1., p.border)
        .when(guest.added, |el| {
            el.border(1., p.accent_line)
                .ink(p.accent)
                .fill(p.tint)
                .hover(|_| {})
        })
        .kids([
            avatar(&guest.letters, guest.tone, 21.).line(1.3),
            text(&guest.name),
            icon(mark, 12.),
        ])
        .label(&guest.name)
        .selected(guest.added)
}

/// `.timegrid`.
fn times<'a>(p: &'static Palette, times: &'a [Time], narrow: bool) -> Part<'a> {
    let (size, quiet) = if narrow { (11., 9.5) } else { (12., 10.) };
    let times = times.iter().enumerate().map(|(at, time)| {
        let free = time.taken.is_none();
        let el = press(p)
            .css(|css| {
                css.flex_direction = FlexDirection::Column;
                css.justify_self = None;
            })
            .px(size)
            .pad((6., 1.))
            .min_h(37.)
            .gap(1.)
            .border(1., p.line)
            .kid(text(&time.label))
            .maybe(time.taken.as_ref().map(|why| small(p, why).px(quiet)))
            .selected(time.chosen)
            .when(time.chosen, |el| {
                el.border(1., p.accent)
                    .fill(p.tint)
                    .ink(p.accent)
                    .hover(|_| {})
            })
            .on(InviteAction::Time(at));
        if free {
            el
        } else {
            el.disabled(true)
                .opacity(1.)
                .ink(p.faint)
                .fill(p.field)
                .tip(time.taken.clone().unwrap_or_default())
        }
    });
    grid([fr(1.), fr(1.), fr(1.)])
        .gap(6.)
        .pad((12., 0., 0.))
        .kids(times)
}

fn review_of<'a>(p: &'static Palette, one: &'a InviteReview, app: f32) -> Part<'a> {
    let people = one.people.iter().map(|person| {
        row().kids([
            avatar(&person.letters, person.tone, 34.),
            block().kids([text(&person.name), small(p, &person.address)]),
        ])
    });
    route::rows(app)
        .kid(
            block()
                .pad(16.)
                .radius(13.)
                .border(1., p.accent_line)
                .fill(p.tint)
                .kids([
                    small(p, &one.from).weight(530).ink(p.accent).mb(4.),
                    strong(p, &one.address),
                ]),
        )
        .maybe(
            one.via
                .as_ref()
                .map(|(name, detail)| route::tool_line(p, name, detail)),
        )
        .kids(one.problems.iter().map(|why| route::warning(p, why)))
        .kid(
            block()
                .kids([
                    h2(p, &one.title).px(if app < 740. { 19. } else { 21. }),
                    para(&one.when),
                ])
                .kid_if(!one.agenda.is_empty(), || para(&one.agenda)),
        )
        .kid(strong(p, &one.heading))
        .kids(people)
        .kid(route::note(p, Symbol::Shield, &one.note))
}
