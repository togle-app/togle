//! The panel of Geni in the states of the design.
use crate::{Shot, Studio, desk, phone, sample, sized};
use eframe::egui::{Id, Rect, Ui, pos2, vec2};
use togle_native_terminal::{
    pages::{
        accounts::{Area, AreaLine, area_label},
        geni::*,
    },
    theme::Palette,
    ui::{AgentMark, GeniMark, Symbol},
    view::{self, El, Look, State},
};

/// Where the panel of a picture is, and what lies behind it.
#[derive(Clone, Copy)]
pub enum Place {
    /// Beside a page, this wide.
    Beside(f32),
    /// Over a page, which is dimmed.
    Over,
    /// The whole window below the title bar, or the whole phone.
    Full,
}

/// Draws a panel where the design has it.
pub fn panel(
    studio: &Studio,
    shot: Shot,
    place: Place,
    build: impl for<'a> Fn(&'static Palette, &'a mut String) -> Geni<'a, ()>,
) {
    let [width, height] = shot.size;
    let top = match shot.phone {
        true => 1.,
        false if height <= 660. => 40.,
        false => 46.,
    };
    let whole = Rect::from_min_max(pos2(0., top), pos2(width, height));
    let mut draft = String::new();
    studio.shot(shot, |ctx| {
        view::page(ctx, |ui| {
            // The pictures of the design show everything at rest.
            ui.style_mut().animation_time = 0.;
            // The question in view starts at its own place, without a gap.
            ui.spacing_mut().item_spacing = vec2(0., 0.);
            let p = view::colors(ui);
            draft.clear();
            let page = build(p, &mut draft);
            let rect = match place {
                Place::Beside(wide) => whole.with_min_x(width - wide),
                Place::Over => whole.with_min_x(width - 410.),
                Place::Full => whole,
            };
            if matches!(place, Place::Over) {
                ui.painter().rect_filled(whole, 0, p.veil);
            }
            show(ui, p, rect, place, page, height);
        });
    });
}

fn show(
    ui: &mut Ui,
    p: &'static Palette,
    rect: Rect,
    place: Place,
    page: Geni<'_, ()>,
    window: f32,
) {
    let edge = if matches!(place, Place::Full) { 0. } else { 1. };
    let room = Room {
        width: rect.width() - edge,
        height: rect.height(),
        window,
        narrow: view::narrow(ui.ctx()),
    };
    let line = Rect::from_min_size(rect.min, vec2(edge, rect.height()));
    ui.painter().rect_filled(line, 0, p.line);
    view::show(ui, rect.with_min_x(rect.left() + edge), geni(p, page, room));
    if matches!(place, Place::Beside(_)) {
        grip(ui.painter(), rect, p.border);
    }
}

/// The box to write in, with what the design writes below it.
pub fn compose<'a>(draft: &'a mut String, hint: &str) -> Compose<'a> {
    Compose {
        id: Id::new("sample-draft"),
        draft,
        rows: 1,
        hint: hint.to_owned(),
        focused: false,
        lead: Lead::Tools,
        meeting: Some(Meeting { without: None }),
        clears: false,
        talk: None,
        send: Send::Empty,
        note: "Preview · Sample responses and actions".to_owned(),
    }
}

fn computer(name: &str, online: bool) -> Head {
    Head::Computer {
        symbol: if name == "VEGA" {
            Symbol::Server
        } else {
            Symbol::Monitor
        },
        name: name.to_owned(),
        online,
        standing: if online { "Connected" } else { "Offline" }.to_owned(),
    }
}

pub fn page<'a>(head: Head, body: Body<'a, ()>) -> Geni<'a, ()> {
    Geni {
        name: "Geni".to_owned(),
        manage: false,
        mark: GeniMark::Online { turning: true },
        head,
        body,
    }
}

