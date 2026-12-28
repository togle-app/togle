//! Ask Geni with the accounts' own agents, in the states of the design.
use crate::{Shot, Studio, desk, sample, sized};
use eframe::egui::{Id, Rect, pos2, vec2};
use std::cell::RefCell;
use togle_native_terminal::{
    areas::{Areas, Check, World},
    pages::accounts::{
        Area, AreaLine,
        coordinator::{self as co, Coordinator, coordinator},
        panel::*,
        reply::{Event, Message, Results},
        scope::{Access, Reader, Source, Sources},
    },
    pages::geni::Send,
    ui::{AgentMark, GeniMark, Symbol},
    view::{self, Look, initials},
};
use togle_session::{Provider, Service};

/// The dock beside a page, 376 wide.
fn dock(studio: &Studio, name: &'static str, page: impl Fn() -> Panel<'static>) {
    studio.shot(desk(name), |ctx| {
        view::page(ctx, |ui| {
            ui.style_mut().animation_time = 0.;
            ui.spacing_mut().item_spacing = vec2(0., 0.);
            let p = view::colors(ui);
            let rect = Rect::from_min_max(pos2(1064., 46.), pos2(1440., 900.));
            let line = Rect::from_min_size(pos2(1063., 46.), vec2(1., rect.height()));
            ui.painter().rect_filled(line, 0, p.line);
            view::show(ui, rect, panel(p, page(), false));
        });
    });
}

/// The accounts of the design, as this computer knows them.
fn world(page: Area) -> World {
    let codex = |label: &str, version: &str| Reader {
        host: String::new(),
        host_name: "My computer".to_owned(),
        provider: Some(Provider::Codex),
        profile: version.to_owned(),
        label: label.to_owned(),
        folder: String::new(),
    };
    let claude = |label: &str| Reader {
        provider: Some(Provider::Claude),
        ..codex(label, label)
    };
    let source = |account: &str, service: Service, reader: Reader| Source {
        account: account.to_owned(),
        service,
        reader,
        version: "1".to_owned(),
        access: Access::Full,
        online: true,
        issue: None,
        stale: false,
    };
    let mut sources = Vec::new();
    for service in [
        Service::Email,
        Service::Slack,
        Service::Jira,
        Service::Calendar,
    ] {
        sources.push(source("Work", service, codex("work-codex", "work")));
    }
    sources.push(source(
        "Personal",
        Service::Email,
        claude("personal-claude"),
    ));
    sources.push(source(
        "Personal",
        Service::Calendar,
        claude("personal-claude"),
    ));
    let event = |id: &str, account: &str, day: u32, at: u32, minutes: u32| Event {
        id: id.to_owned(),
        account: account.to_owned(),
        day,
        at,
        minutes,
        title: id.to_owned(),
    };
    let events = vec![
        event("Team standup", "Work", 0, 570, 30),
        event("Storefront design review", "Work", 0, 660, 45),
        event("Lunch with Avery", "Personal", 0, 750, 60),
        event("Engineering sync", "Work", 0, 900, 30),
        event("Product planning", "Work", 1, 600, 60),
        event("Dentist appointment", "Personal", 1, 900, 60),
        event("Metrics check-in", "Work", 2, 660, 30),
        event("Release review", "Work", 3, 630, 45),
    ];
    let waits = |person: &str, title: &str, service: Service| Message {
        id: title.to_owned(),
        account: "Work".to_owned(),
        service: Some(service),
        sender: Some(person.to_owned()),
        title: title.to_owned(),
        asks: true,
        ..Message::default()
    };
    let (maya, sofia, leo) = ("Maya Chen", "Sofia Reed", "Leo Santos");
    let messages = vec![
        waits(maya, "Can we ship on Friday?", Service::Email),
        waits(maya, "Storefront launch review", Service::Email),
        waits(sofia, "Which screen goes in the demo?", Service::Slack),
        waits(leo, "Check the mobile export layout", Service::Jira),
        waits(leo, "CSV export is off by one day", Service::Email),
    ];
    let services = [Service::Email, Service::Slack, Service::Jira];
    let checks = services.map(|service| Check {
        account: "Work".to_owned(),
        service: Some(service),
        job: Some(1),
        state: "Not scheduled".to_owned(),
        updated: "9:14 AM".to_owned(),
        ..Check::default()
    });
    World {
        checks: checks.into(),
        page: Some(page),
        sources: Sources {
            sources,
            ..Sources::default()
        },
        results: Results {
            messages,
            events,
            today: "2026-09-15".parse().unwrap(),
            now: 555,
            ..Results::default()
        },
        city: "Berlin".to_owned(),
        computer: "My computer".to_owned(),
        ..World::default()
    }
}

