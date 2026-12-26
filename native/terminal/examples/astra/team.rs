#[path = "team/dialogs.rs"]
mod dialogs;

use crate::{Studio, desk, phone, sized, studio::Shot};
use eframe::egui::{Context, Id, Rect, pos2};
use togle_native_terminal::{
    pages::{
        session::{Header, Leads, Tasks, header, way_back},
        team::*,
    },
    ui::AgentMark,
    view::{self, State},
};

const PURPOSE: &str = "Check the CSV export and staging results before Maya’s 3 PM call.";
const EXPORT: &str =
    "Tokyo, Berlin and New York now match the report. 18 tests passed. No files were published.";
const CHECKS: &str = "47 of 48 checks passed. Testing the final export…";
const STAGING: &str =
    "Staging is still running. Wait for the final check before confirming Friday.";
const ASKED: &str = "What is ready and what is still running?";
const WORK: &str = "Ask the agents to check the release";

/// What someone did before the picture.
#[derive(Clone, Copy, Default)]
struct Scene {
    typed: &'static str,
    focus: bool,
    open: bool,
    list: bool,
    asked: bool,
    sent: bool,
    task: bool,
    standing: Option<Standing>,
    alone: bool,
    offline: bool,
    readonly: bool,
    /// Nobody may message an agent now.
    policy: bool,
    /// One agent is on another computer.
    far: bool,
    terminal: bool,
}

pub fn draw(studio: &Studio) {
    let none = Scene::default;
    let large = [1440., 900.];
    let open = || Scene {
        open: true,
        ..none()
    };
    let typed = |typed| Scene {
        typed,
        focus: true,
        ..none()
    };
    let asked = || Scene {
        asked: true,
        ..none()
    };
    let sent = || Scene {
        sent: true,
        ..none()
    };
    let list = || Scene {
        list: true,
        ..none()
    };
    let terminal = || Scene {
        terminal: true,
        ..none()
    };
    let standing = |standing, alone| Scene {
        standing: Some(standing),
        alone,
        ..none()
    };
    let sheets: Vec<(&'static str, [f32; 2], Scene)> = vec![
        ("desk-team", large, none()),
        ("desk-team-1180", [1180., 760.], none()),
        ("desk-team-900", [900., 700.], none()),
        ("desk-team-800", [800., 700.], none()),
        ("desk-team-800-list", [800., 700.], list()),
        ("desk-team-700", [700., 800.], none()),
        ("desk-team-terminal", large, terminal()),
        ("desk-team-linked", large, list()),
        (
            "desk-team-inspect",
            large,
            Scene {
                list: true,
                ..open()
            },
        ),
        ("desk-team-1180-list", [1180., 760.], list()),
        ("desk-team-700-list", [700., 800.], list()),
        (
            "desk-team-unsure",
            large,
            Scene {
                far: true,
                ..none()
            },
        ),
        (
            "desk-team-policy",
            large,
            Scene {
                policy: true,
                ..none()
            },
        ),
        (
            "desk-team-policy-list",
            large,
            Scene {
                policy: true,
                ..list()
            },
        ),
        (
            "desk-team-offline-list",
            large,
            Scene {
                offline: true,
                ..list()
            },
        ),
        (
            "desk-team-paused-list",
            large,
            Scene {
                list: true,
                ..standing(Standing::Paused, false)
            },
        ),
        ("desk-team-typed", large, typed(WORK)),
        ("desk-team-asks", large, typed(ASKED)),
        ("desk-team-report", large, asked()),
        ("desk-team-paused", large, standing(Standing::Paused, false)),
        ("desk-team-alone", large, standing(Standing::Ready, true)),
        (
            "desk-team-missing",
            large,
            standing(Standing::Unavailable, false),
        ),
        (
            "desk-team-offline",
            large,
            Scene {
                offline: true,
                ..none()
            },
        ),
        (
            "desk-team-readonly",
            large,
            Scene {
                readonly: true,
                ..none()
            },
        ),
        (
            "desk-team-task",
            large,
            Scene {
                task: true,
                ..none()
            },
        ),
        ("desk-team-sent", large, sent()),
    ];
    for (name, size, scene) in sheets {
        shot(studio, sized(name, size), sheet(size), scene);
    }
    for (name, scene) in [
        ("phone-team", none()),
        ("phone-team-list", list()),
        (
            "phone-team-inspect",
            Scene {
                open: true,
                ..list()
            },
        ),
        ("phone-team-typed", typed(WORK)),
        ("phone-team-report", asked()),
        ("phone-team-sent", sent()),
        ("phone-team-paused", standing(Standing::Paused, false)),
        ("phone-team-alone", standing(Standing::Ready, true)),
        ("phone-team-terminal", terminal()),
        ("phone-team-unsure", none()),
    ] {
        // The sheet of Ask Geni covers the navigation.
        let whole = Rect::from_min_max(pos2(0., 1.), pos2(390., 844.));
        let scene = Scene { far: true, ..scene };
        shot(studio, phone(name), whole, scene);
    }
    headers(studio);
    dialogs::draw(studio);
}

