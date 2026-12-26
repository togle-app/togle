//! What needs an answer, what is on the calendar and what runs where.
use crate::{
    pages::goals::{self, Card, GoalAct},
    theme::Palette,
    ui::Symbol,
    view::{self, *},
};
use egui::{Color32, Id};
use taffy::prelude::{
    AlignItems, AlignSelf, FlexWrap, JustifyContent, fr, length, minmax, percent,
};

pub mod attention;
pub mod day;
pub mod heard;
pub mod notices;

/// What someone did on the page. Texts are the keys that the caller gave.
#[derive(Clone, Debug, PartialEq)]
pub enum TodayAction {
    /// Opens or closes a request.
    Toggle(String),
    /// Presses one of the buttons of a request.
    Request(String, usize),
    /// Opens the session that a request reports on.
    Proof(String),
    Finished(usize),
    /// Shows the goals from before today, or the next part of them.
    Earlier,
    EarlierGoal(usize),
    Event(String),
    Calendar,
    Prepare,
    Devices,
    Device(String),
    Session(String),
    NewTask,
    Settings,
    /// The buttons at the top of the phone.
    Sessions,
    Geni,
    /// Opens the conversation from the box to write in.
    Ask,
    /// Plans a goal without words yet.
    Plan,
    /// Sends what is written in the box.
    Send,
    /// Empties the box.
    Clear,
    /// Opens or closes the list of what runs.
    Runs,
    /// A button of the card of a goal, by the key of its plan.
    Goal(String, GoalAct),
}

/// What the button of the box to write in does with the words in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Does {
    #[default]
    Ask,
    Plan,
    NewTask,
    Schedule,
    Work,
}

/// The box to write in, at the top of the page.
pub struct Composer {
    /// "Geni", or the name that someone gave it.
    pub name: String,
    pub does: Does,
    /// A goal can be planned from here. A phone can't do that yet.
    pub plans: bool,
    /// The computer of Geni, while nobody can ask it from here.
    pub away: Option<String>,
}

pub struct Today {
    /// Shorter in a narrow window: "Tue, Sep 15".
    pub date: String,
    pub clock: String,
    /// "Good morning, Alex"
    pub greeting: String,
    /// "8 things need you"
    pub count: String,
    /// "Team standup in 15 min", and the key of that meeting.
    pub next: Option<(String, String)>,
    /// None while the open panel of Geni is the place to write.
    pub composer: Option<Composer>,
    /// The goals that run or wait to be looked at.
    pub goals: Vec<Card>,
    pub requests: Vec<Request>,
    /// The key of the request that shows its text.
    pub open: Option<String>,
    /// What is done, and whether it has an answer.
    pub finished: Vec<String>,
    /// The goals that were finished before today.
    pub earlier: Option<EarlierGoals>,
    pub events: Vec<Event>,
    pub machines: Vec<Machine>,
    /// "3 active"
    pub active: String,
    /// The list of what runs is open.
    pub runs: bool,
    /// The window has no sidebar, because it is narrow or a phone.
    pub narrow: bool,
    /// It shows on a phone, where Geni has no button of its own.
    pub phone: bool,
    /// A desktop window with little height, which shows more at once.
    pub short: bool,
}

#[derive(Clone)]
pub enum EarlierGoals {
    /// There are some, and nobody asked for them.
    Offered,
    Shown {
        goals: Vec<PastGoal>,
        more: bool,
        reading: bool,
    },
}

#[derive(Clone)]
pub struct PastGoal {
    pub title: String,
    /// "Yesterday"
    pub when: String,
    /// Someone marked it done. The others were stopped.
    pub done: bool,
}

#[derive(Clone)]
pub struct Request {
    pub key: String,
    pub mark: Mark,
    pub title: String,
    pub detail: String,
    /// How far its checks are, and whether all of them passed.
    pub check: Option<(String, bool)>,
    pub text: String,
    /// Why nobody can answer it now.
    pub problem: Option<String>,
    pub proof: Option<(State, String)>,
    pub buttons: Vec<Answer>,
}

#[derive(Clone)]
pub enum Mark {
    Face(String, Color32),
    State(State),
    Plug,
}

#[derive(Clone)]
pub struct Answer {
    pub look: Look,
    pub words: String,
    /// It leads to another page.
    pub leads: bool,
    pub enabled: bool,
}