/// An agent of the design on the other computer.
fn away() -> Reader {
    Reader {
        host_name: "Remote PC".to_owned(),
        provider: Some(Provider::Claude),
        profile: "work-claude".to_owned(),
        label: "work-claude".to_owned(),
        ..Reader::default()
    }
}

/// The dock as the window has it, over the accounts of the design.
fn live(studio: &Studio, name: &'static str, page: Area, set: impl Fn(&mut Areas)) {
    pressed(studio, desk(name), 1064., page, set, &[]);
}

/// The same from this line on, after someone pressed these controls.
fn pressed(
    studio: &Studio,
    shot: Shot,
    left: f32,
    page: Area,
    set: impl Fn(&mut Areas),
    presses: &[&str],
) {
    let [width, height] = shot.size;
    let fresh = || {
        let mut areas = Areas::default();
        areas.world = world(page);
        set(&mut areas);
        areas
    };
    let state = RefCell::new((None, fresh()));
    studio.press(shot, presses, |ctx| {
        view::page(ctx, |ui| {
            ui.style_mut().animation_time = 0.;
            ui.spacing_mut().item_spacing = vec2(0., 0.);
            let p = view::colors(ui);
            let rect = Rect::from_min_max(pos2(left, 46.), pos2(width, height));
            let line = Rect::from_min_size(pos2(left - 1., 46.), vec2(1., rect.height()));
            ui.painter().rect_filled(line, 0, p.line);
            let mark = GeniMark::Online { turning: false };
            let event = Some(page == Area::Calendar);
            let mut state = state.borrow_mut();
            // Each theme starts anew.
            let theme = Some(ctx.theme());
            if state.0 != theme {
                *state = (theme, fresh());
            }
            state.1.show(ui, rect, false, "Geni", mark, event);
        });
    });
}

/// Opens the agent of this account and asks it.
fn agent(areas: &mut Areas, account: &str, service: Service, words: &str) {
    areas.pick(Area::of(service), false);
    areas.seek(account.to_owned(), service);
    if !words.is_empty() {
        areas.tell(words);
    }
}

/// The same dock with a coordinator.
fn area(studio: &Studio, name: &'static str, page: impl Fn() -> Coordinator<'static>) {
    studio.shot(desk(name), |ctx| {
        view::page(ctx, |ui| {
            ui.style_mut().animation_time = 0.;
            ui.spacing_mut().item_spacing = vec2(0., 0.);
            let p = view::colors(ui);
            let rect = Rect::from_min_max(pos2(1064., 46.), pos2(1440., 900.));
            let line = Rect::from_min_size(pos2(1063., 46.), vec2(1., rect.height()));
            ui.painter().rect_filled(line, 0, p.line);
            view::show(ui, rect, coordinator(p, page(), false));
        });
    });
}

fn shell(area: Area, item: &'static str, clears: bool) -> Coordinator<'static> {
    let draft = Box::leak(Box::new(String::new()));
    let word = area.name().to_lowercase();
    Coordinator {
        name: "Geni".to_owned(),
        mark: GeniMark::Online { turning: false },
        line: AreaLine {
            area,
            label: format!("{} · All accounts", area.name()),
            back: false,
            item: Some(item),
            clears,
        },
        welcome: None,
        turns: Vec::new(),
        reveal: false,
        compose: co::Compose {
            id: Id::new("area-draft"),
            draft,
            rows: 1,
            hint: format!("Ask about your {word}…"),
            focused: false,
            ready: false,
            note: "Preview · Sample responses and actions".to_owned(),
        },
        live: true,
        confirm: None,
    }
}

fn attention() -> Coordinator<'static> {
    let mut page = shell(Area::Inbox, "thread", false);
    page.welcome = Some(co::Welcome {
        title: "What needs attention?".to_owned(),
        text: "I can find what needs a reply and draft it for you.".to_owned(),
        suggestions: vec![
            (Symbol::Inbox, "What needs a reply?".to_owned()),
            (Symbol::Reply, "Draft a reply".to_owned()),
            (Symbol::Plug, "Check inbox sources".to_owned()),
        ],
    });
    page
}