/// The words before the first question, by what is open beside the panel.
pub fn welcome(title: &str, text: &str, all: &[(Symbol, &str)], extra: usize) -> Welcome {
    Welcome {
        tasks: false,
        title: title.to_owned(),
        text: text.to_owned(),
        suggestions: all
            .iter()
            .map(|(symbol, words)| Suggestion {
                symbol: *symbol,
                words: (*words).to_owned(),
            })
            .collect(),
        extra,
    }
}

/// Before any agent reads mail or a calendar.
fn fresh() -> Welcome {
    let all = [
        (Symbol::Plug, "Connect my inbox and calendar"),
        (Symbol::Tasks, "Show me active tasks"),
        (Symbol::Terminal, "Open a terminal"),
    ];
    let text = "Ask about your work or connect an account.";
    welcome("What can I set up?", text, &all, 0)
}

/// `context` is None without a page to talk about, and holds None after
/// someone left it out. `decisions` is None on a phone.
pub fn talk<'a>(
    context: Option<Option<&str>>,
    decisions: Option<usize>,
    turns: Vec<Turn<'a, ()>>,
    compose: Compose<'a>,
) -> Body<'a, ()> {
    let compose = Compose {
        clears: decisions.is_some() && !turns.is_empty(),
        ..compose
    };
    Body::Talk(Talk {
        above: context
            .map(|title| Above::Context(title.map(str::to_owned)))
            .into_iter()
            .collect(),
        trail: Vec::new(),
        welcome: fresh(),
        earlier: None,
        older: false,
        reveal: !turns.is_empty(),
        turns,
        notes: Vec::new(),
        notices: decisions.map(|decisions| Notices {
            decisions,
            unseen: true,
        }),
        compose,
    })
}

pub fn turn<'a>(question: &str, parts: Vec<Part<'a, ()>>) -> Turn<'a, ()> {
    Turn {
        question: Some(question.to_owned()),
        answer: Answer::Open(parts),
        copy: false,
    }
}

fn row<'a>(mark: Mark, title: &str, detail: &str, strong: bool, arrow: f32) -> Part<'a, ()> {
    Part::Row(Row {
        mark,
        title: title.to_owned(),
        strong,
        detail: detail.to_owned(),
        end: End::Arrow(arrow),
        press: (),
    })
}

fn choice<'a>(who: &str, title: &str, detail: &str) -> Part<'a, ()> {
    let mark = Mark::Choice(who.to_owned(), sample::tone(who));
    row(mark, title, detail, false, 15.)
}

fn mail<'a>(who: &str, title: &str, detail: &str) -> Part<'a, ()> {
    let mark = Mark::Face(who.to_owned(), sample::tone(who));
    row(mark, title, detail, true, 14.)
}

fn event<'a>(time: &str, title: &str, detail: &str) -> Part<'a, ()> {
    row(Mark::Time(time.to_owned()), title, detail, false, 14.)
}

fn step<'a>(words: &str, symbol: Symbol, size: f32) -> Part<'a, ()> {
    Part::Step(Step {
        words: words.to_owned(),
        symbol,
        size,
        press: (),
    })
}

pub fn button<'a>(look: Look, words: &str) -> Part<'a, ()> {
    Part::Button(Button::new(look, words, ()))
}

pub fn button_with<'a>(look: Look, symbol: Symbol, words: &str) -> Part<'a, ()> {
    Part::Button(Button::new(look, words, ()).lead(symbol))
}

pub fn title<'a>(words: &str) -> Part<'a, ()> {
    Part::Title(words.to_owned())
}

pub fn codex() -> AgentMark {
    AgentMark::of("codex", "Codex")
}

pub fn claude() -> AgentMark {
    AgentMark::of("claude", "Claude Code")
}

fn service(mark: AgentMark, name: &str, tools: &str) -> Service<()> {
    Service {
        mark,
        name: name.to_owned(),
        tools: tools.to_owned(),
        press: (),
    }
}

