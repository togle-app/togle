//! The calendar, the week, a free time for everyone and the notes for a meeting.
use crate::{
    pages::{
        accounts::{Area, manage_button},
        recover::{self, Failure, Recovery, Step as Press},
    },
    theme::Palette,
    ui::Symbol,
    view::*,
};
use egui::{Align, Color32, Id};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent, fr, percent};

mod connections;
mod dialogs;
mod invite;
mod meeting;
mod more;
mod sources;
pub mod times;
mod week;
pub mod words;
mod writing;
pub use connections::*;
pub use dialogs::*;
pub use invite::*;
pub use meeting::*;
pub use more::*;
pub use sources::*;
pub use week::*;
pub use writing::*;

/// What someone did on the page. Numbers are places in the lists that the
/// caller gave.
#[derive(Clone, Debug, PartialEq)]
pub enum CalendarAction {
    Form(Form),
    FindTime,
    /// Opens Ask Geni on everything in the calendar, or closes it.
    Manage,
    /// Shows when the calendars were read and when that happens next.
    Status,
    /// Shows which calendars there are and how they stay up to date.
    Connections,
    /// Shows the field for a search, or takes it away.
    Search,
    New,
    Geni,
    Today,
    /// Goes this many weeks on.
    Week(i64),
    Day(i64),
    /// Shows the meetings of a day as a list.
    OpenDay(i64),
    Trouble(usize),
    /// A button of a failed check, with its schedule.
    Recover(Press, Failure),
    Open(usize),
    Plan,
    FindAgent,
    /// Closes the meeting beside the week, or goes back to the list.
    Back,
    /// Takes one of the free times.
    Slot(usize),
    CloseFinder,
    ReviewInvite,
    Meeting(MeetingAction),
}

/// The two ways to look at the calendar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    #[default]
    Agenda,
    Week,
}

/// How much room the page has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// The width of the page.
    pub width: f32,
    /// Width and height of the whole window.
    pub window: [f32; 2],
    /// It has the layout of a phone.
    pub narrow: bool,
    /// The panel of Geni is open.
    pub geni: bool,
}

impl Room {
    /// Seven days fit beside each other.
    pub fn fits_week(&self) -> bool {
        !self.narrow && self.width >= 745.
    }

    fn tight(&self) -> bool {
        self.width < 863.
    }

    /// The buttons of the header stand on a second line.
    fn stacks(&self) -> bool {
        self.width <= 940.
    }

    /// The width of `.listcol`, which grows with the page.
    fn list(&self) -> f32 {
        let width = if self.tight() {
            clamp(254., 0.29 * self.width, 298.)
        } else {
            clamp(276., 0.23 * self.width, 336.)
        };
        if self.geni { width.min(314.) } else { width }
    }
}

pub struct Calendar {
    pub room: Room,
    pub form: Form,
    /// Whose meetings show, such as "All accounts".
    pub scope: String,
    /// There is a calendar that sends its meetings.
    pub connected: bool,
    /// Why the chosen calendar has nothing to show, such as "VEGA is offline".
    pub problem: Option<String>,
    /// A phone looks at the calendars that a computer shares with it.
    pub phone: bool,
    /// The search field shows. None when there is nothing to search.
    pub search: Option<bool>,
    /// There is a calendar whose reads someone can look at.
    pub status: bool,
    /// Someone can plan a new meeting here.
    pub add: bool,
    /// Geni can set a calendar up, for a phone whose calendars are empty.
    pub setup: bool,
    /// "Manage Calendar", and whether Ask Geni shows the calendar. None
    /// where there is no panel to open.
    pub manage: Option<bool>,
    /// What the button below the list asks Geni, such as "Plan my day". None
    /// without a calendar.
    pub plan: Option<String>,
    /// Such as "September 2026".
    pub month: String,
    /// Such as "Mon, Sep 14 – Sun, Sep 20".
    pub span: String,
    /// The same without the days, such as "Sep 14 – Sep 20".
    pub dates: String,
    pub zone: String,
    pub days: Vec<Day>,
    /// There is a week before and after this one to go to.
    pub back: bool,
    pub forth: bool,
    pub calendars: Vec<Account>,
    pub troubles: Vec<Trouble>,
    pub sections: Vec<Section>,
    /// What stands in an empty list.
    pub none: String,
    /// The meeting beside the list or the week.
    pub meeting: Option<Meeting>,
    /// Someone opened it. A phone shows either this or the list.
    pub open: bool,
    /// The chosen day, such as "Tuesday, September 15".
    pub date: String,
    pub hours: Hours,
    pub tiles: Vec<Tile>,
    pub finder: Option<Finder>,
}