fn result(press: usize, person: &str, title: &str, detail: &str) -> co::Part {
    co::Part::Row {
        mark: FoundMark::Face(initials(person), sample::tone(&initials(person))),
        title: title.to_owned(),
        detail: format!("{person} · {detail}"),
        strong: true,
        tail: Tail::Into(14.),
        press,
    }
}

fn priorities() -> Coordinator<'static> {
    let mut page = shell(Area::Inbox, "thread", true);
    page.reveal = true;
    page.turns = vec![co::Turn {
        question: "What needs a reply?".to_owned(),
        answer: Some(vec![
            co::Part::Coverage {
                line: "Work + Personal · Connected sources".to_owned(),
                warnings: Vec::new(),
            },
            co::Part::Title("Inbox priorities".to_owned()),
            co::Part::Words("6 messages need a reply.".to_owned()),
            result(0, "Maya Chen", "Can we ship on Friday?", "Email · Work"),
            result(1, "Maya Chen", "Storefront launch review", "Email · Work"),
            result(
                2,
                "Sofia Reed",
                "Which screen goes in the demo?",
                "#launch · Work",
            ),
            result(
                3,
                "Leo Santos",
                "Check the mobile export layout",
                "WEB-218 · Work",
            ),
            result(
                4,
                "Leo Santos",
                "CSV export is off by one day",
                "Email · Work",
            ),
            result(5, "Avery Lin", "Dinner on Friday?", "Email · Personal"),
            co::Part::Button {
                look: Look::Soft,
                symbol: Some(Symbol::Reply),
                words: "Draft a reply".to_owned(),
                press: 6,
            },
        ]),
    }];
    page
}

fn sources() -> Coordinator<'static> {
    let mut page = shell(Area::Inbox, "thread", true);
    page.reveal = true;
    page.turns = vec![co::Turn {
        question: "Check inbox sources".to_owned(),
        answer: Some(vec![
            co::Part::Title("Inbox sources".to_owned()),
            co::Part::Sources(vec![
                ("Work".to_owned(), "Email, Slack, Jira".to_owned()),
                ("Personal".to_owned(), "Email".to_owned()),
            ]),
            co::Part::Button {
                look: Look::Soft,
                symbol: Some(Symbol::Clock),
                words: "Check status".to_owned(),
                press: 0,
            },
        ]),
    }];
    page
}

fn partial() -> Coordinator<'static> {
    let mut page = shell(Area::Calendar, "event", true);
    page.reveal = true;
    page.turns = vec![co::Turn {
        question: "What’s on my calendar today?".to_owned(),
        answer: Some(vec![
            co::Part::Coverage {
                line: "Personal · Partial results".to_owned(),
                warnings: vec!["Work · Calendar · Unavailable. Check the connection.".to_owned()],
            },
            co::Part::Title("Tuesday, September 15".to_owned()),
            co::Part::Words("On your calendar".to_owned()),
            co::Part::Row {
                mark: FoundMark::Time("12:30 PM".to_owned()),
                title: "Lunch with Avery".to_owned(),
                detail: "Personal".to_owned(),
                strong: false,
                tail: Tail::Into(14.),
                press: 0,
            },
            co::Part::Button {
                look: Look::Soft,
                symbol: Some(Symbol::GeniSpark),
                words: "Prepare for a meeting".to_owned(),
                press: 1,
            },
        ]),
    }];
    page
}

fn identity() -> Identity {
    Identity {
        mark: AgentMark::from(Provider::Codex),
        name: "Codex · My computer".to_owned(),
        sources: "Email · Slack · Jira".to_owned(),
        ready: true,
    }
}

fn compose() -> Compose<'static> {
    let draft = Box::leak(Box::new(String::new()));
    Compose {
        id: Id::new("account-draft"),
        draft,
        rows: 1,
        hint: "Ask the Work Inbox agent…".to_owned(),
        focused: false,
        scope: "Email · Slack · Jira".to_owned(),
        send: Send::Empty,
        note: "Preview · Sample replies and controls".to_owned(),
    }
}