/// The header over a terminal: as the page of its own, in the focus mode, and
/// with the way back to a Geni session below it.
fn headers(studio: &Studio) {
    let own = |list: bool| Header {
        list: Some(list),
        state: Some((State::Ready, 0.)),
        focus: Some(false),
        ..storefront()
    };
    let detail = || Some("work-codex".to_owned());
    let alone = || Header {
        detail: detail(),
        focus: Some(true),
        ..storefront()
    };
    let back = || Some("list".to_owned());
    studio.shot(desk("desk-team-member"), |ctx| {
        over(ctx, 246., 1063., 46., own(false), false);
        over(ctx, 1064., 1440., 46., storefront(), true);
    });
    studio.shot(desk("desk-team-origin"), |ctx| {
        let page = Header {
            detail: detail(),
            leads: Some(Leads {
                view: View::Terminal,
                linked: 1,
                open: false,
            }),
            ..own(false)
        };
        over(ctx, 246., 1440., 46., page, false);
    });
    for (name, left, list) in [("desk-one", 246., false), ("desk-one-list", 393.2, true)] {
        studio.shot(desk(name), |ctx| {
            let page = Header {
                detail: detail(),
                ..own(list)
            };
            over(ctx, left, 1440., 46., page, false);
        });
    }
    studio.shot(desk("desk-one-focus"), |ctx| {
        over(ctx, 0., 1440., 46., alone(), false);
    });
    for (name, focus) in [("desk-one-700", false), ("desk-one-700-focus", true)] {
        studio.shot(sized(name, [700., 900.]), |ctx| {
            let page = Header {
                back: back(),
                focus: Some(focus),
                ..storefront()
            };
            over(ctx, 0., 700., 46., page, false);
        });
    }
    // Its page on a phone, below the list of sessions.
    for (name, focus) in [("phone-one", false), ("phone-one-focus", true)] {
        studio.shot(phone(name), |ctx| {
            let page = Header {
                back: back(),
                geni: true,
                focus: Some(focus),
                ..storefront()
            };
            over(ctx, 0., 390., 1., page, false);
        });
    }
    for (name, focus) in [("phone-lead", false), ("phone-lead-focus", true)] {
        studio.shot(phone(name), |ctx| {
            view::page(ctx, |ui| {
                let mut bar = bar(Scene::default());
                bar.way = Some(Way::Back("list".into()));
                bar.view = View::Terminal;
                bar.focus = Some(focus);
                bar.home = Some(Home {
                    server: false,
                    computer: "My computer".into(),
                    account: "Work".into(),
                    state: State::Working,
                    phone: true,
                });
                let room = Room::new(ctx, 390.);
                let rect = Rect::from_min_max(pos2(0., 1.), pos2(390., 844.));
                view::show(ui, rect, top(view::colors(ui), &bar, room));
            });
        });
    }
    studio.shot(phone("phone-team-member"), |ctx| {
        over(ctx, 0., 390., 1., storefront(), true);
    });
}