pub struct Event {
    pub key: String,
    pub time: String,
    pub title: String,
    pub detail: String,
    /// The color of its account.
    pub color: Color32,
}

pub struct Machine {
    pub key: String,
    pub symbol: Symbol,
    pub name: String,
    pub detail: String,
    pub sessions: Vec<Running>,
}

pub struct Running {
    pub key: String,
    pub title: String,
    pub state: State,
    pub phase: f32,
}

type Part<'a> = El<'a, TodayAction>;

/// The box to write in.
pub fn composer_field() -> Id {
    Id::new("today-composer")
}

/// `width` is the one of the whole page, also when a scroll bar takes some.
/// `draft` is what someone writes in the box.
pub fn today<'a>(
    p: &'static Palette,
    page: &'a Today,
    draft: &'a mut String,
    focused: bool,
    width: f32,
) -> Part<'a> {
    let cq = width / 100.;
    let (single, narrow) = (width <= 860., width <= 545.);
    let sides = if narrow {
        let x = if width <= 365. { 11. } else { 15. };
        (10., x, 32.)
    } else {
        let top = if page.short {
            19.
        } else {
            clamp(20., 3.1 * cq, 36.)
        };
        (top, clamp(25., 4. * cq, 56.), 52.)
    };
    let columns = if single {
        grid([minmax(length(0.), fr(1.))])
    } else {
        grid([
            minmax(length(0.), fr(1.)),
            minmax(length(243.), percent(0.31)),
        ])
    };
    let queue = block()
        .min_w(0.)
        .kid(heading(p, page, width))
        .maybe(composer(p, page, draft, focused, width))
        .kids(page.goals.iter().map(|one| {
            goals::card(p, one, width, page.short)
                .map(|act| TodayAction::Goal(one.key.clone(), act))
        }))
        .kid(queue(p, page, width));
    block().id("today").scroll().fill(p.paper).kid(
        block()
            .max_w(1200.)
            .centered()
            .pad(sides)
            .kid(stamp(p, page, width))
            .kid(
                columns
                    .gap(clamp(22., 4.3 * cq, 48.))
                    .align(AlignItems::START)
                    .kids([queue, side(p, page, width)]),
            ),
    )
}

fn stamp<'a>(p: &'static Palette, page: &'a Today, width: f32) -> Part<'a> {
    let tool = |symbol, size, label: &str, action| {
        btn_icon(p, Look::Plain, symbol, size, label)
            .w(36.)
            .min_h(36.)
            .ink(p.accent)
            .hover(|skin| skin.fill = p.strong)
            .on(action)
    };
    let size = if width <= 545. { 12. } else { 13. };
    let el = row().font(size, 530).ink(p.muted).kids([
        icon(Symbol::Sun, 17.).ink(p.accent),
        text(&page.date),
        space(),
    ]);
    if !page.narrow {
        return el.kid(text(&page.clock));
    }
    el.gap(4.)
        .kids([
            tool(Symbol::Both, 16., "Devices", TodayAction::Devices),
            tool(Symbol::Settings, 16., "Settings", TodayAction::Settings),
            tool(
                Symbol::Terminal,
                19.,
                "Browse sessions",
                TodayAction::Sessions,
            ),
        ])
        .kid_if(page.phone, || mobile_geni(p).on(TodayAction::Geni))
}

/// The greeting, how much waits and the next meeting.
fn heading<'a>(p: &'static Palette, page: &'a Today, width: f32) -> Part<'a> {
    let (single, narrow) = (width <= 860., width <= 545.);
    let (size, spacing) = if narrow {
        (27., -0.7)
    } else if page.short {
        (31., -1.25)
    } else {
        (clamp(29., 0.0355 * width, 38.), -1.25)
    };
    let next = page.next.as_ref().map(|(words, key)| {
        [
            text("·"),
            press(p)
                .weight(500)
                .ink(p.accent)
                .radius(3.)
                .kid(text(words))
                .hover(|skin| {
                    skin.fill(Color32::TRANSPARENT);
                })
                .id("today-next")
                .on(TodayAction::Event(key.clone())),
        ]
    });
    let line = row()
        .css(|css| css.flex_wrap = FlexWrap::Wrap)
        .align(AlignItems::BASELINE)
        .gaps(3., 6.)
        .mt(if narrow { 4. } else { 6. })
        .px(if narrow { 12. } else { 13. })
        .line(if narrow { 1.5 } else { 1.6 })
        .ink(p.muted)
        .kid(text(&page.count))
        .kids(next.into_iter().flatten());
    block()
        .m(if narrow {
            (5., 0., 13.)
        } else if page.short {
            (7., 0., 14.)
        } else if single {
            (11., 0., 16.)
        } else {
            (11., 0., 20.)
        })
        .kid(h1(p, &page.greeting).px(size).spacing(spacing))
        .kid(line)
}