/// A calendar with its color.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub name: String,
    pub color: Color32,
}

pub struct Day {
    pub day: i64,
    /// Two letters and three letters of its name.
    pub short: String,
    pub name: String,
    pub number: String,
    /// Such as "Mon, Sep 14".
    pub label: String,
    /// It has a meeting.
    pub busy: bool,
    pub chosen: bool,
    pub today: bool,
}

/// A calendar whose agent can't bring its meetings.
pub struct Trouble {
    /// Such as "Work · VEGA is offline".
    pub words: String,
    /// The same above the week.
    pub missing: String,
    /// The buttons of a failed check of this computer.
    pub recover: Option<Recovery>,
}

pub struct Section {
    pub title: String,
    pub rows: Vec<Row>,
}

pub struct Row {
    /// What [`CalendarAction::Open`] gets.
    pub at: usize,
    /// The time and the half of the day, such as "9:30" and "AM".
    pub time: [String; 2],
    pub title: String,
    /// The color of the line beside it.
    pub rule: Color32,
    pub account: Account,
    /// Such as "15 min".
    pub length: String,
    /// What else there is to say about it, and in which color.
    pub state: Option<(Color32, String)>,
    pub chosen: bool,
}

type Part<'a> = El<'a, CalendarAction>;

/// What someone types on the page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CalendarText {
    pub query: String,
    pub meeting: MeetingText,
}

/// What someone types about the open meeting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingText {
    pub question: String,
    /// What paired devices will read of its brief.
    pub excerpt: String,
}

/// The fields of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarField {
    Search,
    Question,
    Excerpt,
}

impl CalendarField {
    pub fn id(self) -> Id {
        Id::new(("calendar field", self as u8))
    }
}

impl Calendar {
    /// The hours of a week show, not a list.
    pub fn grid(&self) -> bool {
        self.form == Form::Week && self.room.fits_week() && self.connected
    }
}

pub fn calendar<'a>(
    p: &'static Palette,
    page: &'a Calendar,
    typed: &'a mut CalendarText,
    focused: Option<CalendarField>,
) -> Part<'a> {
    let covered = page.room.narrow && page.open && page.meeting.is_some();
    let CalendarText { query, meeting } = typed;
    let typing = focused == Some(CalendarField::Search);
    col()
        .align(AlignItems::STRETCH)
        .fill(p.paper)
        .clip()
        .kid_if(!covered, || header(p, page, query, typing))
        .kid(if page.grid() {
            week(p, page, meeting, focused)
        } else {
            flex()
                .grow()
                .clip()
                .kid_if(!covered, || agenda(p, page))
                .kid_if(!page.room.narrow || covered, || {
                    detail(p, page, meeting, focused)
                })
        })
}