fn storefront() -> Header<'static> {
    Header {
        title: "Storefront".into(),
        computer: "My computer".into(),
        account: "Work".into(),
        makes: true,
        tasks: Tasks::One,
        ..Header::default()
    }
}

fn over(ctx: &Context, left: f32, right: f32, top: f32, page: Header<'static>, back: bool) {
    let room = Room::new(ctx, right - left);
    view::page(ctx, |ui| {
        let p = view::colors(ui);
        let rect = Rect::from_min_max(pos2(left, top), pos2(right, 844.));
        let strip = back.then(|| way_back(p, "Friday release", true, |_| ()));
        let page = view::col().kid(header(p, page, room, |_| ())).maybe(strip);
        // Two of them can stand side by side.
        ui.push_id(left as i32, |ui| view::show(ui, rect, page));
    });
}

/// The panel of Ask Geni, which the design gives a Geni session that lies
/// beside another page.
fn sheet(size: [f32; 2]) -> Rect {
    let width = match size[0] {
        // It covers the navigation too.
        ..740. => size[0] + 1.,
        ..1080. => 410.,
        _ => 377.,
    };
    // A line parts the panel from the page.
    Rect::from_min_max(pos2(size[0] - width + 1., 46.), pos2(size[0], size[1]))
}

fn shot(studio: &Studio, shot: Shot, rect: Rect, scene: Scene) {
    let id = Id::new("team-question");
    let mut text = scene.typed.to_owned();
    studio.shot(shot, |ctx| {
        if scene.focus {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
        show(ctx, rect, scene, id, &mut text);
    });
}

fn show(ctx: &Context, rect: Rect, scene: Scene, id: Id, text: &mut String) {
    let room = Room::new(ctx, rect.width());
    view::page(ctx, |ui| {
        let p = view::colors(ui);
        let body = if scene.terminal {
            Body::Terminal(Box::new(|_| {}))
        } else {
            Body::Chat(Box::new(chat(scene)), composer(scene, id, text))
        };
        let page = Session {
            bar: bar(scene),
            waits: None,
            body,
        };
        view::show(ui, rect, session(p, page, room));
    });
}

fn bar(scene: Scene) -> Bar {
    Bar {
        way: Some(Way::Back("Ask Geni".into())),
        name: "Friday release".into(),
        view: if scene.terminal {
            View::Terminal
        } else {
            View::Chat
        },
        linked: if scene.alone { 0 } else { 2 },
        open: scene.list,
        task: if scene.task {
            Task::Linked(true)
        } else {
            Task::None(true)
        },
        focus: None,
        closes: true,
        home: None,
    }
}

/// Its key, title, computer, folder, last words and state.
type Agent = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    State,
);

const AGENTS: [Agent; 2] = [
    (
        "export",
        "Storefront",
        "My computer",
        "storefront",
        EXPORT,
        State::Ready,
    ),
    (
        "api",
        "Release checks",
        "My computer",
        "api-server",
        CHECKS,
        State::Working,
    ),
];

fn codex() -> AgentMark {
    AgentMark::of("codex", "Codex")
}

fn item(scene: Scene, index: usize, said: Said) -> Item {
    let (key, title, computer, ..) = moved(scene)[index];
    Item {
        key: key.into(),
        mark: codex(),
        title: title.into(),
        computer: computer.into(),
        said,
    }
}