/// Where someone asks Geni, or starts the plan of a goal.
fn composer<'a>(
    p: &'static Palette,
    page: &'a Today,
    draft: &'a mut String,
    focused: bool,
    width: f32,
) -> Option<Part<'a>> {
    let one = page.composer.as_ref()?;
    let narrow = width <= 545.;
    let frame = |el: Part<'a>| {
        el.gap(if narrow { 5. } else { 8. })
            .pad(if narrow {
                (6., 8.)
            } else if page.short {
                (5., 11.)
            } else {
                (8., 11.)
            })
            .min_h(if narrow || page.short { 51. } else { 58. })
            .mb(if narrow || page.short { 14. } else { 19. })
            .radius(if narrow { 13. } else { 15. })
            .fill(p.field)
            .border(1., if focused { p.accent } else { p.border })
            .shadow(
                0.,
                3.,
                10.,
                0.,
                veil(Color32::from_rgb(0x08, 0x0e, 0x25), 0x0b),
            )
    };
    if let Some(computer) = &one.away {
        let words = format!("{} is unavailable on {computer}", one.name);
        let el = frame(press(p))
            .wide()
            .ink(p.muted)
            .kid(orb(28.))
            .kid(text(words).px(12.).weight(450).line(1.45))
            .kid(icon(Symbol::Right, 17.));
        return Some(el.id("today-away").on(TodayAction::Ask));
    }
    let written = !draft.trim().is_empty();
    let hint = if page.narrow {
        format!("Ask {}…", one.name)
    } else {
        format!("Ask {} to plan, schedule or do a task…", one.name)
    };
    let small = width <= 365.;
    let orb_size = if page.narrow { 29. } else { 34. };
    let ask = press(p)
        .square(orb_size)
        .fixed()
        .radius(orb_size / 2.)
        .hover(|_| {})
        .label("Open conversation")
        .kid(orb(orb_size))
        .id("today-orb")
        .on(TodayAction::Ask);
    let field = block().grow().min_w(0.).pad((7., 0.)).kid(entry(
        p,
        Entry {
            id: composer_field(),
            name: "Ask Geni or give your agents a goal".into(),
            hint,
            text: draft,
            size: if narrow { 13. } else { 14. },
            ink: p.body,
            lines: false,
            secret: false,
            limit: 440,
        },
    ));
    let clear = written.then(|| {
        btn_icon(p, Look::Quiet, Symbol::SmallX, 16., "Clear request")
            .id("today-clear")
            .on(TodayAction::Clear)
    });
    let plan_look = |el: Part<'a>| {
        el.min_h(32.)
            .px(if narrow { 12. } else { 12.5 })
            .pad(if narrow { (6., 9.) } else { (7., 10.) })
            .gap(if narrow { 5. } else { 7. })
    };
    let action = if written {
        let symbol = match one.does {
            Does::Plan => Symbol::Branch,
            Does::Schedule => Symbol::Clock,
            Does::NewTask | Does::Work | Does::Ask => Symbol::ArrowUp,
        };
        let words = match one.does {
            Does::Plan => "Review plan".to_owned(),
            Does::NewTask => "New task".to_owned(),
            Does::Schedule => "Schedule".to_owned(),
            Does::Work => "Start work".to_owned(),
            Does::Ask => format!("Ask {}", one.name),
        };
        let el = if page.narrow {
            btn_icon(p, Look::Send, symbol, 16., "Submit to Geni")
        } else {
            plan_look(btn_with(p, Look::Primary, symbol, words))
        };
        Some(
            el.label("Submit to Geni")
                .id("today-send")
                .on(TodayAction::Send),
        )
    } else if one.plans {
        let el = if small {
            btn(p, Look::Soft, "Plan a goal")
        } else {
            btn_with(p, Look::Soft, Symbol::Branch, "Plan a goal")
        };
        Some(plan_look(el).id("today-plan").on(TodayAction::Plan))
    } else {
        None
    };
    let el = frame(row()).when(focused, |el| el.shadow(0., 0., 0., 3., p.glow));
    Some(el.kid(ask).kid(field).maybe(clear).maybe(action))
}