fn account(name: &str, agents: Vec<Service<()>>, problem: Option<&str>) -> Account<()> {
    Account {
        name: name.to_owned(),
        agents,
        problems: problem
            .map(|words| Problem {
                symbol: Symbol::Calendar,
                words: words.to_owned(),
                press: (),
            })
            .into_iter()
            .collect(),
    }
}

/// The agents of both accounts, or of what only the calendar needs.
pub fn agents<'a>(calendar: bool) -> Part<'a, ()> {
    let (work, personal) = if calendar {
        ("Calendar", "Calendar")
    } else {
        ("Email · Slack · Jira · Calendar", "Email · Calendar")
    };
    Part::Agents(vec![
        account(
            "Work",
            vec![service(codex(), "Codex · Studio PC", work)],
            None,
        ),
        account(
            "Personal",
            vec![service(claude(), "Claude Code · Studio PC", personal)],
            None,
        ),
    ])
}

fn summary<'a>() -> Vec<Part<'a, ()>> {
    let mut parts = vec![
        title("Tuesday, September 15"),
        plain("Agent questions and reviews"),
        row(
            Mark::State(State::Waiting, 0.),
            "Review the welcome screen",
            "My computer",
            false,
            17.,
        ),
        row(
            Mark::State(State::Ready, 0.),
            "Fix dates in CSV exports",
            "My computer",
            false,
            17.,
        ),
        plain("6 messages need a reply."),
        mail("MC", "Can we ship on Friday?", "Maya Chen · Email · Work"),
        mail("MC", "Storefront launch review", "Maya Chen · Email · Work"),
        mail(
            "SR",
            "Which screen goes in the demo?",
            "Sofia Reed · #launch · Work",
        ),
        mail(
            "LS",
            "Check the mobile export layout",
            "Leo Santos · WEB-218 · Work",
        ),
        mail(
            "LS",
            "CSV export is off by one day",
            "Leo Santos · Email · Work",
        ),
        mail("AL", "Dinner on Friday?", "Avery Lin · Email · Personal"),
        plain("On your calendar"),
    ];
    parts.push(event("9:30 AM", "Team standup", "Work"));
    parts.push(event("11:00 AM", "Storefront design review", "Work"));
    parts.push(Part::Button(
        Button::new(Look::Soft, "Open inbox", ()).tail(Symbol::ArrowRight, 14.),
    ));
    parts.push(button_with(Look::Text, Symbol::Plug, "Connected tools"));
    parts.push(step("Make this a morning brief", Symbol::ArrowRight, 14.));
    parts
}

const HINT: &str = "Ask Geni anything…";
const CALENDAR_TEXT: &str = "I can find time or prepare your next meeting.";
const LOCAL_TEXT: &str = "Ask about the selected session or remove its context.";

type Options = &'static [(Symbol, &'static str)];

const BRIEFING: (Symbol, &str) = (Symbol::Sun, "Set up a morning briefing");
const MAIN: Options = &[
    (Symbol::Inbox, "What needs my attention?"),
    (Symbol::Calendar2, "Prepare my next meeting"),
    (Symbol::Branch, "Plan a goal"),
    BRIEFING,
];
const INBOX: Options = &[
    (Symbol::Inbox, "What needs a reply?"),
    (Symbol::Reply, "Draft a reply"),
    (Symbol::Plug, "Check inbox sources"),
];
const CALENDAR: Options = &[
    (Symbol::Calendar2, "Plan my day"),
    (Symbol::Clock, "Find 30 free minutes"),
    (Symbol::GeniSpark, "Prepare for a meeting"),
];
const TASKS: Options = &[
    (Symbol::GeniSpark, "What needs me?"),
    (Symbol::Tasks, "Work through my to-dos"),
    (Symbol::Inbox, "Show suggested tasks"),
    (Symbol::Clock, "Show scheduled tasks"),
];
const LETTER: Options = &[
    (Symbol::Bolt, "Can we ship on Friday?"),
    (Symbol::Reply, "Draft a reply"),
    (Symbol::Mail, "Summarize this email"),
];