fn chat(chat: Chat<'static>) -> Panel<'static> {
    Panel {
        title: "Work Inbox agent".to_owned(),
        back: Some("Back to Inbox Geni".to_owned()),
        body: Body::Chat {
            identity: identity(),
            tab: Tab::Chat,
            content: Content::Chat(chat),
        },
    }
}

fn welcome() -> Panel<'static> {
    chat(Chat {
        warning: None,
        recover: Vec::new(),
        past: None,
        welcome: Some(Welcome {
            mark: AgentMark::from(Provider::Codex),
            title: "Work · Inbox".to_owned(),
            text: "Talk directly to Codex on My computer. Only this account’s inbox is in scope."
                .to_owned(),
            suggestions: vec![
                (Symbol::Inbox, "What needs a reply?".to_owned()),
                (Symbol::Reply, "Draft a reply".to_owned()),
            ],
        }),
        turns: Vec::new(),
        reveal: false,
        compose: compose(),
    })
}

fn message(item: usize, person: &str, title: &str, service: &str) -> Part {
    Part::Result(Found {
        mark: FoundMark::Face(initials(person), sample::tone(&initials(person))),
        title: title.to_owned(),
        detail: format!("{person} · {service}"),
        item,
    })
}

fn answer() -> Panel<'static> {
    chat(Chat {
        warning: None,
        recover: Vec::new(),
        past: None,
        welcome: None,
        turns: vec![Turn {
            question: Some("What needs a reply?".to_owned()),
            answer: Some(Answer {
                mark: AgentMark::from(Provider::Codex),
                by: "Codex · Work".to_owned(),
                parts: vec![
                    Part::Title("Needs a reply".to_owned()),
                    Part::Words("Work · 5 conversations".to_owned()),
                    message(0, "Maya Chen", "Can we ship on Friday?", "Email"),
                    message(1, "Maya Chen", "Storefront launch review", "Email"),
                    message(2, "Sofia Reed", "Which screen goes in the demo?", "Slack"),
                    message(3, "Leo Santos", "Check the mobile export layout", "Jira"),
                    message(4, "Leo Santos", "CSV export is off by one day", "Email"),
                ],
                copy: String::new(),
            }),
        }],
        reveal: true,
        compose: compose(),
    })
}

fn card(service: Service) -> SourceCard {
    let label = service.label();
    SourceCard {
        service,
        title: label.to_owned(),
        place: 0,
        note: None,
        state: "Not scheduled".to_owned(),
        problem: None,
        updated: "Last update · 9:14 AM".to_owned(),
        review: "Review checks".to_owned(),
        review_label: format!("Review {label} checks"),
        connection: true,
    }
}

fn controls() -> Panel<'static> {
    let services = [Service::Email, Service::Slack, Service::Jira];
    Panel {
        title: "Work Inbox agent".to_owned(),
        back: Some("Back to Inbox Geni".to_owned()),
        body: Body::Chat {
            identity: identity(),
            tab: Tab::Controls,
            content: Content::Controls(Controls {
                account: "alex@northstar.example".to_owned(),
                facts: "work-codex · My computer · Connected".to_owned(),
                sources: services.map(card).into(),
            }),
        },
    }
}

fn row(mark: AgentMark, account: &str, sources: &str, agent: &str) -> AgentRow {
    AgentRow {
        mark,
        account: account.to_owned(),
        sources: sources.to_owned(),
        agent: agent.to_owned(),
        open: format!("Open {account} Inbox agent"),
        controls: format!("Controls for {account} Inbox agent"),
    }
}

fn agents(manage: bool) -> Panel<'static> {
    let title = if manage {
        "Manage Inbox"
    } else {
        "Inbox agents"
    };
    Panel {
        title: title.to_owned(),
        back: Some("Back to Inbox Geni".to_owned()),
        body: Body::Agents(Agents {
            area: Area::Inbox,
            manage,
            rows: vec![
                row(
                    AgentMark::from(Provider::Codex),
                    "Work",
                    "Email · Slack · Jira",
                    "Codex · My computer",
                ),
                row(
                    AgentMark::from(Provider::Claude),
                    "Personal",
                    "Email",
                    "Claude Code · My computer",
                ),
            ],
            split: false,
            desk: true,
        }),
    }
}