/// A title over a part of the page, with what stands at its end.
fn title<'a>(p: &'static Palette, words: &str, width: f32, end: Part<'a>) -> Part<'a> {
    let size = if width <= 545. { 14. } else { 14.5 };
    row()
        .h(38.)
        .mb(7.)
        .kids([h3(p, words).px(size).spacing(-0.25).grow(), end])
}

fn queue<'a>(p: &'static Palette, page: &'a Today, width: f32) -> Part<'a> {
    let head = title(p, "Needs your attention", width, small(p, "All accounts"));
    let head = head.when(width <= 545., |el| el.mb(4.));
    let mut after = false;
    let requests = page.requests.iter().map(|one| {
        let open = page.open.as_ref() == Some(&one.key);
        let el = request(p, one, open, after, width);
        after = open;
        el
    });
    let none = || {
        para("Replies, reviews and questions appear here.")
            .px(13.)
            .ink(p.muted)
    };
    block()
        .kid(head)
        .kids(requests)
        .kid_if(page.requests.is_empty(), none)
        .maybe(finished(p, page))
        .maybe(page.earlier.as_ref().map(|goals| earlier(p, goals)))
}

fn request<'a>(
    p: &'static Palette,
    one: &'a Request,
    open: bool,
    after: bool,
    width: f32,
) -> Part<'a> {
    let narrow = width <= 545.;
    let mark = match &one.mark {
        Mark::Face(letters, tone) => avatar(letters, *tone, 32.),
        Mark::State(state) => circle(match state {
            State::Waiting => (p.warn_bg, p.warn),
            State::Ready => (p.ok_bg, p.accent),
            _ => (p.tint, p.accent),
        })
        .kid(state_mark(p, *state, 17., 0.)),
        Mark::Plug => circle((p.warn_bg, p.warn)).kid(icon(Symbol::Plug, 17.)),
    };
    let line = press(p)
        .wide()
        .justify(JustifyContent::FLEX_START)
        .gap(if narrow { 10. } else { 13. })
        .pad(match (open, narrow) {
            (false, false) => (15., 10., 15.),
            (false, true) => (13., 4., 13.),
            (true, false) => (17., 16., 9.),
            (true, true) => (12., 11., 9.),
        })
        .ink(p.muted)
        .hover(|skin| {
            skin.fill(p.raised).ink(p.ink);
        })
        .kids([
            mark,
            block().grow().kids([
                strong(p, &one.title)
                    .font(if narrow { 13. } else { 14. }, 565)
                    .line(1.4),
                small(p, &one.detail)
                    .px(if narrow { 11.5 } else { 12. })
                    .line(1.38)
                    .mt(4.),
            ]),
        ])
        .maybe(
            one.check
                .as_ref()
                .filter(|_| width > 355.)
                .map(|(words, all)| {
                    text(words)
                        .px(11.)
                        .tabular()
                        .nowrap()
                        .pad((3., 6.))
                        .radius(5.)
                        .fill(p.field)
                        .ink(if *all { p.ok } else { p.accent })
                }),
        )
        .kid(icon(if open { Symbol::Up } else { Symbol::Chevron }, 15.))
        .label(format!("{} {}", one.title, one.detail))
        .selected(open)
        .on(TodayAction::Toggle(one.key.clone()));
    let el = block().kid(line);
    if !open {
        let edge = if after { Color32::TRANSPARENT } else { p.line };
        return el.border_t(1., edge);
    }
    el.border(1., p.border)
        .radius(13.)
        .fill(p.raised)
        .mb(9.)
        .kid(answers(p, one, narrow))
}

fn circle<'a>((fill, ink): (Color32, Color32)) -> Part<'a> {
    flex()
        .center()
        .square(32.)
        .fixed()
        .radius(16.)
        .fill(fill)
        .ink(ink)
}