/// What a state of the panel differs in from the main conversation on Today.
struct State_ {
    above: Vec<Above>,
    title: &'static str,
    text: &'static str,
    options: Options,
    hint: &'static str,
    lead: Lead,
    notices: bool,
    meeting: bool,
}

impl Default for State_ {
    fn default() -> Self {
        Self {
            above: Vec::new(),
            title: "How can I help?",
            text: "Tell me what you need. Add a time to schedule it.",
            options: MAIN,
            hint: HINT,
            lead: Lead::Tools,
            notices: true,
            meeting: true,
        }
    }
}

fn body<'a>(state: State_, turns: Vec<Turn<'a, ()>>, draft: &'a mut String) -> Body<'a, ()> {
    let extra = usize::from(state.options.last() == Some(&BRIEFING));
    let mut welcome = welcome(state.title, state.text, state.options, extra);
    welcome.tasks = state
        .above
        .iter()
        .any(|one| matches!(one, Above::Tasks { .. }))
        || state.options == TASKS;
    let compose = Compose {
        lead: state.lead,
        meeting: state.meeting.then_some(Meeting { without: None }),
        clears: !turns.is_empty() && state.notices,
        ..compose(draft, state.hint)
    };
    Body::Talk(Talk {
        above: state.above,
        trail: Vec::new(),
        welcome,
        earlier: None,
        older: false,
        reveal: !turns.is_empty(),
        turns,
        notes: Vec::new(),
        notices: state.notices.then_some(Notices {
            decisions: 8,
            unseen: true,
        }),
        compose,
    })
}

fn area(area: Area, item: Option<&'static str>, clears: bool) -> Above {
    Above::Area(AreaLine {
        area,
        label: area_label(area, None, None),
        back: false,
        item,
        clears,
    })
}

fn tasks_line(symbol: Symbol, words: &str, back: bool) -> Above {
    Above::Tasks {
        symbol,
        words: words.to_owned(),
        back,
    }
}

fn letter_item() -> State_ {
    State_ {
        above: vec![Above::Item {
            symbol: Symbol::Mail,
            title: "Can we ship on Friday?".to_owned(),
            place: "Work · This thread only".to_owned(),
            open: None,
            pinned: Some(false),
            back: "Back to Inbox".to_owned(),
        }],
        title: "How can I help here?",
        text: "This conversation stays with the original thread.",
        options: LETTER,
        hint: "Ask about this thread…",
        lead: Lead::Scope("Only in this conversation".to_owned()),
        notices: false,
        meeting: false,
    }
}