pub fn draw(studio: &Studio) {
    dock(studio, "desk-rte-direct", welcome);
    dock(studio, "desk-rte-direct-answer", answer);
    dock(studio, "desk-rte-direct-controls", controls);
    dock(studio, "desk-rte-list", || agents(false));
    dock(studio, "desk-rte-manage-agents", || agents(true));
    area(studio, "desk-rte-inbox", attention);
    area(studio, "desk-rte-inbox-answer", priorities);
    area(studio, "desk-rte-sources", sources);
    area(studio, "desk-rte-partial", partial);
    let calendar = Area::Calendar;
    let ask = |words: &'static str| {
        move |areas: &mut Areas| {
            areas.ask(words.to_owned());
        }
    };
    let today = "What’s on my calendar today?";
    live(studio, "desk-acc-cal-plan", calendar, ask(today));
    live(
        studio,
        "desk-acc-cal-find",
        calendar,
        ask("Find 30 free minutes"),
    );
    live(
        studio,
        "desk-acc-cal-prepare",
        calendar,
        ask("Prepare for a meeting"),
    );
    live(studio, "desk-acc-cal-picker", calendar, |areas| {
        areas.pick(calendar, false)
    });
    let personal = |words: &'static str| {
        move |areas: &mut Areas| {
            agent(areas, "Personal", Service::Calendar, words);
        }
    };
    live(studio, "desk-acc-cal-direct", calendar, personal(""));
    live(
        studio,
        "desk-acc-cal-free",
        calendar,
        personal("Find 30 free minutes"),
    );
    live(studio, "desk-acc-cal-events", calendar, personal(today));
    live(studio, "desk-acc-offline", calendar, |areas| {
        let calendar = areas.world.sources.sources.iter_mut();
        for source in calendar.filter(|one| one.service == Service::Calendar) {
            source.reader = away();
            source.online = false;
        }
        agent(areas, "Work", Service::Calendar, "");
    });
    live(studio, "desk-acc-scope", Area::Inbox, |areas| {
        agent(areas, "Work", Service::Email, "Read my personal email");
    });
    let inbox = Area::Inbox;
    let work = |words: &'static str| {
        move |areas: &mut Areas| {
            agent(areas, "Work", Service::Email, words);
        }
    };
    let reply = "What needs a reply?";
    live(studio, "desk-acc-pause", inbox, work("Pause email checks"));
    pressed(
        studio,
        desk("desk-acc-controls"),
        1064.,
        inbox,
        |areas| {
            work("")(areas);
            let email = &mut areas.world.checks[0];
            email.state = "Scheduled".to_owned();
            email.updated = "9:15 AM".to_owned();
            email.next = Some("Tomorrow at 9:00 AM".to_owned());
        },
        &["Controls"],
    );
    pressed(
        studio,
        desk("desk-acc-clear"),
        1064.,
        inbox,
        ask(reply),
        &["Clear conversation"],
    );
    pressed(
        studio,
        sized("desk-acc-900", [900., 700.]),
        491.,
        inbox,
        work(reply),
        &[],
    );
    pressed(
        studio,
        sized("desk-acc-1180", [1180., 760.]),
        851.,
        inbox,
        work(""),
        &["Controls"],
    );
    pressed(
        studio,
        desk("desk-acc-offline-controls"),
        1064.,
        calendar,
        |areas| {
            for source in &mut areas.world.sources.sources {
                source.reader = away();
                source.online = false;
            }
            areas.world.checks[0].service = Some(Service::Calendar);
            agent(areas, "Work", Service::Calendar, "");
        },
        &["Controls"],
    );
    dock(studio, "desk-acc-changed", || Panel {
        title: "Inbox agents".to_owned(),
        back: Some("Back to Inbox Geni".to_owned()),
        body: Body::Changed,
    });
    live(studio, "desk-acc-split", inbox, |areas| {
        areas.world.sources.sources[0].reader = away();
        areas.pick(Area::Inbox, false);
    });
}