fn turns(scene: Scene) -> Vec<Turn> {
    let mut turns = Vec::new();
    if scene.asked {
        turns.push(Turn {
            key: "asked".into(),
            asked: ASKED.into(),
            summary: Some(STAGING.into()),
            items: vec![
                item(scene, 0, Said::Report(EXPORT.into())),
                item(scene, 1, Said::Report(CHECKS.into())),
            ],
        });
    }
    if scene.sent {
        let fix = "Verify the CSV date fix and report the local test results.";
        let test = "Check staging and report any failing export cases.";
        turns.push(Turn {
            key: "sent".into(),
            asked: "Sent to 2 agents".into(),
            summary: None,
            items: vec![
                item(scene, 0, Said::Sent(fix.into(), Some(Receipt::Received))),
                item(scene, 1, Said::Sent(test.into(), Some(Receipt::Queued))),
            ],
        });
    }
    turns
}

/// Whether the case has Release checks on another computer.
fn elsewhere(scene: Scene) -> bool {
    let another = matches!(
        scene.standing,
        Some(Standing::Paused | Standing::Unavailable)
    );
    scene.offline || scene.readonly || scene.task || scene.policy || scene.far || another
}

fn moved(scene: Scene) -> [Agent; 2] {
    let mut agents = AGENTS;
    if elsewhere(scene) {
        agents[1].2 = "Remote PC";
    }
    agents
}

fn chat(scene: Scene) -> Chat {
    let standing = scene.standing.unwrap_or(Standing::Coordinating);
    let works = matches!(standing, Standing::Coordinating | Standing::Ready);
    let all = moved(scene);
    let agents = if scene.alone { &[] } else { &all[..] };
    let away = |computer: &str| scene.offline && computer == "Remote PC";
    let reports = agents
        .iter()
        .map(|(key, title, computer, _, text, _)| Report {
            key: (*key).into(),
            mark: codex(),
            title: (*title).into(),
            computer: (*computer).into(),
            text: (*text).into(),
            passes: !scene.offline && !scene.policy && !(scene.readonly && *key == "export"),
        });
    let member = |(key, title, computer, project, text, state): &Agent| Member {
        key: (*key).into(),
        mark: codex(),
        title: (*title).into(),
        detail: format!("Codex · {computer}"),
        state: if away(computer) {
            State::Offline
        } else {
            *state
        },
        phase: 0.,
        project: (*project).into(),
        open: scene.open && *key == "export",
        summary: (*text).into(),
        task: true,
        reads: true,
        closed: match () {
            () if away(computer) => Some("Offline".into()),
            () if standing == Standing::Paused => Some("Paused".into()),
            () if scene.policy || scene.readonly && *key == "api" => Some("Read only".into()),
            () => None,
        },
    };
    Chat {
        key: "friday".into(),
        agent: "Claude Code · My computer".into(),
        standing,
        computers: match () {
            () if agents.is_empty() => 0,
            () if elsewhere(scene) => 2,
            () => 1,
        },
        pauses: true,
        purpose: PURPOSE.into(),
        origin: None,
        summary: match standing {
            Standing::Paused => {
                "Coordination paused. The agents keep working in their own sessions."
            }
            Standing::Ready => {
                "This device can’t see the linked children. Check project access or add an accessible child."
            }
            Standing::Unavailable => {
                "The original CLI profile is unavailable. Restore it in Agent profiles to resume."
            }
            Standing::Coordinating if scene.offline => {
                "Remote PC is offline. Its last update is shown below."
            }
            Standing::Coordinating => STAGING,
        }
        .into(),
        reports: works.then(|| reports.collect()),
        manages: true,
        plan: (!scene.alone).then(|| "View release plan".into()),
        turns: turns(scene),
        earlier: false,
        members: agents.iter().map(member).collect(),
        list: scene.list,
        read_button: true,
    }
}

fn composer(scene: Scene, id: Id, text: &mut String) -> Composer<'_> {
    let open = scene.standing.is_none();
    Composer {
        id,
        focused: scene.focus,
        asks: open,
        messages: open && !scene.policy,
        work: text.starts_with("Ask"),
        text,
        to: "All linked agents".into(),
        one: false,
        alone: scene.alone,
    }
}