fn header<'a>(
    p: &'static Palette,
    page: &'a Calendar,
    query: &'a mut String,
    typing: bool,
) -> Part<'a> {
    let room = page.room;
    let title = h1(p, "Calendar").px(23.);
    let scope = choice(p, "Calendar account", &page.scope, None, false).id("scope");
    let forms = forms(p, page.form, room.narrow);
    let sign = |symbol, label: &str| btn_icon(p, Look::Plain, symbol, 16., label);
    let status = sign(Symbol::Clock, "Check status").on(CalendarAction::Status);
    let connections = sign(Symbol::Sliders, "Calendar connections").on(CalendarAction::Connections);
    let add = page.add.then(|| {
        btn_icon(p, Look::Primary, Symbol::Plus, 16., "New meeting").on(CalendarAction::New)
    });
    let open = page.search == Some(true);
    let seek = page.search.is_some().then(|| {
        let label = if open {
            "Close search"
        } else {
            "Search meetings"
        };
        let symbol = if open { Symbol::SmallX } else { Symbol::Search };
        btn_icon(p, Look::Plain, symbol, 16., label).on(CalendarAction::Search)
    });
    let line = open.then(|| find_field(p, query, typing));
    let manage = page
        .manage
        .map(|open| manage_button(p, Area::Calendar, open, CalendarAction::Manage));
    if room.narrow {
        // It takes a line of its own below the others.
        let manage = manage.map(|el| {
            el.justify(JustifyContent::FLEX_START)
                .css(|css| css.flex_basis = percent(1.))
        });
        return block()
            .fixed()
            .pad((12., 14.))
            .border_b(1., p.line)
            .kid(
                row()
                    .wrap()
                    .gaps(10., 5.)
                    .kids([title, space()])
                    .maybe(seek)
                    .kid_if(page.status, || status)
                    .kid(connections)
                    .maybe(add)
                    .kid_if(page.phone, || mobile_geni(p).on(CalendarAction::Geni))
                    .maybe(manage),
            )
            .maybe(line.map(|line| line.mt(10.)))
            .kid(
                row()
                    .gap(10.)
                    .mt(10.)
                    .justify(JustifyContent::SPACE_BETWEEN)
                    .kids([scope.min_h(35.).max_w_part(0.46), forms]),
            );
    }
    let finding = page.grid() && page.finder.is_some() && !page.open;
    let look = if finding { Look::Soft } else { Look::Outline };
    let find = page
        .connected
        .then(|| btn_with(p, look, Symbol::Calendar2, "Find a time").on(CalendarAction::FindTime));
    let line = line.map(|line| line.w(220.));
    if room.stacks() {
        return row()
            .fixed()
            .wrap()
            .gaps(5., 9.)
            .pad((10., 14.))
            .border_b(1., p.line)
            .kids([title, scope])
            .maybe(line)
            .maybe(seek)
            .kids([space(), forms, block().wide().h(0.).fixed()])
            .maybe(manage)
            .kid(space())
            .maybe(find)
            .kid_if(page.status, || status)
            .kid(connections)
            .maybe(add);
    }
    row()
        .fixed()
        .gap(if room.tight() { 8. } else { 15. })
        .pad((14., if room.tight() { 12. } else { 20. }))
        .border_b(1., p.line)
        .kids([title, scope, forms])
        .maybe(line)
        .maybe(seek)
        .kid(space())
        .maybe(manage)
        .maybe(find)
        .kid_if(page.status, || status)
        .kid(connections)
        .maybe(add)
}

/// `.calendar-header .seg`.
fn forms<'a>(p: &'static Palette, form: Form, narrow: bool) -> Part<'a> {
    let options = [(Form::Agenda, "Agenda"), (Form::Week, "Week")];
    let options = options.map(|(option, words)| {
        let on = option == form;
        press(p)
            .pad((6., if narrow { 10. } else { 12. }))
            .min_w(if narrow { 0. } else { 67. })
            .min_h(29.)
            .px(12.5)
            .ink(p.muted)
            .nowrap()
            .when(on, |el| {
                el.fill(p.picked)
                    .ink(p.accent)
                    .inset(0., 0., 1., p.accent_line)
                    .hover(|_| {})
            })
            .kid(text(words))
            .label(words)
            .selected(on)
            .on(CalendarAction::Form(option))
    });
    flex()
        .no_shrink()
        .pad(3.)
        .gap(2.)
        .radius(10.)
        .fill(p.field)
        .border(1., p.line)
        .kids(options)
}

/// `.inline-search`.
fn find_field<'a>(p: &'static Palette, query: &'a mut String, typing: bool) -> Part<'a> {
    row()
        .gap(8.)
        .min_h(32.)
        .pad((2., 10.))
        .radius(8.)
        .fill(p.field)
        .border(1., if typing { p.accent } else { p.border })
        .ink(p.muted)
        .kids([
            icon(Symbol::Search, 15.),
            input(p, CalendarField::Search.id(), query, "Search meetings", 13.),
        ])
}