fn state(name: &str) -> State_ {
    let start = State_::default();
    match name {
        "g-inbox" => State_ {
            above: vec![area(Area::Inbox, Some("thread"), false)],
            title: "What needs attention?",
            text: "I can find what needs a reply and draft it for you.",
            options: INBOX,
            hint: "Ask about your inbox…",
            lead: Lead::Sources,
            notices: false,
            ..start
        },
        "g-inbox-main" => letter_item(),
        "g-calendar" | "g-meeting" => State_ {
            above: vec![area(
                Area::Calendar,
                (name == "g-meeting").then_some("event"),
                false,
            )],
            title: "How does your day look?",
            text: CALENDAR_TEXT,
            options: CALENDAR,
            hint: "Ask about your calendar…",
            lead: Lead::Sources,
            notices: false,
            ..start
        },
        "g-tasks" | "g-tasks-low" => State_ {
            above: vec![Above::Context(Some("Fix dates in CSV exports".to_owned()))],
            title: "What needs attention?",
            text: LOCAL_TEXT,
            options: TASKS,
            ..start
        },
        "g-suggested" => State_ {
            above: vec![tasks_line(
                Symbol::GeniSpark,
                "Suggested · Follow up with Sofia on the new copy",
                false,
            )],
            title: "What’s worth adding?",
            text: "I can explain each idea and show where it came from.",
            options: &[
                (Symbol::GeniSpark, "Why this suggestion?"),
                (Symbol::Inbox, "Review my suggestions"),
                (Symbol::Tasks, "Show all tasks"),
            ],
            hint: "Ask about suggestions…",
            ..start
        },
        "g-scheduled" => State_ {
            above: vec![tasks_line(
                Symbol::Clock,
                "Scheduled · Summarize release changes",
                false,
            )],
            title: "What should run next?",
            text: "Describe a task and a time, or check what’s scheduled.",
            options: &[
                (Symbol::Clock, "What runs next?"),
                (Symbol::GeniSpark, "Explain this schedule"),
                (Symbol::History, "Review my schedules"),
            ],
            hint: "What should I do and when?",
            ..start
        },
        "g-terminal" => State_ {
            above: vec![Above::Context(Some("Storefront".to_owned()))],
            title: "How can I help here?",
            text: LOCAL_TEXT,
            options: &[
                (Symbol::Terminal, "Explain the latest output"),
                (Symbol::Usage, "Show agent activity"),
                (Symbol::Tasks, "Open linked task"),
            ],
            ..start
        },
        "g-devices" => State_ {
            options: &[
                (Symbol::Monitor, "What depends on My computer?"),
                (Symbol::Terminal, "Check my agents"),
                BRIEFING,
            ],
            ..start
        },
        _ => start,
    }
}

pub fn draw(studio: &Studio) {
    let beside = Place::Beside(377.);
    let sizes = [
        ("g-over", [1000., 760.], Place::Over),
        ("g-narrow", [700., 760.], Place::Full),
        ("g-low", [1440., 560.], beside),
    ];
    let named = [
        "g-today",
        "g-inbox",
        "g-inbox-main",
        "g-calendar",
        "g-meeting",
        "g-tasks",
        "g-suggested",
        "g-scheduled",
        "g-terminal",
        "g-devices",
    ];
    for name in named {
        panel(studio, desk(name), beside, |_, draft| {
            page(Head::Plain, body(state(name), Vec::new(), draft))
        });
    }
    for (name, size, place) in sizes {
        panel(studio, sized(name, size), place, |_, draft| {
            page(Head::Plain, body(state(name), Vec::new(), draft))
        });
    }
    panel(
        studio,
        sized("g-lowest", [1440., 470.]),
        beside,
        |_, draft| page(Head::Plain, body(state("g-inbox"), Vec::new(), draft)),
    );
    panel(studio, desk("g-draft"), beside, |_, draft| {
        draft.push_str("Can we move the standup to Thursday?");
        let mut page = page(Head::Plain, body(state("g-today"), Vec::new(), draft));
        if let Body::Talk(talk) = &mut page.body {
            talk.compose.send = Send::Ready;
            talk.compose.focused = true;
        }
        page
    });
    panel(studio, desk("g-manage-tasks"), beside, |_, draft| {
        let state = State_ {
            above: vec![tasks_line(Symbol::Tasks, "All tasks · All devices", true)],
            title: "6 open tasks",
            text: "1 needs input · 1 ready for review",
            options: TASKS,
            hint: "Ask about your tasks…",
            meeting: false,
            ..State_::default()
        };
        let mut page = page(Head::Plain, body(state, Vec::new(), draft));
        page.manage = true;
        page
    });
    panel(studio, desk("g-summary"), beside, |_, draft| {
        let turns = vec![turn("What needs my attention?", summary())];
        page(Head::Plain, body(state("g-today"), turns, draft))
    });
    panel(studio, desk("g-inbox-sources"), beside, |_, draft| {
        let parts = vec![
            title("Inbox sources"),
            Part::Inputs(vec![
                ("Work".to_owned(), "Email, Slack, Jira".to_owned()),
                ("Personal".to_owned(), "Email".to_owned()),
            ]),
            button_with(Look::Soft, Symbol::Clock, "Check status"),
        ];
        let state = State_ {
            above: vec![area(Area::Inbox, Some("thread"), true)],
            ..state("g-inbox")
        };
        let turns = vec![turn("Check inbox sources", parts)];
        page(Head::Plain, body(state, turns, draft))
    });
    panel(studio, desk("g-inbox-maya"), beside, |_, draft| {
        let parts = vec![
            plain("Which conversation should I use?"),
            choice("MC", "Can we ship on Friday?", "Maya Chen · Email · Work"),
            choice("MC", "Storefront launch review", "Maya Chen · Email · Work"),
            button(Look::Text, "All messages"),
        ];
        let state = State_ {
            above: vec![area(Area::Inbox, Some("thread"), true)],
            ..state("g-inbox")
        };
        let turns = vec![turn("Draft a reply to Maya", parts)];
        page(Head::Plain, body(state, turns, draft))
    });

    working(studio);

    let computer = || computer("My computer", true);
    let history = || Above::History {
        temporary: false,
        words: "Saved history shared with My computer.".to_owned(),
    };
    panel(studio, phone("p-today"), Place::Full, |_, draft| {
        let state = State_ {
            above: vec![history()],
            hint: "Ask on My computer…",
            meeting: false,
            ..State_::default()
        };
        page(computer(), body(state, Vec::new(), draft))
    });
    panel(studio, phone("p-inbox"), Place::Full, |_, draft| {
        let state = State_ {
            above: vec![area(Area::Inbox, None, false), history()],
            hint: "Ask about your inbox…",
            meeting: false,
            ..state("g-inbox")
        };
        page(computer(), body(state, Vec::new(), draft))
    });
}