fn answers<'a>(p: &'static Palette, one: &'a Request, narrow: bool) -> Part<'a> {
    let buttons = one.buttons.iter().enumerate().map(|(index, answer)| {
        btn(p, answer.look, &answer.words)
            .words(Wrap::Normal)
            .max_w_part(1.)
            .px(if narrow { 12. } else { 12.5 })
            .min_h(if narrow { 36. } else { 33. })
            .pad((6., if narrow { 8. } else { 10. }))
            .kid_if(answer.leads, || icon(Symbol::ArrowRight, 14.))
            .when(narrow, |el| {
                let full = answer.look == Look::Text;
                el.css(|css| {
                    css.flex_grow = 1.;
                    css.flex_shrink = 1.;
                    if full {
                        css.flex_basis = percent(1.);
                    }
                })
            })
            .disabled(!answer.enabled)
            .on(TodayAction::Request(one.key.clone(), index))
    });
    block()
        .pad(if narrow {
            (1., 12., 12., 12.)
        } else {
            (0., 18., 19., 61.)
        })
        .kid(
            para(&one.text)
                .px(if narrow { 13. } else { 14. })
                .ink(p.body)
                .mb(if narrow { 10. } else { 14. }),
        )
        .maybe(
            one.problem
                .as_ref()
                .map(|words| small(p, words).ink(p.warn).mb(10.)),
        )
        .maybe(one.proof.as_ref().map(|(state, words)| {
            press(p)
                .gap(6.)
                .px(12.)
                .ink(p.accent)
                .mb(13.)
                .kids([
                    state_mark(p, *state, 17., 0.),
                    text(words),
                    icon(Symbol::ArrowNe, 13.),
                ])
                .on(TodayAction::Proof(one.key.clone()))
        }))
        .kid(row().wrap().gap(7.).kids(buttons))
}

fn finished<'a>(p: &'static Palette, page: &'a Today) -> Option<Part<'a>> {
    if page.finished.is_empty() {
        return None;
    }
    let lines = page.finished.iter().enumerate().map(|(index, words)| {
        press(p)
            .pad((9., 4.))
            .px(13.)
            .kids([icon(Symbol::CheckCircle, 17.).ink(p.ok), text(words)])
            .on(TodayAction::Finished(index))
    });
    let title = h3(p, "Done today").px(14.5).spacing(-0.25);
    Some(
        block()
            .pad((22., 0., 0.))
            .mt(13.)
            .border_t(1., p.line)
            .kid(title)
            .kids(lines),
    )
}

fn earlier<'a>(p: &'static Palette, goals: &'a EarlierGoals) -> Part<'a> {
    let show = |reading| view::earlier(p, "goals", reading, false, TodayAction::Earlier).mt(8.);
    let EarlierGoals::Shown {
        goals,
        more,
        reading,
    } = goals
    else {
        return show(false).mt(13.);
    };
    let lines = goals.iter().enumerate().map(|(index, goal)| {
        let (symbol, tone, label) = match goal.done {
            true => (Symbol::CheckCircle, p.ok, "Done"),
            false => (Symbol::Stop, p.muted, "Stopped"),
        };
        press(p)
            .wide()
            .pad((9., 4.))
            .px(13.)
            .label(format!("{label}: {}", goal.title))
            .kids([
                icon(symbol, 17.).ink(tone),
                text(&goal.title).grow(),
                small(p, &goal.when).px(11.5).no_shrink(),
            ])
            .on(TodayAction::EarlierGoal(index))
    });
    let title = h3(p, "Earlier goals").px(14.5).spacing(-0.25);
    let last = (*more || *reading).then(|| show(*reading));
    block()
        .pad((22., 0., 0.))
        .mt(13.)
        .border_t(1., p.line)
        .kid(title)
        .kids(lines)
        .maybe(last)
}