/// A `button` that takes the whole width that its margins leave.
fn full(el: Part<'_>) -> Part<'_> {
    el.css(|css| css.justify_self = None)
}

fn agenda<'a>(p: &'static Palette, page: &'a Calendar) -> Part<'a> {
    let room = page.room;
    let sections = page.sections.iter().map(|section| {
        let count = section.rows.len().to_string();
        block()
            .kid(
                cap(p, &section.title)
                    .kid(text(count).weight(550).ink(p.faint))
                    .when(room.narrow, |el| el.pad((15., 20., 8.))),
            )
            .kids(section.rows.iter().map(|row| event(p, row)))
    });
    let troubles = page.troubles.iter().enumerate().flat_map(|(at, trouble)| {
        let link = warning_link(p)
            .kids([
                icon(Symbol::Alert, 16.),
                text(&trouble.words).line(1.55),
                icon(Symbol::Right, 14.),
            ])
            .on(CalendarAction::Trouble(at));
        let buttons = trouble.recover.as_ref().map(|one| {
            col()
                .gap(6.)
                .m((8., 12., 0.))
                .kid(small(p, one.problem.clone()))
                .kid(recover::buttons(p, one, CalendarAction::Recover))
        });
        std::iter::once(link).chain(buttons)
    });
    let empty = page.sections.is_empty();
    let list = block()
        .id("agenda")
        .grow()
        .scroll()
        .kid(week_head(p, page))
        .kids(troubles);
    let list = if !page.connected {
        if room.narrow {
            list.kid(connect(p, page))
        } else {
            list.kid(empty_list(p).kid(text("Connect a calendar")))
        }
    } else {
        list.kid_if(room.narrow, || {
            btn_of(p, Look::Text, [orb(19.), text("Find a time")])
                .m((9., 15., 0.))
                .on(CalendarAction::FindTime)
        })
        .kids(sections)
        .kid_if(empty, || {
            let plan = page.add.then(|| {
                btn_with(p, Look::Soft, Symbol::Plus, "New meeting").on(CalendarAction::New)
            });
            let setup = page.setup.then(|| {
                btn(p, Look::Text, "Set up calendar with Geni").on(CalendarAction::FindAgent)
            });
            empty_list(p)
                .kid(strong(p, &page.none))
                .maybe(plan)
                .maybe(setup)
        })
    };
    let foot = page.plan.as_ref().map(|words| {
        block()
            .fixed()
            .pad(if room.narrow { (5., 8.) } else { (10., 12.) })
            .border_t(1., p.line)
            .kid(
                press(p)
                    .wide()
                    .justify(JustifyContent::FLEX_START)
                    .gap(9.)
                    .pad(9.)
                    .px(13.)
                    .ink(p.muted)
                    .hover(|skin| {
                        skin.fill(p.raised).ink(p.ink);
                    })
                    .kids([orb(20.), text(words), space(), icon(Symbol::ArrowNe, 14.)])
                    .on(CalendarAction::Plan),
            )
    });
    let column = col()
        .align(AlignItems::STRETCH)
        .fill(p.list)
        .clip()
        .kid(list)
        .maybe(foot);
    if room.narrow {
        column.grow()
    } else {
        column.w(room.list()).fixed().border_r(1., p.line)
    }
}

/// The month, the way to other weeks and the days of this one.
fn week_head<'a>(p: &'static Palette, page: &'a Calendar) -> Part<'a> {
    let tight = page.room.tight() && !page.room.narrow;
    let step = |symbol, label: &str, there: bool, weeks| {
        btn_icon(p, Look::Plain, symbol, 16., label)
            .w(26.)
            .min_h(28.)
            .disabled(!there)
            .on(CalendarAction::Week(weeks))
    };
    let size = if tight { 13. } else { 14. };
    let head = row().gap(1.).mb(10.).kids([
        strong(p, &page.month).px(size),
        space(),
        // The tab with the same word is another control.
        btn(p, Look::Quiet, "Today")
            .label("Show today")
            .on(CalendarAction::Today),
        step(Symbol::Left, "Previous week", page.back, -1),
        step(Symbol::Right, "Next week", page.forth, 1),
    ]);
    let days = page.days.iter().map(|day| {
        let (ink, quiet) = if day.chosen {
            (Color32::WHITE, Color32::WHITE)
        } else {
            (p.ink, p.muted)
        };
        let mark = match (day.busy, day.chosen) {
            (false, _) => Color32::TRANSPARENT,
            (true, true) => Color32::WHITE,
            (true, false) => p.accent,
        };
        press(p)
            .css(|css| {
                css.flex_direction = taffy::prelude::FlexDirection::Column;
                css.justify_self = None;
            })
            .gap(4.)
            .pad((5., 0., 4.))
            .when(day.chosen, |el| el.fill(p.btn).hover(|_| {}))
            .kids([
                small(p, &day.short).px(11.).ink(quiet),
                text(&day.number).font(size, 610).ink(ink),
                block().square(4.).fixed().radius(2.).fill(mark),
            ])
            .label(format!("{} {}", day.short, day.number))
            .tip(&day.label)
            .selected(day.chosen)
            .on(CalendarAction::Day(day.day))
    });
    let listed = page.form == Form::Week;
    block()
        .pad((13., if tight { 10. } else { 17. }, 17.))
        .border_b(1., p.line)
        .kid(head)
        .kid(if listed {
            small(p, &page.span)
        } else {
            grid([fr(1.), fr(1.), fr(1.), fr(1.), fr(1.), fr(1.), fr(1.)])
                .gap(2.)
                .kids(days)
        })
}

/// `button.warning.box-link`.
fn warning_link<'a>(p: &'static Palette) -> Part<'a> {
    full(press(p))
        .m((15., 12., 0.))
        .pad(12.)
        .radius(9.)
        .fill(p.warn_bg)
        .ink(p.warn)
        .px(12.)
        .line(1.55)
}