/// What Geni answers when it works through the to-dos.
fn working(studio: &Studio) {
    let on = "I’m working on “Check the checkout form”. I’ll continue with the remaining Work tasks as each one finishes.";
    let more = "I can handle 12 at a time. The other tasks will stay on your list.";
    let states: [(&'static str, &[&str], usize); 7] = [
        ("desk-chk-working", &[on], 2),
        ("desk-chk-stopped", &["I won’t start another task."], 1),
        (
            "desk-chk-low",
            &["Wait for an allowance above the 20% reserve."],
            0,
        ),
        (
            "desk-chk-usage",
            &["I need a recent Codex usage reading before starting multiple tasks."],
            0,
        ),
        ("desk-chk-limit", &[on, more], 2),
        (
            "desk-chk-meeting",
            &["Finish the live meeting first. The selected tasks will wait."],
            0,
        ),
        (
            "desk-chk-busy",
            &["This agent is busy or waiting for input. Check its session before continuing."],
            0,
        ),
    ];
    for (name, lines, buttons) in states {
        panel(studio, desk(name), Place::Beside(377.), |_, draft| {
            let mut parts: Vec<Part<'_, ()>> = lines.iter().map(|line| plain(*line)).collect();
            let all = [
                Button::new(Look::Soft, "Open task", ()),
                Button::new(Look::Text, "Stop after this task", ()),
            ];
            if buttons > 0 {
                parts.push(Part::Buttons(all.into_iter().take(buttons).collect()));
            }
            let meets = name == "desk-chk-meeting";
            let state = State_ {
                meeting: !meets,
                ..state("g-tasks")
            };
            let turns = vec![turn("Work through my to-dos", parts)];
            let head = match meets {
                true => Head::Modes {
                    live: false,
                    call: true,
                    without: None,
                },
                false => Head::Plain,
            };
            let mut page = page(head, body(state, turns, draft));
            if let Body::Talk(talk) = &mut page.body
                && let Some(notices) = &mut talk.notices
            {
                notices.decisions = if name == "desk-chk-low" { 9 } else { 8 };
            }
            page
        });
    }
}

/// Puts a form into the panel.
pub fn act<'a, A: 'a>(el: El<'a, A>) -> El<'a, GeniAction<()>> {
    el.map(|_| GeniAction::Do(()))
}