fn side<'a>(p: &'static Palette, page: &'a Today, width: f32) -> Part<'a> {
    let (single, narrow) = (width <= 860., width <= 545.);
    let events = page.events.iter().map(|event| {
        press(p)
            .wide()
            .gap(8.)
            .pad((10., 4.))
            .hover(|skin| {
                skin.fill(p.raised).ink(p.ink);
            })
            .kids([
                time(p, event.time.replace(' ', "\u{a0}"))
                    .w(60.)
                    .fixed()
                    .px(11.)
                    .line_px(20.)
                    .align_self(AlignSelf::FLEX_START),
                block()
                    .grow()
                    .border_l(2., event.color)
                    .pad((0., 0., 0., 11.))
                    .kids([
                        strong(p, &event.title).font(13., 565).line(1.4),
                        small(p, &event.detail).px(11.5).line(1.38).mt(4.),
                    ]),
            ])
            .id(("today-event", event.key.as_str()))
            .on(TodayAction::Event(event.key.clone()))
    });
    let next = if page.events.is_empty() {
        "Check my agenda"
    } else {
        "Prepare for the next meeting"
    };
    let next = row()
        .m((15., 0., if single { 6. } else { 23. }))
        .pad((0., 0., 23.))
        .border_b(1., p.line)
        .kids([
            orb(22.),
            press(p)
                .px(12.5)
                .ink(p.accent)
                .kids([text(next), icon(Symbol::ArrowRight, 14.)])
                .id("today-prepare")
                .on(TodayAction::Prepare),
        ]);
    let whole = |el: Part<'a>| {
        el.css(|css| {
            css.grid_column = taffy::prelude::Line {
                start: taffy::prelude::line(1),
                end: taffy::prelude::line(-1),
            };
        })
    };
    let el = if narrow {
        block()
    } else if single {
        grid([fr(1.), fr(1.)]).gaps(3., 12.)
    } else {
        block()
            .border_l(1., p.line)
            .pad((0., 0., 0., clamp(18., 0.026 * width, 32.)))
            .mt(16.)
    };
    let calendar = btn_icon(p, Look::Quiet, Symbol::ArrowNe, 16., "Open calendar")
        .w(28.)
        .min_h(28.)
        .id("today-calendar")
        .on(TodayAction::Calendar);
    let none = || small(p, "No upcoming meetings on the available calendars.").line(1.6);
    el.kid(whole(title(p, "On your calendar", width, calendar)))
        .kids(events)
        .kid_if(page.events.is_empty(), || whole(none()))
        .kid(whole(next))
        .maybe(runs(p, page).map(whole))
        .kid(
            whole(btn_with(p, Look::Text, Symbol::Plus, "New task"))
                .css(|css| css.justify_self = Some(AlignSelf::START))
                .align_self(AlignSelf::START)
                .id("today-new-task")
                .on(TodayAction::NewTask),
        )
}

/// What runs, which shows when someone opens it.
fn runs<'a>(p: &'static Palette, page: &'a Today) -> Option<Part<'a>> {
    if page.machines.is_empty() {
        return None;
    }
    let title = if page.machines.len() > 1 {
        "Running on your devices"
    } else {
        "Running here"
    };
    let chevron = if page.runs {
        Symbol::Up
    } else {
        Symbol::Chevron
    };
    let summary = press(p)
        .wide()
        .justify(JustifyContent::FLEX_START)
        .gap(8.)
        .min_h(36.)
        .ink(p.ink)
        .hover(|skin| {
            skin.fill(Color32::TRANSPARENT).ink(p.accent);
        })
        .kids([
            text(title).font(14., 600).spacing(-0.2).grow(),
            small(p, &page.active).font(12., 480),
            icon(chevron, 15.).ink(p.accent),
        ])
        .id("today-runs")
        .selected(page.runs)
        .on(TodayAction::Runs);
    let list = page.runs.then(|| {
        block()
            .kids(page.machines.iter().map(|machine| activity(p, machine)))
            .kid(
                btn_with(p, Look::Text, Symbol::ArrowNe, "All devices")
                    .css(|css| css.align_self = Some(AlignSelf::START))
                    .id("today-devices")
                    .on(TodayAction::Devices),
            )
    });
    Some(block().mb(12.).kid(summary).maybe(list))
}

fn activity<'a>(p: &'static Palette, machine: &'a Machine) -> Part<'a> {
    let line = || {
        press(p)
            .wide()
            .justify(JustifyContent::FLEX_START)
            .align(AlignItems::CENTER)
            .gap(9.)
            .px(12.5)
            .pad((6., 4.))
            .ink(p.muted)
            .hover(|skin| {
                skin.fill(p.raised).ink(p.ink);
            })
    };
    let sessions = machine.sessions.iter().map(|session| {
        line()
            .pad((6., 4., 6., 17.))
            .kids([
                flex().center().w(17.).fixed().kid(state_mark(
                    p,
                    session.state,
                    15.,
                    session.phase,
                )),
                text(&session.title).ellipsis(),
            ])
            .on(TodayAction::Session(session.key.clone()))
    });
    block()
        .mb(13.)
        .kid(
            line()
                .kids([
                    icon(machine.symbol, 15.),
                    strong(p, &machine.name),
                    space(),
                    small(p, &machine.detail),
                ])
                .on(TodayAction::Device(machine.key.clone())),
        )
        .kids(sessions)
}