fn empty_list<'a>(p: &'static Palette) -> Part<'a> {
    col()
        .gap(10.)
        .align(AlignItems::CENTER)
        .pad((40., 17.))
        .text_align(Align::Center)
        .px(13.)
        .line(1.6)
        .ink(p.muted)
}

/// `.eventrow`.
fn event<'a>(p: &'static Palette, row: &'a Row) -> Part<'a> {
    let [hour, half] = &row.time;
    let when = col()
        .align(AlignItems::END)
        .w(39.)
        .fixed()
        .mr(2.)
        .font(13., 555)
        .line(1.45)
        .tabular()
        .nowrap()
        .ink(p.muted)
        .kids([text(hour), text(half).font(10.5, 450)]);
    let state = row.state.as_ref();
    let about = block()
        .grow()
        .kid(text(&row.title).font(14., 590).line(1.4).ink(p.ink))
        .kid(
            self::row()
                .mt(5.)
                .font(12., 450)
                .line(1.45)
                .ink(p.muted)
                .kids([
                    badge(p, row.account.color, &row.account.name),
                    text(&row.length),
                ]),
        )
        .maybe(state.map(|(ink, words)| small(p, words).ink(*ink).pad((3., 0., 0.))));
    let edge = if row.chosen {
        p.accent_line.gamma_multiply(0.76)
    } else {
        Color32::TRANSPARENT
    };
    full(press(p))
        .m((2., 9.))
        .pad((14., 11.))
        .gap(11.)
        .radius(10.)
        .border(1., edge)
        .justify(JustifyContent::FLEX_START)
        .align(AlignItems::START)
        .kids([
            when,
            block()
                .w(3.)
                .fixed()
                .min_h(38.)
                .radius(1.5)
                .fill(row.rule)
                .align_self(AlignSelf::STRETCH),
            about,
        ])
        .hover(|skin| {
            skin.fill(p.raised);
        })
        .when(row.chosen, |el| el.fill(p.picked).hover(|_| {}))
        .selected(row.chosen)
        .label(format!("{} · {}", row.title, row.time.join(" ")))
        .on(CalendarAction::Open(row.at))
}

/// What the page shows beside the list.
fn detail<'a>(
    p: &'static Palette,
    page: &'a Calendar,
    typed: &'a mut MeetingText,
    focused: Option<CalendarField>,
) -> Part<'a> {
    let room = page.room;
    let width = if room.narrow {
        room.width
    } else {
        room.width - room.list()
    };
    let pane = Pane::new(room, width, false);
    if let Some(one) = &page.meeting {
        return pane.meeting(p, one, typed, focused).grow();
    }
    let body = if page.connected {
        // Nothing opens by itself during a search, or when several calendars
        // have the only meeting.
        let words = if page.sections.is_empty() && page.search != Some(true) {
            "There’s nothing on this calendar for this day."
        } else {
            "Choose a meeting to see its details."
        };
        let plan = page
            .add
            .then(|| btn(p, Look::Soft, "Plan a meeting").on(CalendarAction::New));
        empty(p, icon(Symbol::Calendar2, 29.), &page.date, words).maybe(plan)
    } else {
        connect(p, page)
    };
    col()
        .align(AlignItems::STRETCH)
        .grow()
        .clip()
        .fill(p.paper)
        .kids([pane.top(p, false, [text("Calendar")]), body])
}

/// `<Connect kind="cal">`.
fn connect<'a>(p: &'static Palette, page: &'a Calendar) -> Part<'a> {
    if page.phone {
        return empty(
            p,
            icon(Symbol::Lock, 29.),
            "No shared calendar",
            "Check the connection and phone access on your desktop.",
        )
        .kid(btn(p, Look::Soft, "Shared connections").on(CalendarAction::Connections));
    }
    let words = page.problem.as_deref();
    empty(
        p,
        orb(52.),
        "Connect your calendar",
        words.unwrap_or("Choose an account to use with Geni across your devices."),
    )
    .kids([
        btn_of(
            p,
            Look::Primary,
            [text("Find with Geni"), icon(Symbol::ArrowRight, 17.)],
        )
        .mt(8.)
        .on(CalendarAction::FindAgent),
        btn(p, Look::Text, "Manage connections").on(CalendarAction::Connections),
    ])
}
